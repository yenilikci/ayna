//! The RFB protocol that VNC viewers speak (RFC 6143).
//!
//! Everything here reads data from the network, so it has no `unsafe` code.

use std::io::{self, Read, Write};
use std::num::NonZeroUsize;

use crate::areas::Area;
use crate::clipboard;
use crate::moves::Move;
use crate::pixels::PixelFormat;
use crate::zrle::Zrle;

/// The encoding of pixels as they are.
const RAW: i32 = 0;
/// The encoding that says where the client has the pixels already.
pub(crate) const COPY: i32 = 1;
/// The encoding that `Zrle` writes.
pub(crate) const ZRLE: i32 = 16;
/// Tells the client that it can send the scan code of each key.
pub(crate) const RAW_KEYS: i32 = -258;

/// Tells the client how the mouse pointer looks.
pub(crate) const CURSOR: i32 = -239;

/// Tells the client that the screen has a new size.
pub(crate) const NEW_SIZE: i32 = -223;

/// Why a session ended early.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("the other side is not a VNC viewer")]
    Version,
    #[error("the viewer asked for security type {0}, which was not offered")]
    Security(u8),
    #[error("the viewer cannot encrypt with a certificate and a password")]
    Unencrypted,
    #[error("there is no monitor {0}; this computer has {1}")]
    Monitor(NonZeroUsize, usize),
    #[error("wrong password")]
    Password,
    #[error("the viewer asked for a pixel format that ayna does not support")]
    PixelFormat,
    #[error("the viewer sent a message of unknown type {0}")]
    Message(u8),
    #[error("the screen size changed, and the viewer cannot follow; connect again")]
    ScreenSize,
}

/// A width and height in pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Size {
    pub(crate) width: u16,
    pub(crate) height: u16,
}

/// The security type of a session without a password.
const NONE: u8 = 1;

/// Agrees on a version of the protocol. Returns its minor number: 3, 7 or 8.
pub(crate) fn agree_on_version(stream: &mut (impl Read + Write)) -> Result<u8, Error> {
    stream.write_all(b"RFB 003.008\n")?;
    let mut version = [0; 12];
    stream.read_exact(&mut version)?;
    match &version {
        b"RFB 003.008\n" => Ok(8),
        b"RFB 003.007\n" => Ok(7),
        // The RFC says to treat every other version as 3.3.
        [b'R', b'F', b'B', b' ', _, _, _, b'.', _, _, _, b'\n'] => Ok(3),
        _ => Err(Error::Version),
    }
}

/// Lets any viewer in, without a password.
pub(crate) fn admit_anyone(stream: &mut (impl Read + Write), minor: u8) -> Result<(), Error> {
    if minor == 3 {
        stream.write_all(&u32::from(NONE).to_be_bytes())?;
        return Ok(());
    }
    offer_security(stream, NONE)?;
    if minor == 8 {
        stream.write_all(&0_u32.to_be_bytes())?;
    }
    Ok(())
}

/// Offers one security type, which the viewer has to choose.
pub(crate) fn offer_security(stream: &mut (impl Read + Write), kind: u8) -> Result<(), Error> {
    stream.write_all(&[1, kind])?;
    let mut chosen = [0];
    stream.read_exact(&mut chosen)?;
    if chosen != [kind] {
        return Err(Error::Security(chosen[0]));
    }
    Ok(())
}

/// Tells a viewer that may come in what it will see.
pub(crate) fn start(stream: &mut (impl Read + Write), size: Size) -> Result<(), Error> {
    // Whether to share the screen with other viewers. ayna never does.
    stream.read_exact(&mut [0])?;
    let mut init = Vec::new();
    init.extend(size.width.to_be_bytes());
    init.extend(size.height.to_be_bytes());
    init.extend(PixelFormat::NATIVE.to_bytes());
    init.extend(4_u32.to_be_bytes());
    init.extend(b"ayna");
    stream.write_all(&init)?;
    stream.flush()?;
    Ok(())
}

/// What a client sends after the handshake.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Message {
    PixelFormat(PixelFormat),
    /// The encodings the client understands.
    Encodings(Vec<i32>),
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
    Clipboard {
        /// Whether `data` is for [`clipboard::read`], or old text.
        extended: bool,
        data: Vec<u8>,
    },
    /// A clipboard that is too long to use: this many bytes follow.
    LongClipboard {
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
            let encodings = list
                .chunks_exact(4)
                .map(|e| i32::from_be_bytes([e[0], e[1], e[2], e[3]]))
                .collect();
            (Message::Encodings(encodings), 4 + size)
        }
        // The area is ignored: an update can have any part of the screen.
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
            let length = i32::from_be_bytes([l3, l2, l1, l0]);
            let extended = length < 0;
            let length = length.unsigned_abs();
            let size = length as usize;
            if size > clipboard::LONGEST {
                return Ok(Some((Message::LongClipboard { length }, 8)));
            }
            let Some(content) = data.get(8..8 + size) else {
                return Ok(None);
            };
            let data = content.to_vec();
            (Message::Clipboard { extended, data }, 8 + size)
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

/// How the mouse pointer looks. Without a size, it is hidden.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub(crate) size: Size,
    /// The pixel that points, from the left and from the top.
    pub(crate) hot_spot: (u16, u16),
    /// Like a frame: blue, green, red and an unused byte.
    pub(crate) pixels: Vec<u8>,
    /// Which pixels are part of the pointer.
    pub(crate) visible: Vec<bool>,
}

/// An update that is being built.
#[derive(Debug)]
pub(crate) struct Update {
    data: Vec<u8>,
    parts: u16,
}

impl Update {
    pub(crate) fn new() -> Self {
        Self {
            data: vec![0; 4],
            parts: 0,
        }
    }

    /// Adds a part and returns where its content goes.
    fn part(&mut self, area: Area, encoding: i32) -> &mut Vec<u8> {
        self.parts += 1;
        for number in [area.x, area.y, area.size.width, area.size.height] {
            self.data.extend(number.to_be_bytes());
        }
        self.data.extend(encoding.to_be_bytes());
        &mut self.data
    }

    /// Tells the client that it can send scan codes.
    pub(crate) fn offer_raw_keys(&mut self) {
        self.part(Area::default(), RAW_KEYS);
    }

    /// Tells the client that the screen has a new size. Nothing may follow it.
    pub(crate) fn new_size(&mut self, size: Size) {
        self.part(Area { x: 0, y: 0, size }, NEW_SIZE);
    }

    /// Tells the client to draw the mouse pointer, and how.
    pub(crate) fn cursor(&mut self, cursor: &Cursor, format: PixelFormat) {
        let (x, y) = cursor.hot_spot;
        let size = cursor.size;
        let out = self.part(Area { x, y, size }, CURSOR);
        format.write(&cursor.pixels, out);
        for row in cursor.visible.chunks(usize::from(size.width).max(1)) {
            for visible in row.chunks(8) {
                let bits = visible.iter().zip(0..);
                out.push(bits.fold(0, |byte, (visible, at)| {
                    byte | u8::from(*visible) << (7 - at)
                }));
            }
        }
    }

    /// Adds the pixels of `area` in a `frame` that is `width` pixels wide.
    pub(crate) fn raw(&mut self, area: Area, frame: &[u8], width: u16, format: PixelFormat) {
        let out = self.part(area, RAW);
        for row in area.rows(frame, width) {
            format.write(row, out);
        }
    }

    /// Tells the client to copy pixels that it has.
    pub(crate) fn copy(&mut self, moved: Move) {
        let out = self.part(moved.to, COPY);
        out.extend(moved.to.x.to_be_bytes());
        out.extend(moved.from.to_be_bytes());
    }

    /// Like `raw`, but smaller.
    pub(crate) fn zrle(
        &mut self,
        area: Area,
        frame: &[u8],
        width: u16,
        format: PixelFormat,
        encoder: &mut Zrle,
    ) -> io::Result<()> {
        encoder.write(area, frame, width, format, self.part(area, ZRLE))
    }

    /// The bytes to send, or `None` if nothing was added.
    pub(crate) fn finish(mut self) -> Option<Vec<u8>> {
        self.data[2..4].copy_from_slice(&self.parts.to_be_bytes());
        (self.parts > 0).then_some(self.data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::Random;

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
        let minor = agree_on_version(&mut client)?;
        admit_anyone(&mut client, minor)?;
        start(&mut client, SIZE)?;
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
                Message::Encodings(vec![0, RAW_KEYS]),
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
                &[6, 0, 0, 0, 0, 0, 0, 2, 0x68, 0x69],
                Message::Clipboard {
                    extended: false,
                    data: b"hi".into(),
                },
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
    fn reads_both_kinds_of_clipboard() {
        let mut message = vec![6, 0, 0, 0, 0xff, 0xff, 0xff, 0xfc, 1, 2, 3, 4, 5];
        let data = vec![1, 2, 3, 4];
        let extended = true;
        assert_eq!(
            parse(&message).unwrap(),
            Some((Message::Clipboard { extended, data }, 12))
        );
        assert_eq!(parse(&message[..11]).unwrap(), None);
        // Not one byte of a long one has to be there.
        message[4..8].copy_from_slice(&0x7fff_ffff_u32.to_be_bytes());
        let length = 0x7fff_ffff;
        assert_eq!(
            parse(&message).unwrap(),
            Some((Message::LongClipboard { length }, 8))
        );
    }

    #[test]
    fn builds_an_update() {
        assert!(Update::new().finish().is_none());
        let mut update = Update::new();
        update.offer_raw_keys();
        let size = Size {
            width: 1,
            height: 2,
        };
        let frame = [0, 0, 0, 0, 1, 2, 3, 0, 0, 0, 0, 0, 4, 5, 6, 0];
        update.raw(Area { x: 1, y: 0, size }, &frame, 2, PixelFormat::NATIVE);
        let expected = [
            &[0, 0, 0, 2][..],
            &[0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xfe, 0xfe],
            &[0, 1, 0, 0, 0, 1, 0, 2, 0, 0, 0, 0],
            &[1, 2, 3, 0, 4, 5, 6, 0],
        ];
        assert_eq!(update.finish().unwrap(), expected.concat());
    }

    #[test]
    fn describes_a_cursor() {
        let cursor = Cursor {
            size: Size {
                width: 9,
                height: 2,
            },
            hot_spot: (3, 1),
            pixels: vec![5; 9 * 2 * 4],
            visible: (0..18).map(|i| matches!(i, 0 | 8 | 10)).collect(),
        };
        let mut update = Update::new();
        update.cursor(&cursor, PixelFormat::NATIVE);
        update.cursor(&Cursor::default(), PixelFormat::NATIVE);
        let data = update.finish().unwrap();
        assert_eq!(
            data[4..16],
            [0, 3, 0, 1, 0, 9, 0, 2, 0xff, 0xff, 0xff, 0x11]
        );
        assert_eq!(data[16 + 72..16 + 76], [0x80, 0x80, 0x40, 0]);
        assert_eq!(
            data[16 + 76..],
            [0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0x11]
        );
    }

    #[test]
    fn survives_random_messages() {
        let mut random = Random::new(1);
        let mut read = 0;
        for _ in 0..300_000 {
            let length = 1 + random.below(40);
            let mut data = random.bytes(length);
            data[0] = [0, 2, 3, 4, 5, 6, 6, 255, data[0]][random.below(9)];
            let Ok(Some((message, size))) = parse(&data) else {
                continue;
            };
            read += 1;
            assert!((1..=length).contains(&size), "{data:?}");
            // How the bytes arrive changes nothing.
            let part = random.below(size);
            assert!(matches!(parse(&data[..part]), Ok(None)), "{data:?}");
            assert_eq!(parse(&data[..size]).unwrap(), Some((message, size)));
        }
        assert!(read > 50_000, "only {read} messages were whole");
    }
}
