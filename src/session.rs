//! One connected viewer, from the handshake to the end.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use crate::areas;
use crate::keys::{self, Key};
use crate::pixels::PixelFormat;
use crate::rfb::{self, Error, Message, Size, Update};
use crate::zrle::Zrle;

/// The shortest time between two updates.
const UPDATE_INTERVAL: Duration = Duration::from_millis(33);
/// How long to wait for a message before looking at the screen again.
const POLL: Duration = Duration::from_millis(10);
/// A viewer that is silent for this long in the handshake, or does not take an
/// update for this long, is gone.
const PATIENCE: Duration = Duration::from_secs(10);

/// Something the viewer does to this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Input {
    Key {
        key: Key,
        down: bool,
    },
    /// The mouse moved to a place, and its buttons changed from `before` to `now`.
    Pointer {
        x: u16,
        y: u16,
        before: u8,
        now: u8,
    },
}

/// The computer that is shown.
pub(crate) trait Desktop {
    /// Fills `frame` with the pixels on the screen now.
    fn grab(&mut self, frame: &mut Vec<u8>) -> Result<(), Error>;
    /// Does what the viewer did.
    fn send(&mut self, input: Input);
}

/// Serves one viewer until it leaves.
pub(crate) fn serve(
    mut stream: TcpStream,
    size: Size,
    desktop: &mut impl Desktop,
) -> Result<(), Error> {
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.set_read_timeout(Some(PATIENCE))?;
    rfb::handshake(&mut stream, size)?;
    stream.set_read_timeout(Some(POLL))?;

    let mut held = Held::default();
    let result = exchange(&mut stream, size, desktop, &mut held);
    // Whatever ended the session, leave no key or button pressed.
    held.release(desktop);
    result
}

fn exchange(
    stream: &mut TcpStream,
    size: Size,
    desktop: &mut impl Desktop,
    held: &mut Held,
) -> Result<(), Error> {
    let mut chunk = [0; 4096];
    let mut data = Vec::new();
    // Bytes of a clipboard that are still to come, and are not used.
    let mut skip = 0_usize;
    let mut format = PixelFormat::NATIVE;
    let mut offer_raw_keys = false;
    let mut use_zrle = false;
    let mut zrle = Zrle::new();
    // The update the viewer waits for, and whether it wants only changes.
    let mut wanted: Option<bool> = None;
    let mut next_update = Instant::now();
    let mut frame = Vec::new();
    let mut shown = Vec::new();

    loop {
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(count) => data.extend_from_slice(&chunk[..count]),
            Err(err) => match err.kind() {
                ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted => {}
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted => return Ok(()),
                _ => return Err(err.into()),
            },
        }

        let mut used = 0;
        loop {
            let skipped = skip.min(data.len() - used);
            used += skipped;
            skip -= skipped;
            let Some((message, length)) = rfb::parse(&data[used..])? else {
                break;
            };
            used += length;
            match message {
                Message::PixelFormat(new) => {
                    format = new;
                    shown.clear();
                }
                Message::Encodings(list) => {
                    offer_raw_keys = list.contains(&rfb::RAW_KEYS);
                    use_zrle = list.contains(&rfb::ZRLE);
                }
                Message::UpdateRequest { incremental } => {
                    wanted = Some(incremental && wanted.unwrap_or(true));
                }
                Message::Key {
                    down,
                    keysym,
                    scan_code,
                } => held.key(down, keysym, scan_code, desktop),
                Message::Pointer { buttons, x, y } => {
                    held.pointer(
                        x.min(size.width - 1),
                        y.min(size.height - 1),
                        buttons,
                        desktop,
                    );
                }
                Message::Clipboard { length } => skip = length as usize,
            }
        }
        data.drain(..used);

        let Some(incremental) = wanted else { continue };
        if Instant::now() < next_update {
            continue;
        }
        next_update = Instant::now() + UPDATE_INTERVAL;
        desktop.grab(&mut frame)?;
        if !incremental {
            shown.clear();
        }
        let mut update = Update::new();
        if offer_raw_keys {
            update.offer_raw_keys();
        }
        for area in areas::changed(&shown, &frame, size) {
            if use_zrle {
                update.zrle(area, &frame, size.width, format, &mut zrle)?;
            } else {
                update.raw(area, &frame, size.width, format);
            }
        }
        let Some(update) = update.finish() else {
            continue;
        };
        stream.write_all(&update)?;
        std::mem::swap(&mut frame, &mut shown);
        offer_raw_keys = false;
        wanted = None;
    }
}

/// The keys and buttons the viewer holds down.
#[derive(Debug, Default)]
struct Held {
    /// By scan code, or by key symbol if the viewer sent no scan code.
    keys: HashMap<(bool, u32), Key>,
    x: u16,
    y: u16,
    buttons: u8,
}

impl Held {
    fn key(&mut self, down: bool, keysym: u32, scan_code: Option<u32>, desktop: &mut impl Desktop) {
        // Shift can change the symbol between press and release: a, then A.
        let letter = u8::try_from(keysym).map_or(keysym, |k| k.to_ascii_lowercase().into());
        let id = scan_code.map_or((false, letter), |code| (true, code));
        if !down {
            if let Some(key) = self.keys.remove(&id) {
                desktop.send(Input::Key { key, down });
            }
            return;
        }
        let key = if let Some(code) = scan_code {
            keys::from_scan_code(code)
        } else {
            let shortcut = self.keys.values().any(|key| keys::makes_shortcuts(*key));
            keys::from_keysym(keysym, shortcut)
        };
        let Some(key) = key else { return };
        if !matches!(key, Key::Text(_)) {
            self.keys.insert(id, key);
        }
        desktop.send(Input::Key { key, down });
    }

    fn pointer(&mut self, x: u16, y: u16, now: u8, desktop: &mut impl Desktop) {
        let before = std::mem::replace(&mut self.buttons, now);
        (self.x, self.y) = (x, y);
        desktop.send(Input::Pointer { x, y, before, now });
    }

    fn release(&mut self, desktop: &mut impl Desktop) {
        for (_, key) in self.keys.drain() {
            desktop.send(Input::Key { key, down: false });
        }
        if self.buttons != 0 {
            self.pointer(self.x, self.y, 0, desktop);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::thread;

    use super::*;

    const SIZE: Size = Size {
        width: 4,
        height: 2,
    };
    const FULL_UPDATE: [u8; 10] = [3, 0, 0, 0, 0, 0, 0, 4, 0, 2];
    const CHANGES: [u8; 10] = [3, 1, 0, 0, 0, 0, 0, 4, 0, 2];
    const TICK: Duration = Duration::from_secs(5);

    /// A viewer connected over TCP to a screen that shows the last byte sent to
    /// `paint` in every place.
    struct Viewer {
        stream: TcpStream,
        inputs: Receiver<Input>,
        paint: Sender<u8>,
        session: thread::JoinHandle<Result<(), Error>>,
    }

    struct Painting {
        colour: u8,
        painted: Receiver<u8>,
        inputs: Sender<Input>,
    }

    impl Desktop for Painting {
        fn grab(&mut self, frame: &mut Vec<u8>) -> Result<(), Error> {
            self.colour = self.painted.try_iter().last().unwrap_or(self.colour);
            frame.clear();
            frame.resize(4 * 2 * 4, self.colour);
            Ok(())
        }

        fn send(&mut self, input: Input) {
            self.inputs.send(input).unwrap();
        }
    }

    fn connect() -> Viewer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        stream.set_read_timeout(Some(TICK)).unwrap();
        let server = listener.accept().unwrap().0;
        let (input_sender, inputs) = channel();
        let (paint, painted) = channel();
        let mut desktop = Painting {
            colour: 7,
            painted,
            inputs: input_sender,
        };
        let session = thread::spawn(move || serve(server, SIZE, &mut desktop));
        stream.write_all(b"RFB 003.008\n\x01\x01").unwrap();
        stream.read_exact(&mut [0; 12 + 2 + 4 + 28]).unwrap();
        Viewer {
            stream,
            inputs,
            paint,
            session,
        }
    }

    impl Viewer {
        fn read<const N: usize>(&mut self) -> [u8; N] {
            let mut data = [0; N];
            self.stream.read_exact(&mut data).unwrap();
            data
        }

        fn send(&mut self, data: &[u8]) {
            self.stream.write_all(data).unwrap();
        }

        fn input(&self) -> Input {
            self.inputs.recv_timeout(TICK).unwrap()
        }

        fn leave(self) -> Vec<Input> {
            drop(self.stream);
            self.session.join().unwrap().unwrap();
            self.inputs.try_iter().collect()
        }
    }

    #[test]
    fn sends_the_screen_and_then_only_when_it_changes() {
        let mut viewer = connect();
        viewer.send(&FULL_UPDATE);
        let first: [u8; 16 + 32] = viewer.read();
        assert_eq!(first[16..], [7; 32]);

        viewer.send(&CHANGES);
        viewer
            .stream
            .set_read_timeout(Some(Duration::from_millis(200)))
            .unwrap();
        assert!(viewer.stream.read(&mut [0]).is_err(), "nothing changed");

        viewer.stream.set_read_timeout(Some(TICK)).unwrap();
        viewer.paint.send(9).unwrap();
        let second: [u8; 16 + 32] = viewer.read();
        assert_eq!(second[16..], [9; 32]);
        assert_eq!(viewer.leave(), []);
    }

    #[test]
    fn offers_scan_codes_once_to_viewers_that_know_them() {
        let mut viewer = connect();
        viewer.send(&[2, 0, 0, 1, 0xff, 0xff, 0xfe, 0xfe]);
        viewer.send(&FULL_UPDATE);
        let first: [u8; 4 + 12 + 12 + 32] = viewer.read();
        assert_eq!(first[3], 2);
        viewer.send(&FULL_UPDATE);
        let second: [u8; 4 + 12 + 32] = viewer.read();
        assert_eq!(second[3], 1);
    }

    #[test]
    fn releases_what_was_held_when_the_viewer_leaves() {
        let mut viewer = connect();
        viewer.send(&[255, 0, 0, 1, 0, 0, 0, 0x61, 0, 0, 0, 0x1e]);
        viewer.send(&[5, 1, 0, 3, 0, 200]);
        let key = Key::Scan {
            code: 0x1e,
            extended: false,
        };
        assert_eq!(viewer.input(), Input::Key { key, down: true });
        // The place is kept inside the screen.
        let press = Input::Pointer {
            x: 3,
            y: 1,
            before: 0,
            now: 1,
        };
        assert_eq!(viewer.input(), press);
        let release = Input::Pointer {
            x: 3,
            y: 1,
            before: 1,
            now: 0,
        };
        assert_eq!(viewer.leave(), [Input::Key { key, down: false }, release]);
    }

    #[test]
    fn a_shortcut_works_without_scan_codes() {
        let mut viewer = connect();
        let ctrl = Key::Virtual {
            code: 0xa2,
            extended: false,
        };
        let c = Key::Virtual {
            code: b'C',
            extended: false,
        };
        viewer.send(&[4, 1, 0, 0, 0, 0, 0xff, 0xe3, 4, 1, 0, 0, 0, 0, 0, 0x63]);
        viewer.send(&[4, 0, 0, 0, 0, 0, 0xff, 0xe3, 4, 0, 0, 0, 0, 0, 0, 0x43]);
        for (key, down) in [(ctrl, true), (c, true), (ctrl, false), (c, false)] {
            assert_eq!(viewer.input(), Input::Key { key, down });
        }
        assert_eq!(viewer.leave(), []);
    }

    #[test]
    fn skips_the_clipboard() {
        let mut viewer = connect();
        viewer.send(&[6, 0, 0, 0, 0, 0, 0x27, 0x10]);
        viewer.send(&[1; 10_000]);
        viewer.send(&[5, 0, 0, 1, 0, 1]);
        let moved = Input::Pointer {
            x: 1,
            y: 1,
            before: 0,
            now: 0,
        };
        assert_eq!(viewer.input(), moved);
    }
}
