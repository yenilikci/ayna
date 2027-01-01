//! One connected viewer, from the handshake to the end.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::ops::Range;
use std::time::{Duration, Instant};

use crate::areas;
use crate::clipboard::{self, News};
use crate::guard::Guard;
use crate::keys::{self, Key};
use crate::moves;
use crate::pixels::PixelFormat;
use crate::rfb::{self, Cursor, Error, Message, Size, Update};
use crate::wire::{Connection, Wire};
use crate::zrle::Zrle;

/// The shortest time between two updates.
const UPDATE_INTERVAL: Duration = Duration::from_millis(33);
/// The same while nothing happens, if each look costs the processor a lot.
const IDLE_INTERVAL: Duration = Duration::from_millis(500);
/// How long to wait for a message, at most, before looking at the clipboard again.
const LONGEST_WAIT: Duration = Duration::from_millis(100);
/// How long a viewer may take to come in. The person in front of it may have to
/// answer questions first.
const ENTRY: Duration = Duration::from_secs(120);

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
    /// Takes a new picture of the screen. All rows that differ from the last one
    /// are among those it returns.
    fn look(&mut self) -> Result<Range<u16>, Error>;
    /// The size of the last picture.
    fn size(&self) -> Size;
    /// The pixels of the last picture.
    fn pixels(&self) -> &[u8];
    /// How the mouse pointer looks, if that changed since the last call.
    fn cursor(&mut self) -> Option<Cursor>;
    /// Does what the viewer did.
    fn send(&mut self, input: Input);
    /// Shows the monitor with this number, counted from the left, or all of them
    /// for 0. Does nothing if there is no such monitor.
    fn show(&mut self, monitor: usize);
    /// Whether somebody copied something on this computer since the last call.
    fn copied(&mut self) -> bool;
    /// The text on the clipboard, if there is any.
    fn clipboard(&mut self) -> Option<String>;
    fn set_clipboard(&mut self, text: &str);
}

/// Lets a viewer in, or not. Without a guard, anyone may come in.
pub(crate) fn admit(stream: TcpStream, guard: Option<&Guard>) -> Result<Connection, Error> {
    let mut wire = Wire::new(stream, ENTRY)?;
    let minor = rfb::agree_on_version(&mut wire)?;
    if let Some(guard) = guard {
        return Ok(Connection::Encrypted(Box::new(guard.admit(wire, minor)?)));
    }
    rfb::admit_anyone(&mut wire, minor)?;
    Ok(Connection::Open(wire))
}

/// Serves one viewer until it leaves.
pub(crate) fn serve(
    mut connection: Connection,
    size: Size,
    desktop: &mut impl Desktop,
) -> Result<(), Error> {
    rfb::start(&mut connection, size)?;
    connection.keep()?;

    let mut held = Held::default();
    let result = exchange(&mut connection, size, desktop, &mut held);
    // Whatever ended the session, leave no key or button pressed.
    held.release(desktop);
    result
}

fn exchange(
    stream: &mut Connection,
    size: Size,
    desktop: &mut impl Desktop,
    held: &mut Held,
) -> Result<(), Error> {
    let mut chunk = [0; 4096];
    let mut data = Vec::new();
    // Bytes of a clipboard that are still to come, and are not used.
    let mut skip = 0_usize;
    let mut picture = Picture::new(size);
    // The update the viewer waits for, and whether it wants only changes.
    let mut wanted: Option<bool> = None;
    let mut next_update = Instant::now();
    let mut interval = UPDATE_INTERVAL;

    loop {
        // A message ends the wait early.
        let wait = match wanted {
            Some(_) => next_update.saturating_duration_since(Instant::now()),
            None => LONGEST_WAIT,
        };
        stream.wait(wait.clamp(Duration::from_millis(1), LONGEST_WAIT))?;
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
            if matches!(message, Message::Key { .. } | Message::Pointer { .. }) {
                // The screen is about to change.
                interval = UPDATE_INTERVAL;
                next_update = next_update.min(Instant::now() + interval);
            }
            match message {
                Message::PixelFormat(format) => picture.set_format(format),
                Message::Encodings(list) => {
                    picture.set_encodings(list);
                    if picture.knows(clipboard::EXTENDED) {
                        stream.write_all(&clipboard::capabilities())?;
                    }
                }
                Message::UpdateRequest { incremental } => {
                    wanted = Some(incremental && wanted.unwrap_or(true));
                }
                Message::Key {
                    down,
                    keysym,
                    scan_code,
                } => {
                    let monitor = held.key(down, keysym, scan_code, desktop);
                    // Another monitor can have another size.
                    if let Some(monitor) = monitor.filter(|_| picture.knows(rfb::NEW_SIZE)) {
                        desktop.show(monitor);
                    }
                }
                Message::Pointer { buttons, x, y } => {
                    held.pointer(
                        x.min(picture.size.width - 1),
                        y.min(picture.size.height - 1),
                        buttons,
                        desktop,
                    );
                }
                Message::Clipboard { extended, data } => {
                    if let Some(answer) = paste(extended, &data, desktop)? {
                        stream.write_all(&answer)?;
                    }
                }
                Message::LongClipboard { length } => skip = length as usize,
            }
        }
        data.drain(..used);

        if desktop.copied() {
            let text = desktop.clipboard();
            if picture.knows(clipboard::EXTENDED) {
                stream.write_all(&clipboard::notify(text.is_some()))?;
            } else if let Some(text) = text {
                stream.write_all(&clipboard::old(&text))?;
            }
        }
        stream.flush()?;

        let Some(incremental) = wanted else { continue };
        let started = Instant::now();
        if started < next_update {
            continue;
        }
        let update = picture.update(incremental, desktop)?;
        interval = picture.next_interval(interval);
        next_update = started + interval;
        if let Some(update) = update {
            stream.write_all(&update)?;
            stream.flush()?;
            wanted = None;
        }
    }
}

/// Does what a clipboard message says. Returns the answer, if it needs one.
fn paste(
    extended: bool,
    data: &[u8],
    desktop: &mut impl Desktop,
) -> Result<Option<Vec<u8>>, Error> {
    if !extended {
        desktop.set_clipboard(&clipboard::read_old(data));
        return Ok(None);
    }
    Ok(match clipboard::read(data) {
        Some(News::Available) => Some(clipboard::request()),
        Some(News::Asked) => Some(clipboard::notify(desktop.clipboard().is_some())),
        Some(News::Wanted) => match desktop.clipboard() {
            Some(text) => Some(clipboard::provide(&text)?),
            None => None,
        },
        Some(News::Text(text)) => {
            desktop.set_clipboard(&text);
            None
        }
        None => None,
    })
}

/// What the viewer knows about the screen, and how it wants to hear more.
#[derive(Debug)]
struct Picture {
    size: Size,
    /// The pixels the viewer has. Empty if it needs all of them.
    shown: Vec<u8>,
    /// The rows where the screen can differ from `shown`.
    behind: Range<u16>,
    format: PixelFormat,
    /// What the viewer understands.
    encodings: Vec<i32>,
    zrle: Zrle,
    /// Set until the viewer knows that it can send scan codes.
    offer_raw_keys: bool,
    cursor: Cursor,
    /// Set until the viewer has seen `cursor`, if it draws the pointer itself.
    send_cursor: bool,
    /// Set if the last look had to compare the whole screen and found nothing new.
    looked_in_vain: bool,
}

impl Picture {
    fn new(size: Size) -> Self {
        Self {
            size,
            shown: Vec::new(),
            behind: 0..size.height,
            format: PixelFormat::NATIVE,
            encodings: Vec::new(),
            zrle: Zrle::new(),
            offer_raw_keys: false,
            cursor: Cursor::default(),
            send_cursor: false,
            looked_in_vain: false,
        }
    }

    fn knows(&self, encoding: i32) -> bool {
        self.encodings.contains(&encoding)
    }

    fn set_format(&mut self, format: PixelFormat) {
        self.format = format;
        self.shown.clear();
        self.send_cursor = self.knows(rfb::CURSOR);
    }

    fn set_encodings(&mut self, encodings: Vec<i32>) {
        self.encodings = encodings;
        self.offer_raw_keys = self.knows(rfb::RAW_KEYS);
        self.send_cursor = self.knows(rfb::CURSOR);
    }

    /// Builds the next update, or nothing if the viewer has it all. It is for
    /// sending: the next one leaves out what is in this one.
    fn update(
        &mut self,
        incremental: bool,
        desktop: &mut impl Desktop,
    ) -> Result<Option<Vec<u8>>, Error> {
        let rows = desktop.look()?;
        let size = desktop.size();
        self.looked_in_vain = rows == (0..size.height);
        self.behind = areas::join(self.behind.clone(), rows);
        if !incremental {
            self.shown.clear();
        }
        let mut update = Update::new();
        if size != self.size {
            if !self.knows(rfb::NEW_SIZE) {
                return Err(Error::ScreenSize);
            }
            self.size = size;
            self.shown.clear();
            update.new_size(size);
            return Ok(update.finish());
        }
        if std::mem::take(&mut self.offer_raw_keys) {
            update.offer_raw_keys();
        }
        if let Some(cursor) = desktop.cursor() {
            self.cursor = cursor;
            self.send_cursor = self.knows(rfb::CURSOR);
        }
        if std::mem::take(&mut self.send_cursor) {
            update.cursor(&self.cursor, self.format);
        }
        if !self.behind.is_empty() || self.shown.is_empty() {
            self.add_changes(desktop.pixels(), &mut update)?;
            self.behind = 0..0;
        }
        let update = update.finish();
        self.looked_in_vain &= update.is_none();
        Ok(update)
    }

    /// How long to wait after the last look, which came after `interval`.
    fn next_interval(&self, interval: Duration) -> Duration {
        if self.looked_in_vain {
            (interval * 3 / 2).min(IDLE_INTERVAL)
        } else {
            // Not at once: a text cursor that blinks is no reason to hurry.
            (interval / 2).max(UPDATE_INTERVAL)
        }
    }

    fn add_changes(&mut self, frame: &[u8], update: &mut Update) -> Result<(), Error> {
        let width = self.size.width;
        let mut areas = areas::changed(&self.shown, frame, self.size, &self.behind);
        if self.knows(rfb::COPY) {
            let moves = moves::find(&self.shown, frame, self.size, &areas);
            for moved in &moves {
                update.copy(*moved);
                moved.apply(&mut self.shown, width);
            }
            if !moves.is_empty() {
                areas = areas::changed(&self.shown, frame, self.size, &self.behind);
            }
        }
        self.shown.resize(frame.len(), 0);
        for area in areas {
            if self.knows(rfb::ZRLE) {
                update.zrle(area, frame, width, self.format, &mut self.zrle)?;
            } else {
                update.raw(area, frame, width, self.format);
            }
            area.copy(frame, &mut self.shown, width);
        }
        Ok(())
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
    /// Presses or releases a key. Returns the number of a monitor instead if the
    /// viewer asks for one with the keys it holds.
    fn key(
        &mut self,
        down: bool,
        keysym: u32,
        scan_code: Option<u32>,
        desktop: &mut impl Desktop,
    ) -> Option<usize> {
        // Shift can change the symbol between press and release: a, then A.
        let letter = u8::try_from(keysym).map_or(keysym, |k| k.to_ascii_lowercase().into());
        let id = scan_code.map_or((false, letter), |code| (true, code));
        if !down {
            if let Some(key) = self.keys.remove(&id) {
                desktop.send(Input::Key { key, down });
            }
            return None;
        }
        let key = if let Some(code) = scan_code {
            keys::from_scan_code(code)
        } else {
            let shortcut = self.keys.values().any(|key| keys::makes_shortcuts(*key));
            keys::from_keysym(keysym, shortcut)
        };
        let key = key?;
        let held: Vec<Key> = self.keys.values().copied().collect();
        if let Some(monitor) = keys::chosen_monitor(key, &held) {
            for down in [true, false] {
                let key = keys::NOTHING;
                desktop.send(Input::Key { key, down });
            }
            return Some(monitor);
        }
        if !matches!(key, Key::Text(_)) {
            self.keys.insert(id, key);
        }
        desktop.send(Input::Key { key, down });
        None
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
    use crate::random::Random;

    const SIZE: Size = Size {
        width: 4,
        height: 2,
    };
    const TALL: Size = Size {
        width: 2,
        height: 4,
    };
    const FULL_UPDATE: [u8; 10] = [3, 0, 0, 0, 0, 0, 0, 4, 0, 2];
    const CHANGES: [u8; 10] = [3, 1, 0, 0, 0, 0, 0, 4, 0, 2];
    const TICK: Duration = Duration::from_secs(5);

    /// What can happen on the screen of the tests.
    enum Change {
        /// Every byte of every pixel gets this value.
        Colour(u8),
        Cursor(Cursor),
        Size(Size),
        /// Somebody copies this.
        Copy(&'static str),
    }

    /// A viewer connected over TCP to a screen that changes as `changes` says.
    struct Viewer {
        stream: TcpStream,
        inputs: Receiver<Input>,
        changes: Sender<Change>,
        session: thread::JoinHandle<Result<(), Error>>,
    }

    struct Painting {
        changed: bool,
        frame: Vec<u8>,
        cursor: Option<Cursor>,
        size: Size,
        clipboard: Option<String>,
        copied: bool,
        changes: Receiver<Change>,
        inputs: Sender<Input>,
    }

    impl Painting {
        fn notice(&mut self) {
            for change in self.changes.try_iter() {
                match change {
                    Change::Colour(colour) => {
                        self.frame.fill(colour);
                        self.changed = true;
                    }
                    Change::Cursor(cursor) => self.cursor = Some(cursor),
                    Change::Size(size) => {
                        self.size = size;
                        self.changed = true;
                    }
                    Change::Copy(text) => {
                        self.clipboard = Some(text.into());
                        self.copied = true;
                    }
                }
            }
        }
    }

    impl Desktop for Painting {
        fn look(&mut self) -> Result<Range<u16>, Error> {
            self.notice();
            let changed = std::mem::take(&mut self.changed);
            Ok(0..if changed { self.size.height } else { 0 })
        }

        fn size(&self) -> Size {
            self.size
        }

        fn pixels(&self) -> &[u8] {
            &self.frame
        }

        fn cursor(&mut self) -> Option<Cursor> {
            self.cursor.take()
        }

        fn send(&mut self, input: Input) {
            self.inputs.send(input).unwrap();
        }

        fn show(&mut self, monitor: usize) {
            // As many pixels for every monitor, in another shape.
            self.size = if monitor == 0 { SIZE } else { TALL };
            self.changed = true;
        }

        fn copied(&mut self) -> bool {
            self.notice();
            std::mem::take(&mut self.copied)
        }

        fn clipboard(&mut self) -> Option<String> {
            self.clipboard.clone()
        }

        fn set_clipboard(&mut self, text: &str) {
            self.clipboard = Some(text.into());
        }
    }

    fn connect() -> Viewer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        stream.set_read_timeout(Some(TICK)).unwrap();
        let server = listener.accept().unwrap().0;
        let (input_sender, inputs) = channel();
        let (change_sender, changes) = channel();
        let mut desktop = Painting {
            changed: false,
            frame: vec![7; 4 * 2 * 4],
            cursor: None,
            size: SIZE,
            clipboard: None,
            copied: false,
            changes,
            inputs: input_sender,
        };
        let session = thread::spawn(move || serve(admit(server, None)?, SIZE, &mut desktop));
        stream.write_all(b"RFB 003.008\n\x01\x01").unwrap();
        stream.read_exact(&mut [0; 12 + 2 + 4 + 28]).unwrap();
        Viewer {
            stream,
            inputs,
            changes: change_sender,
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
        viewer.changes.send(Change::Colour(9)).unwrap();
        let second: [u8; 16 + 32] = viewer.read();
        assert_eq!(second[16..], [9; 32]);
        assert_eq!(viewer.leave(), []);
    }

    #[test]
    fn looks_less_often_while_nothing_happens() {
        let (change, changes) = channel();
        let mut desktop = Painting {
            changed: true,
            frame: vec![7; 4 * 2 * 4],
            cursor: None,
            size: SIZE,
            clipboard: None,
            copied: false,
            changes,
            inputs: channel().0,
        };
        let mut picture = Picture::new(SIZE);
        let mut look = |interval| {
            picture.update(true, &mut desktop).unwrap();
            picture.next_interval(interval)
        };
        assert_eq!(look(UPDATE_INTERVAL), UPDATE_INTERVAL, "the first picture");
        // The same colour again: the whole screen was compared for nothing.
        let mut interval = UPDATE_INTERVAL;
        for _ in 0..20 {
            change.send(Change::Colour(7)).unwrap();
            let longer = look(interval);
            assert!(longer > interval || longer == IDLE_INTERVAL);
            interval = longer;
        }
        assert_eq!(interval, IDLE_INTERVAL);
        change.send(Change::Colour(9)).unwrap();
        assert_eq!(look(interval), IDLE_INTERVAL / 2, "something new");
        // The screen says itself that nothing changed, which costs nothing.
        assert_eq!(look(UPDATE_INTERVAL), UPDATE_INTERVAL);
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
    fn sends_a_new_cursor_even_if_the_screen_is_the_same() {
        let mut viewer = connect();
        viewer.send(&[2, 0, 0, 1, 0xff, 0xff, 0xff, 0x11]);
        viewer.send(&FULL_UPDATE);
        // No pointer yet, and the screen.
        let first: [u8; 4 + 12 + 12 + 32] = viewer.read();
        assert_eq!(first[3], 2);
        let size = Size {
            width: 1,
            height: 1,
        };
        let cursor = Cursor {
            size,
            hot_spot: (0, 0),
            pixels: vec![1, 2, 3, 0],
            visible: vec![true],
        };
        viewer.changes.send(Change::Cursor(cursor)).unwrap();
        viewer.send(&CHANGES);
        let second: [u8; 4 + 12 + 5] = viewer.read();
        assert_eq!(second[3], 1);
        assert_eq!(second[16..], [1, 2, 3, 0, 0x80]);
    }

    #[test]
    fn follows_a_new_screen_size_if_the_viewer_can() {
        let mut viewer = connect();
        viewer.send(&[2, 0, 0, 1, 0xff, 0xff, 0xff, 0x21]);
        viewer.send(&FULL_UPDATE);
        let _: [u8; 4 + 12 + 32] = viewer.read();
        viewer.changes.send(Change::Size(TALL)).unwrap();
        viewer.send(&CHANGES);
        let told: [u8; 16] = viewer.read();
        assert_eq!(
            told,
            [0, 0, 0, 1, 0, 0, 0, 0, 0, 2, 0, 4, 0xff, 0xff, 0xff, 0x21]
        );
        viewer.send(&CHANGES);
        let all: [u8; 4 + 12 + 32] = viewer.read();
        assert_eq!(all[4..12], [0, 0, 0, 0, 0, 2, 0, 4]);

        let mut viewer = connect();
        viewer.changes.send(Change::Size(TALL)).unwrap();
        viewer.send(&FULL_UPDATE);
        let end = viewer.session.join().unwrap();
        assert!(matches!(end, Err(Error::ScreenSize)));
    }

    /// A message that presses or releases the key with this scan code.
    fn scan(down: bool, code: u8) -> [u8; 12] {
        [255, 0, 0, down.into(), 0, 0, 0, 0, 0, 0, 0, code]
    }

    #[test]
    fn shows_another_monitor_on_ctrl_alt_shift_and_a_digit() {
        let nothing = [true, false].map(|down| Input::Key {
            key: keys::NOTHING,
            down,
        });
        let mut viewer = connect();
        viewer.send(&[2, 0, 0, 1, 0xff, 0xff, 0xff, 0x21]);
        viewer.send(&FULL_UPDATE);
        let _: [u8; 4 + 12 + 32] = viewer.read();
        for code in [0x1d, 0x38, 0x2a] {
            viewer.send(&scan(true, code));
            viewer.input();
        }
        viewer.send(&scan(true, 3));
        viewer.send(&scan(false, 3));
        assert_eq!([viewer.input(), viewer.input()], nothing);
        viewer.send(&CHANGES);
        let told: [u8; 16] = viewer.read();
        assert_eq!(told[8..12], [0, 2, 0, 4]);
        assert_eq!(viewer.leave().len(), 3, "only the three keys are let go");

        // A viewer that cannot follow a new size keeps its picture.
        let mut viewer = connect();
        for code in [0x1d, 0x38, 0x2a, 3] {
            viewer.send(&scan(true, code));
        }
        viewer.send(&FULL_UPDATE);
        let first: [u8; 16] = viewer.read();
        assert_eq!(first[8..12], [0, 4, 0, 2]);
    }

    #[test]
    fn shares_the_clipboard_in_both_directions() {
        // The same messages, as the viewer sends them.
        let from_viewer = |mut message: Vec<u8>| {
            message[0] = 6;
            message
        };
        let mut viewer = connect();
        viewer.send(&[2, 0, 0, 1, 0xc0, 0xa1, 0xe5, 0xce]);
        let hello: [u8; 16] = viewer.read();
        assert_eq!(hello[..], clipboard::capabilities());

        viewer.changes.send(Change::Copy("ışık")).unwrap();
        let news: [u8; 12] = viewer.read();
        assert_eq!(news[..], clipboard::notify(true));
        viewer.send(&from_viewer(clipboard::request()));
        let expected = clipboard::provide("ışık").unwrap();
        let mut text = vec![0; expected.len()];
        viewer.stream.read_exact(&mut text).unwrap();
        assert_eq!(text, expected);

        viewer.send(&from_viewer(clipboard::notify(true)));
        let question: [u8; 12] = viewer.read();
        assert_eq!(question[..], clipboard::request());
        let given = clipboard::provide("gölge").unwrap();
        viewer.send(&from_viewer(given.clone()));
        viewer.send(&from_viewer(clipboard::request()));
        let mut text = vec![0; given.len()];
        viewer.stream.read_exact(&mut text).unwrap();
        assert_eq!(text, given);
    }

    #[test]
    fn shares_the_clipboard_with_an_old_viewer() {
        let mut viewer = connect();
        viewer.changes.send(Change::Copy("aşk")).unwrap();
        let text: [u8; 11] = viewer.read();
        assert_eq!(text, *b"\x03\0\0\0\0\0\0\x03a?k");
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

    /// A message that a viewer could send, with random content.
    fn random_message(random: &mut Random) -> Vec<u8> {
        const KNOWN: [i32; 6] = [
            rfb::ZRLE,
            rfb::RAW_KEYS,
            rfb::CURSOR,
            rfb::NEW_SIZE,
            clipboard::EXTENDED,
            0,
        ];
        match random.below(9) {
            0 => {
                let mut message = vec![0; 4];
                let bits = [8, 16, 32][random.below(3)];
                message.extend([bits, random.byte(), random.byte(), 1]);
                message.extend(random.bytes(6));
                message.extend([0; 3].map(|_| random.byte() % bits));
                message.extend([0; 3]);
                message
            }
            1 => {
                let count = random.below(KNOWN.len() + 1);
                let mut message = vec![2, 0, 0, u8::try_from(count).unwrap()];
                for _ in 0..count {
                    message.extend(KNOWN[random.below(KNOWN.len())].to_be_bytes());
                }
                message
            }
            2 => [&[3][..], &random.bytes(9)].concat(),
            3 => [&[4][..], &random.bytes(7)].concat(),
            4 => [&[5][..], &random.bytes(5)].concat(),
            5 => [&[255, 0][..], &random.bytes(6), &[0, 0, 0, random.byte()]].concat(),
            6 => {
                let text = random.bytes(5);
                [&[6, 0, 0, 0, 0, 0, 0, 5][..], &text].concat()
            }
            7 => {
                // The messages of the viewer look like those of ayna.
                let mut message = match random.below(4) {
                    0 => clipboard::capabilities(),
                    1 => clipboard::request(),
                    2 => clipboard::notify(true),
                    _ => clipboard::provide("ş").unwrap(),
                };
                message[0] = 6;
                message
            }
            _ => FULL_UPDATE.into(),
        }
    }

    #[test]
    fn survives_random_viewers_and_holds_no_key() {
        for seed in 0..200 {
            let mut random = Random::new(seed);
            let mut viewer = connect();
            // Takes all that the session sends, so that it never has to wait.
            let mut stream = viewer.stream.try_clone().unwrap();
            let reader = thread::spawn(move || std::io::copy(&mut stream, &mut std::io::sink()));
            let mut data = Vec::new();
            for _ in 0..100 {
                let mut message = random_message(&mut random);
                if random.below(200) == 0 {
                    random.damage(&mut message);
                }
                data.extend(message);
            }
            viewer.changes.send(Change::Copy("ğ")).unwrap();
            while !data.is_empty() {
                let rest = data.split_off((1 + random.below(600)).min(data.len()));
                // The session ends at a message that it does not know.
                if viewer.stream.write_all(&data).is_err() {
                    break;
                }
                data = rest;
            }
            let _ = viewer.stream.shutdown(std::net::Shutdown::Write);
            let _ = viewer.session.join().expect("the session panicked");
            drop(viewer.stream);
            let _ = reader.join().unwrap();

            let (mut keys, mut pressed) = (HashMap::new(), 0);
            for input in viewer.inputs.try_iter() {
                match input {
                    Input::Key {
                        key: Key::Text(_), ..
                    } => {}
                    Input::Key { key, down } => {
                        keys.insert(format!("{key:?}"), down);
                    }
                    Input::Pointer { now, .. } => pressed = now,
                }
            }
            keys.retain(|_, down| *down);
            assert!(keys.is_empty(), "seed {seed}: {keys:?} are still down");
            assert_eq!(pressed, 0, "seed {seed}");
        }
    }
}
