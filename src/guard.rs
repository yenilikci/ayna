//! The way in from the network: `VeNCrypt` with a certificate and a password.

use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::thread;
use std::time::Duration;

use schannel::cert_context::CertContext;
use schannel::schannel_cred::{Direction, Protocol, SchannelCred};
use schannel::tls_stream::{self, HandshakeError, TlsStream};

use crate::password::Password;
use crate::rfb::{self, Error};
use crate::win::crypto;
use crate::wire::Wire;

/// The security type of `VeNCrypt`, which has types of its own.
const VENCRYPT: u8 = 19;
/// TLS with a certificate, then a user name and a password.
const X509_PLAIN: [u8; 4] = 262_u32.to_be_bytes();
/// The longest user name and password to read.
const LONGEST: u32 = 1024;
/// How long a wrong password takes.
const PENALTY: Duration = Duration::from_secs(1);

/// Lets in only those who know the password, over TLS.
pub(crate) struct Guard {
    certificate: CertContext,
    password: Password,
}

impl Guard {
    /// Loads the certificate and the password in `folder`, and makes what is
    /// missing. Also returns the password in clear if it is new.
    pub(crate) fn load(
        folder: &Path,
        key: &str,
        new_password: bool,
    ) -> io::Result<(Self, Option<String>)> {
        fs::create_dir_all(folder)?;
        let certificate = crypto::certificate(&folder.join("certificate.der"), key)?;
        let file = folder.join("password.sha256");
        let (password, text) = if new_password || !file.exists() {
            let (password, text) = Password::make(&file)?;
            (password, Some(text))
        } else {
            (Password::load(&file)?, None)
        };
        let guard = Self {
            certificate,
            password,
        };
        Ok((guard, text))
    }

    /// What viewers show to tell this certificate from others.
    pub(crate) fn pin(&self) -> io::Result<String> {
        Ok(base64(&crypto::key_hash(&self.certificate)?))
    }

    pub(crate) fn admit(&self, mut wire: Wire, minor: u8) -> Result<TlsStream<Wire>, Error> {
        if minor == 3 {
            // Here the server decides, and this viewer can only do less.
            wire.write_all(&0_u32.to_be_bytes())?;
            write_reason(&mut wire, &Error::Unencrypted)?;
            return Err(Error::Unencrypted);
        }
        rfb::offer_security(&mut wire, VENCRYPT)?;
        // Version 0.2 is the only one in use.
        wire.write_all(&[0, 2])?;
        let mut version = [0; 2];
        wire.read_exact(&mut version)?;
        if version != [0, 2] {
            wire.write_all(&[1])?;
            return Err(Error::Unencrypted);
        }
        // The version is fine, and there is one type.
        wire.write_all(&[0, 1])?;
        wire.write_all(&X509_PLAIN)?;
        let mut chosen = [0; 4];
        wire.read_exact(&mut chosen)?;
        if chosen != X509_PLAIN {
            wire.write_all(&[0])?;
            return Err(Error::Unencrypted);
        }
        wire.write_all(&[1])?;

        let mut stream = self.encrypt(wire)?;
        let right = self.password.is(&read_password(&mut stream)?);
        if !right {
            thread::sleep(PENALTY);
        }
        stream.write_all(&u32::from(!right).to_be_bytes())?;
        if !right && minor == 8 {
            write_reason(&mut stream, &Error::Password)?;
        }
        stream.flush()?;
        if right {
            Ok(stream)
        } else {
            Err(Error::Password)
        }
    }

    fn encrypt(&self, wire: Wire) -> io::Result<TlsStream<Wire>> {
        let credentials = SchannelCred::builder()
            .cert(self.certificate.clone())
            .enabled_protocols(&[Protocol::Tls12])
            .acquire(Direction::Inbound)?;
        tls_stream::Builder::new()
            .accept(credentials, wire)
            .map_err(|err| match err {
                HandshakeError::Failure(err) => err,
                HandshakeError::Interrupted(_) => io::ErrorKind::TimedOut.into(),
            })
    }
}

/// Reads the user name, which may be anything, and the password.
fn read_password(stream: &mut impl Read) -> Result<Vec<u8>, Error> {
    let mut number = || -> Result<u32, Error> {
        let mut bytes = [0; 4];
        stream.read_exact(&mut bytes)?;
        Ok(u32::from_be_bytes(bytes))
    };
    let (user, password) = (number()?, number()?);
    if user > LONGEST || password > LONGEST {
        return Err(Error::Password);
    }
    let mut text = vec![0; (user + password) as usize];
    stream.read_exact(&mut text)?;
    Ok(text.split_off(user as usize))
}

fn write_reason(stream: &mut impl Write, reason: &Error) -> io::Result<()> {
    let text = reason.to_string();
    stream.write_all(&u32::try_from(text.len()).unwrap_or(0).to_be_bytes())?;
    stream.write_all(text.as_bytes())
}

fn base64(data: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for group in data.chunks(3) {
        let bytes = [0, 1, 2].map(|i| u32::from(group.get(i).copied().unwrap_or(0)));
        let bits = bytes[0] << 16 | bytes[1] << 8 | bytes[2];
        for i in 0..4 {
            if i <= group.len() {
                text.push(SIGNS[(bits >> (18 - 6 * i)) as usize % 64].into());
            } else {
                text.push('=');
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, TcpStream};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::random::Random;

    /// A guard with a folder and a key of its own, which go when it goes.
    struct Trial {
        guard: Arc<Guard>,
        password: String,
        folder: PathBuf,
    }

    impl Trial {
        fn new() -> Self {
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let count = COUNT.fetch_add(1, Ordering::Relaxed);
            let key = format!("ayna-test-guard-{}-{count}", std::process::id());
            let folder = std::env::temp_dir().join(&key);
            let (guard, password) = Guard::load(&folder, &key, false).unwrap();
            Self {
                guard: Arc::new(guard),
                password: password.unwrap(),
                folder,
            }
        }

        /// Lets one viewer try to come in, and returns its end of the line.
        fn meet(&self, minor: u8) -> (TcpStream, thread::JoinHandle<Result<(), Error>>) {
            self.meet_for(minor, Duration::from_secs(5))
        }

        fn meet_for(
            &self,
            minor: u8,
            time: Duration,
        ) -> (TcpStream, thread::JoinHandle<Result<(), Error>>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let viewer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            viewer.set_read_timeout(Some(time)).unwrap();
            let wire = Wire::new(listener.accept().unwrap().0, time).unwrap();
            let guard = Arc::clone(&self.guard);
            let door = thread::spawn(move || guard.admit(wire, minor).map(drop));
            (viewer, door)
        }

        fn try_password(&self, password: &str) -> (Vec<u8>, Result<(), Error>) {
            let (mut viewer, door) = self.meet(8);
            viewer.write_all(&[VENCRYPT, 0, 2, 0, 0, 1, 6]).unwrap();
            let mut offer = [0; 2 + 2 + 2 + 4 + 1];
            viewer.read_exact(&mut offer).unwrap();
            assert_eq!(offer, [1, VENCRYPT, 0, 2, 0, 1, 0, 0, 1, 6, 1]);

            let credentials = SchannelCred::builder()
                .acquire(Direction::Outbound)
                .unwrap();
            let mut stream = tls_stream::Builder::new()
                .domain("ayna")
                .verify_callback(|_| Ok(()))
                .connect(credentials, viewer)
                .unwrap();
            // An empty record is allowed, and says nothing.
            assert_eq!(stream.write(&[]).unwrap(), 0);
            let mut message = vec![0, 0, 0, 2, 0, 0, 0, u8::try_from(password.len()).unwrap()];
            message.extend(b"me");
            message.extend(password.as_bytes());
            stream.write_all(&message).unwrap();
            stream.flush().unwrap();
            let mut answer = [0; 4];
            stream.read_exact(&mut answer).unwrap();
            (answer.into(), door.join().unwrap())
        }
    }

    impl Drop for Trial {
        fn drop(&mut self) {
            crypto::delete_key(&self.guard.certificate);
            fs::remove_dir_all(&self.folder).unwrap();
        }
    }

    #[test]
    fn lets_in_only_those_who_know_the_password() {
        let trial = Trial::new();
        let (answer, result) = trial.try_password(&trial.password);
        assert_eq!(answer, [0, 0, 0, 0]);
        result.unwrap();

        for wrong in ["", "abcd-efgh-ijkm-npqr", &trial.password[1..]] {
            let (answer, result) = trial.try_password(wrong);
            assert_eq!(answer, [0, 0, 0, 1]);
            assert!(matches!(result, Err(Error::Password)));
        }
    }

    #[test]
    fn refuses_viewers_without_encryption() {
        let trial = Trial::new();
        // No security, which ayna offers only on the same computer.
        let (mut viewer, door) = trial.meet(8);
        viewer.write_all(&[1]).unwrap();
        assert!(matches!(door.join().unwrap(), Err(Error::Security(1))));
        // VeNCrypt with a password but without a certificate, and without TLS.
        for kind in [259_u32, 256] {
            let (mut viewer, door) = trial.meet(8);
            viewer.write_all(&[VENCRYPT, 0, 2]).unwrap();
            viewer.write_all(&kind.to_be_bytes()).unwrap();
            assert!(matches!(door.join().unwrap(), Err(Error::Unencrypted)));
        }
        // An old viewer cannot choose.
        let (mut viewer, door) = trial.meet(3);
        let mut answer = [0; 4];
        viewer.read_exact(&mut answer).unwrap();
        assert_eq!(answer, [0; 4]);
        assert!(matches!(door.join().unwrap(), Err(Error::Unencrypted)));
        // Plain text where TLS belongs.
        let (mut viewer, door) = trial.meet(8);
        viewer.write_all(&[VENCRYPT, 0, 2, 0, 0, 1, 6]).unwrap();
        viewer.write_all(&[0; 64]).unwrap();
        assert!(matches!(door.join().unwrap(), Err(Error::Io(_))));
    }

    #[test]
    fn reads_no_endless_password() {
        let long = [0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff];
        let result = read_password(&mut long.as_slice());
        assert!(matches!(result, Err(Error::Password)));
    }

    #[test]
    fn writes_base64() {
        for (data, text) in [
            ("", ""),
            ("a", "YQ=="),
            ("no", "bm8="),
            ("mirror", "bWlycm9y"),
        ] {
            assert_eq!(base64(data.as_bytes()), text);
        }
        assert_eq!(base64(&[0xfb, 0xff]), "+/8=");
    }

    /// A line that damages one of the bytes that the viewer sends.
    struct BadLine {
        stream: TcpStream,
        sent: usize,
        place: usize,
        change: u8,
    }

    impl Read for BadLine {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.stream.read(buffer)
        }
    }

    impl Write for BadLine {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            let mut data = data.to_vec();
            if let Some(byte) = data.get_mut(self.place.wrapping_sub(self.sent)) {
                *byte ^= self.change;
            }
            self.stream.write_all(&data)?;
            self.sent += data.len();
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            self.stream.flush()
        }
    }

    #[test]
    fn survives_damaged_encryption() {
        let trial = Trial::new();
        let mut random = Random::new(4);
        for _ in 0..150 {
            let (mut viewer, door) = trial.meet_for(8, Duration::from_millis(100));
            viewer.write_all(&[VENCRYPT, 0, 2, 0, 0, 1, 6]).unwrap();
            viewer.read_exact(&mut [0; 2 + 2 + 2 + 4 + 1]).unwrap();
            let (place, change) = (random.below(500), random.byte() | 1);
            let line = BadLine {
                stream: viewer,
                sent: 0,
                place,
                change,
            };
            let credentials = SchannelCred::builder()
                .acquire(Direction::Outbound)
                .unwrap();
            let stream = tls_stream::Builder::new()
                .domain("ayna")
                .verify_callback(|_| Ok(()))
                .connect(credentials, line);
            if let Ok(mut stream) = stream {
                // The password is too long, which takes no time to refuse.
                let _ = stream.write_all(&[0xff; 64]);
                let _ = stream.flush();
            }
            let result = door.join().expect("the door panicked");
            assert!(result.is_err(), "byte {place} changed by {change}");
        }
    }
}
