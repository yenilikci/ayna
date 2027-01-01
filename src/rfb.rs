//! The RFB protocol that VNC viewers speak (RFC 6143).
//!
//! Everything here reads data from the network, so it has no `unsafe` code.

use std::io::{self, Read, Write};

use crate::pixels::PixelFormat;

/// Tells the client that it can send the scan code of each key.
const RAW_KEYS: i32 = -258;

/// Why a session ended early.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("the other side is not a VNC viewer")]
    Version,
    #[error("the viewer asked for security type {0}, which was not offered")]
    Security(u8),
    #[error("the viewer asked for a pixel format that ayna does not support")]
    PixelFormat,
    #[error("the viewer sent a message of unknown type {0}")]
    Message(u8),
    #[error("the screen size changed; connect again")]
    ScreenSize,
}

/// A width and height in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Size {
    pub(crate) width: u16,
    pub(crate) height: u16,
}

/// Agrees on a version and describes the screen. There is no password: only
/// this computer can connect.
pub(crate) fn handshake(stream: &mut (impl Read + Write), size: Size) -> Result<(), Error> {
    stream.write_all(b"RFB 003.008\n")?;
    let mut version = [0; 12];
    stream.read_exact(&mut version)?;
    let minor = match &version {
        b"RFB 003.008\n" => 8,
        b"RFB 003.007\n" => 7,
        // The RFC says to treat every other version as 3.3.
        [b'R', b'F', b'B', b' ', _, _, _, b'.', _, _, _, b'\n'] => 3,
        _ => return Err(Error::Version),
    };
    if minor == 3 {
        stream.write_all(&1_u32.to_be_bytes())?;
    } else {
        // One security type: 1, which is none.
        stream.write_all(&[1, 1])?;
        let mut chosen = [0];
        stream.read_exact(&mut chosen)?;
        if chosen != [1] {
            return Err(Error::Security(chosen[0]));
        }
        if minor == 8 {
            stream.write_all(&0_u32.to_be_bytes())?;
        }
    }
    // Whether to share the screen with other clients. There are none.
    stream.read_exact(&mut [0])?;

    let mut init = Vec::new();
    init.extend(size.width.to_be_bytes());
    init.extend(size.height.to_be_bytes());
    init.extend(PixelFormat::NATIVE.to_bytes());
    init.extend(4_u32.to_be_bytes());
    init.extend(b"ayna");
    stream.write_all(&init)?;
    Ok(())
}

/// What a client sends after the handshake.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Message {
    PixelFormat(PixelFormat),
    Encodings {
        raw_keys: bool,
    },
    UpdateRequest {
        incremental: bool,
    },
    Key {
        down: bool,
        keysym: u32,
        scan_code: Option<u32>,
    },
    Pointer {
        buttons: u8,
        x: u16,
        y: u16,
    },
    /// The clipboard: this many bytes follow the message.
    Clipboard {
        length: u32,
    },
}

/// Reads the first message in `data` and says how many bytes it took. Returns
/// `None` if the rest of the message has not arrived yet.
pub(crate) fn parse(data: &[u8]) -> Result<Option<(Message, usize)>, Error> {
    let message = match *data {
        [0, _, _, _, ref rest @ ..] => match rest.first_chunk() {
            Some(format) => (Message::PixelFormat(PixelFormat::from_bytes(format)?), 20),
            None => return Ok(None),
        },
        [2, _, n1, n0, ref rest @ ..] => {
            let size = usize::from(u16::from_be_bytes([n1, n0])) * 4;
            let Some(list) = rest.get(..size) else {
                return Ok(None);
            };
            let raw_keys = list.chunks_exact(4).any(|e| e == RAW_KEYS.to_be_bytes());
            (Message::Encodings { raw_keys }, 4 + size)
        }
        // The area is ignored: an update always has the whole screen.
        [3, incremental, _, _, _, _, _, _, _, _, ..] => {
            let incremental = incremental != 0;
            (Message::UpdateRequest { incremental }, 10)
        }
        [4, down, _, _, k3, k2, k1, k0, ..] => {
            let key = Message::Key {
                down: down != 0,
                keysym: u32::from_be_bytes([k3, k2, k1, k0]),
                scan_code: None,
            };
            (key, 8)
        }
        [5, buttons, x1, x0, y1, y0, ..] => {
            let pointer = Message::Pointer {
                buttons,
                x: u16::from_be_bytes([x1, x0]),
                y: u16::from_be_bytes([y1, y0]),
            };
            (pointer, 6)
        }
        [6, _, _, _, l3, l2, l1, l0, ..] => {
            // A negative length marks the extended format, but is still a length.
            let length = i32::from_be_bytes([l3, l2, l1, l0]).unsigned_abs();
            (Message::Clipboard { length }, 8)
        }
        [255, 0, d1, d0, k3, k2, k1, k0, c3, c2, c1, c0, ..] => {
            let key = Message::Key {
                down: [d1, d0] != [0, 0],
                keysym: u32::from_be_bytes([k3, k2, k1, k0]),
                scan_code: Some(u32::from_be_bytes([c3, c2, c1, c0])),
            };
            (key, 12)
        }
        [] | [0 | 2..=6 | 255] | [0 | 2..=6, ..] | [255, 0, ..] => return Ok(None),
        [kind, ..] => return Err(Error::Message(kind)),
    };
    Ok(Some(message))
}

/// Builds an update with the whole screen. `raw_keys` also tells the client
/// that it can send scan codes.
pub(crate) fn update(size: Size, pixels: &[u8], format: PixelFormat, raw_keys: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixels.len() + 32);
    out.extend([0, 0, 0, 1 + u8::from(raw_keys)]);
    if raw_keys {
        out.extend([0; 8]);
        out.extend(RAW_KEYS.to_be_bytes());
    }
    out.extend([0; 4]);
    out.extend(size.width.to_be_bytes());
    out.extend(size.height.to_be_bytes());
    // Encoding 0: the pixels as they are.
    out.extend([0; 4]);
    format.write(pixels, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        width: 640,
        height: 480,
    };

    /// A client whose answers are known in advance.
    struct Client {
        answers: &'static [u8],
        received: Vec<u8>,
    }

    impl Read for Client {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.answers.read(buffer)
        }
    }

    impl Write for Client {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.received.write(data)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn shake(answers: &'static [u8]) -> Result<Vec<u8>, Error> {
        let mut client = Client {
            answers,
            received: Vec::new(),
        };
        handshake(&mut client, SIZE)?;
        Ok(client.received)
    }

    #[test]
    fn shakes_hands_with_every_version() {
        let cases: [(&[u8], &[u8]); 4] = [
            (b"RFB 003.003\n\x01", &[0, 0, 0, 1]),
            (b"RFB 003.007\n\x01\x01", &[1, 1]),
            (b"RFB 003.008\n\x01\x01", &[1, 1, 0, 0, 0, 0]),
            // Apple's own number.
            (b"RFB 003.889\n\x01", &[0, 0, 0, 1]),
        ];
        for (answers, security) in cases {
            let received = shake(answers).unwrap();
            let rest = received.strip_prefix(b"RFB 003.008\n").unwrap();
            let init = rest.strip_prefix(security).unwrap();
            assert_eq!(init.len(), 2 + 2 + 16 + 4 + 4);
            assert_eq!(init[..4], [2, 128, 1, 224]);
            assert!(init.ends_with(b"\0\0\0\x04ayna"));
        }
    }

    #[test]
    fn refuses_strangers() {
        assert!(matches!(shake(b"GET / HTTP/1.1\r\n"), Err(Error::Version)));
        assert!(matches!(
            shake(b"RFB 003.008\n\x02\x01"),
            Err(Error::Security(2))
        ));
        assert!(matches!(shake(b"RFB 003."), Err(Error::Io(_))));
    }

    #[test]
    fn reads_messages_that_arrive_in_pieces() {
        let format = [&[0, 0, 0, 0][..], &PixelFormat::NATIVE.to_bytes()].concat();
        let cases: [(&[u8], Message); 7] = [
            (&format, Message::PixelFormat(PixelFormat::NATIVE)),
            (
                &[2, 0, 0, 2, 0, 0, 0, 0, 0xff, 0xff, 0xfe, 0xfe],
                Message::Encodings { raw_keys: true },
            ),
            (
                &[3, 1, 0, 0, 0, 0, 2, 128, 1, 224],
                Message::UpdateRequest { incremental: true },
            ),
            (
                &[4, 1, 0, 0, 0, 0, 0, 0x61],
                Message::Key {
                    down: true,
                    keysym: 0x61,
                    scan_code: None,
                },
            ),
            (
                &[5, 1, 1, 0, 0, 2],
                Message::Pointer {
                    buttons: 1,
                    x: 256,
                    y: 2,
                },
            ),
            (
                &[6, 0, 0, 0, 0, 0, 1, 0],
                Message::Clipboard { length: 256 },
            ),
            (
                &[255, 0, 0, 1, 0, 0, 0, 0x61, 0, 0, 0, 0x1e],
                Message::Key {
                    down: true,
                    keysym: 0x61,
                    scan_code: Some(0x1e),
                },
            ),
        ];
        for (data, expected) in cases {
            for end in 0..data.len() {
                assert!(
                    parse(&data[..end]).unwrap().is_none(),
                    "{expected:?} at {end}"
                );
            }
            let extra = [data, &[9, 9]].concat();
            assert_eq!(parse(&extra).unwrap(), Some((expected, data.len())));
        }
    }

    #[test]
    fn refuses_unknown_messages() {
        for data in [&[1][..], &[7, 0], &[254], &[255, 1]] {
            assert!(matches!(parse(data), Err(Error::Message(_))), "{data:?}");
        }
    }

    #[test]
    fn reads_the_length_of_an_extended_clipboard() {
        let data = [6, 0, 0, 0, 0xff, 0xff, 0xff, 0xfc];
        assert_eq!(
            parse(&data).unwrap(),
            Some((Message::Clipboard { length: 4 }, 8))
        );
    }

    #[test]
    fn survives_random_bytes() {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        for _ in 0..200_000 {
            let mut data = [0; 24];
            for byte in &mut data {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                *byte = state.to_le_bytes()[0];
            }
            // Most random first bytes are unknown types; try the known ones.
            data[0] = [0, 2, 3, 4, 5, 6, 255][usize::from(data[0]) % 7];
            if let Ok(Some((_, used))) = parse(&data) {
                assert!(used <= data.len());
            }
        }
    }

    #[test]
    fn builds_an_update() {
        let size = Size {
            width: 1,
            height: 1,
        };
        let plain = update(size, &[1, 2, 3, 0], PixelFormat::NATIVE, false);
        assert_eq!(
            plain,
            [0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 1, 2, 3, 0]
        );
        let keys = update(size, &[1, 2, 3, 0], PixelFormat::NATIVE, true);
        assert_eq!(keys[..4], [0, 0, 0, 2]);
        assert_eq!(
            keys[4..16],
            [0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xfe, 0xfe]
        );
        assert_eq!(keys[16..], plain[4..]);
    }
}
