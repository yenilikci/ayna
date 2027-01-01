//! The connection to a viewer.

use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use schannel::tls_stream::TlsStream;

use crate::win;

/// A viewer that does not take an update for this long is gone.
const PATIENCE: Duration = Duration::from_secs(10);

/// A connection that ends at a fixed time, however busy it is, until
/// [`Wire::keep`] says that the viewer may stay.
#[derive(Debug)]
pub(crate) struct Wire {
    stream: TcpStream,
    deadline: Option<Instant>,
}

impl Wire {
    pub(crate) fn new(stream: TcpStream, time: Duration) -> io::Result<Self> {
        stream.set_nodelay(true)?;
        stream.set_write_timeout(Some(PATIENCE))?;
        Ok(Self {
            stream,
            deadline: Some(Instant::now() + time),
        })
    }

    /// Lets the viewer stay. From now on, `wait` says how long reading takes.
    pub(crate) fn keep(&mut self) -> io::Result<()> {
        self.deadline = None;
        win::notice_silence(&self.stream)
    }

    /// Lets the next read wait for `time` at most.
    pub(crate) fn wait(&self, time: Duration) -> io::Result<()> {
        self.stream.set_read_timeout(Some(time))
    }
}

impl Read for Wire {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Some(deadline) = self.deadline {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ErrorKind::TimedOut.into());
            }
            self.stream.set_read_timeout(Some(left))?;
        }
        self.stream.read(buffer)
    }
}

impl Write for Wire {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.stream.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// The connection to a viewer that is in.
pub(crate) enum Connection {
    Open(Wire),
    Encrypted(Box<TlsStream<Wire>>),
}

impl Connection {
    /// See [`Wire::keep`].
    pub(crate) fn keep(&mut self) -> io::Result<()> {
        match self {
            Self::Open(wire) => wire.keep(),
            Self::Encrypted(stream) => stream.get_mut().keep(),
        }
    }

    /// See [`Wire::wait`].
    pub(crate) fn wait(&self, time: Duration) -> io::Result<()> {
        match self {
            Self::Open(wire) => wire.wait(time),
            Self::Encrypted(stream) => stream.get_ref().wait(time),
        }
    }
}

impl Read for Connection {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Open(wire) => wire.read(buffer),
            Self::Encrypted(stream) => stream.read(buffer),
        }
    }
}

impl Write for Connection {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self {
            Self::Open(wire) => wire.write(data),
            Self::Encrypted(stream) => stream.write(data),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Open(wire) => wire.flush(),
            Self::Encrypted(stream) => stream.flush(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    #[test]
    fn ends_at_the_deadline_even_if_bytes_keep_coming() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut slow = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let stream = listener.accept().unwrap().0;
        let sender = thread::spawn(move || {
            while slow.write_all(b"x").is_ok() {
                thread::sleep(Duration::from_millis(20));
            }
        });
        let start = Instant::now();
        let mut wire = Wire::new(stream, Duration::from_millis(200)).unwrap();
        let err = wire.read_exact(&mut [0; 1000]).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(5));
        drop(wire);
        sender.join().unwrap();
    }
}
