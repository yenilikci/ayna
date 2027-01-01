//! The messages about the clipboard.
//!
//! The old one carries only the letters of Latin-1, which has no ş, ğ or ı. The
//! extended one has UTF-8: each side says that it has new text, and the other
//! side asks for it.

use std::io::{self, Read, Write};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;

/// What a viewer that knows the extended messages lists as an encoding.
pub(crate) const EXTENDED: i32 = i32::from_ne_bytes(0xc0a1_e5ce_u32.to_ne_bytes());
/// The most bytes of text to share, and of a message to read.
pub(crate) const LONGEST: usize = 10 * 1024 * 1024;

const TEXT: u32 = 1;
const CAPABILITIES: u32 = 1 << 24;
const REQUEST: u32 = 1 << 25;
const PEEK: u32 = 1 << 26;
const NOTIFY: u32 = 1 << 27;
const PROVIDE: u32 = 1 << 28;

/// What an extended message of the viewer says.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum News {
    /// The viewer has new text.
    Available,
    /// The viewer wants the text of this computer.
    Wanted,
    /// The viewer wants to know whether there is text here.
    Asked,
    Text(String),
}

/// Reads an extended message. Returns `None` if it has nothing for ayna.
pub(crate) fn read(message: &[u8]) -> Option<News> {
    let (flags, data) = message.split_first_chunk()?;
    let flags = u32::from_be_bytes(*flags);
    if flags & CAPABILITIES != 0 {
        return None;
    }
    if flags & PEEK != 0 {
        return Some(News::Asked);
    }
    if flags & TEXT == 0 {
        return None;
    }
    if flags & NOTIFY != 0 {
        Some(News::Available)
    } else if flags & REQUEST != 0 {
        Some(News::Wanted)
    } else if flags & PROVIDE != 0 {
        unpack(data).map(News::Text)
    } else {
        None
    }
}

/// Reads the text at the start of compressed data.
fn unpack(data: &[u8]) -> Option<String> {
    let mut data = ZlibDecoder::new(data);
    let mut size = [0; 4];
    data.read_exact(&mut size).ok()?;
    let size = u32::from_be_bytes(size);
    // A small message can hold gigabytes.
    if size as usize > LONGEST {
        return None;
    }
    let mut text = Vec::new();
    data.take(size.into()).read_to_end(&mut text).ok()?;
    let end = text.iter().position(|byte| *byte == 0);
    text.truncate(end.unwrap_or(text.len()));
    Some(with_windows_lines(&String::from_utf8(text).ok()?))
}

/// Reads the text of an old message.
pub(crate) fn read_old(message: &[u8]) -> String {
    let text: String = message.iter().map(|byte| char::from(*byte)).collect();
    with_windows_lines(&text)
}

fn with_windows_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// Says what ayna understands. The size of 0 asks the viewer not to send text
/// before ayna wants it.
pub(crate) fn capabilities() -> Vec<u8> {
    extended(
        CAPABILITIES | REQUEST | PEEK | NOTIFY | PROVIDE | TEXT,
        &[0; 4],
    )
}

/// Asks for the text of the viewer.
pub(crate) fn request() -> Vec<u8> {
    extended(REQUEST | TEXT, &[])
}

/// Says whether there is text here.
pub(crate) fn notify(text: bool) -> Vec<u8> {
    extended(NOTIFY | if text { TEXT } else { 0 }, &[])
}

/// Sends text.
pub(crate) fn provide(text: &str) -> io::Result<Vec<u8>> {
    let mut text = with_windows_lines(text).into_bytes();
    text.push(0);
    let mut data = ZlibEncoder::new(Vec::new(), Compression::fast());
    data.write_all(&length(&text).to_be_bytes())?;
    data.write_all(&text)?;
    Ok(extended(PROVIDE | TEXT, &data.finish()?))
}

/// Sends text to a viewer that knows only the old message.
pub(crate) fn old(text: &str) -> Vec<u8> {
    let text: Vec<u8> = text
        .replace("\r\n", "\n")
        .chars()
        .map(|sign| u8::try_from(sign).unwrap_or(b'?'))
        .collect();
    let mut message = vec![3, 0, 0, 0];
    message.extend(length(&text).to_be_bytes());
    message.extend(text);
    message
}

fn extended(flags: u32, data: &[u8]) -> Vec<u8> {
    let mut message = vec![3, 0, 0, 0];
    // A negative length marks the extended messages.
    message.extend((length(data) + 4).wrapping_neg().to_be_bytes());
    message.extend(flags.to_be_bytes());
    message.extend(data);
    message
}

/// The text is never longer than [`LONGEST`], give or take the line ends.
fn length(data: &[u8]) -> u32 {
    u32::try_from(data.len()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::Random;

    const TURKISH: &str = "ğüşıöç ĞÜŞİÖÇ\r\n€ 漢字 🪞";

    /// What the other side sees after the type, the padding and the length.
    fn body(message: &[u8]) -> &[u8] {
        let length = i32::from_be_bytes(message[4..8].try_into().unwrap());
        assert_eq!(length.unsigned_abs() as usize, message.len() - 8);
        assert!(length < 0);
        &message[8..]
    }

    fn packed(size: u32, text: &[u8]) -> Vec<u8> {
        let mut data = ZlibEncoder::new(Vec::new(), Compression::best());
        data.write_all(&size.to_be_bytes()).unwrap();
        data.write_all(text).unwrap();
        let mut message = (PROVIDE | TEXT).to_be_bytes().to_vec();
        message.extend(data.finish().unwrap());
        message
    }

    #[test]
    fn carries_every_letter() {
        let message = provide(TURKISH).unwrap();
        assert_eq!(read(body(&message)), Some(News::Text(TURKISH.into())));
        // Lines from a viewer that does not follow the rules.
        let message = provide("a\nb\r\nc").unwrap();
        assert_eq!(read(body(&message)), Some(News::Text("a\r\nb\r\nc".into())));
    }

    #[test]
    fn talks_about_text() {
        assert_eq!(read(body(&request())), Some(News::Wanted));
        assert_eq!(read(body(&notify(true))), Some(News::Available));
        assert_eq!(read(body(&notify(false))), None);
        assert_eq!(read(body(&capabilities())), None);
        assert_eq!(read(&PEEK.to_be_bytes()), Some(News::Asked));
    }

    #[test]
    fn survives_bad_messages() {
        let good = provide(TURKISH).unwrap();
        for end in 0..good.len() - 8 {
            // Any answer is fine, but no panic.
            let _ = read(&good[8..8 + end]);
        }
        assert_eq!(read(&packed(3, b"\xff\xfe\0")), None);
        assert_eq!(read(&packed(100, b"ab\0cd")), Some(News::Text("ab".into())));
    }

    #[test]
    fn unpacks_no_more_than_the_limit() {
        let bomb = vec![b'a'; LONGEST + 1];
        let size = u32::try_from(bomb.len()).unwrap();
        let message = packed(size, &bomb);
        assert!(message.len() < 20_000);
        assert_eq!(read(&message), None);
        // One that lies about its size.
        assert_eq!(read(&packed(2, &bomb)), Some(News::Text("aa".into())));
    }

    #[test]
    fn speaks_to_old_viewers() {
        assert_eq!(old("é\r\nş"), [3, 0, 0, 0, 0, 0, 0, 3, 0xe9, b'\n', b'?']);
        assert_eq!(read_old(b"\xe9\n"), "é\r\n");
    }

    #[test]
    fn survives_random_messages() {
        let mut random = Random::new(2);
        let good = packed(40, &[TURKISH.as_bytes(), b"\0"].concat());
        let mut read_well = 0;
        for _ in 0..50_000 {
            let mut message = good.clone();
            random.damage(&mut message);
            if let Some(News::Text(text)) = read(&message) {
                read_well += 1;
                assert!(text.len() <= 2 * LONGEST);
            }
        }
        assert!(read_well > 0);
    }
}
