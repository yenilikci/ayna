//! Takes connections, and decides which viewer sees the screen.

use std::fmt::Display;
use std::io::ErrorKind;
use std::net::{IpAddr, Shutdown, TcpListener, TcpStream};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::thread;
use std::time::Duration;

use crate::guard::Guard;
use crate::rfb::Error;
use crate::session::{self, Desktop};
use crate::win;

/// How many viewers may be at the door at once, from one address and from all.
/// More would only be somebody who wants to keep others out.
const WAITING_PER_ADDRESS: usize = 4;
const WAITING: usize = 32;

#[derive(Default)]
pub(crate) struct Server {
    /// Decides who may come in. Without one, everybody may.
    guard: Option<Guard>,
    /// The addresses of the viewers that are not in yet.
    waiting: Mutex<Vec<IpAddr>>,
    /// The socket of the viewer that came in last.
    newest: Mutex<Option<Arc<TcpStream>>>,
    /// Held by the viewer that sees the screen.
    screen: Mutex<()>,
}

impl Server {
    pub(crate) fn new(guard: Option<Guard>) -> Self {
        Self {
            guard,
            ..Self::default()
        }
    }

    /// Takes connections forever. `open` makes the screen for the viewer at
    /// an address.
    pub(crate) fn run<D: Desktop>(
        self: Arc<Self>,
        listener: &TcpListener,
        open: impl Fn(IpAddr) -> Result<D, Error> + Copy + Send + 'static,
    ) -> ! {
        loop {
            // A viewer that is gone already is an error here.
            let (stream, viewer) = match listener.accept() {
                Ok(accepted) => accepted,
                // Somebody who does this all the time must not slow others down.
                Err(err) if err.kind() == ErrorKind::ConnectionReset => continue,
                Err(err) => {
                    say(format!("error: {err}"));
                    thread::sleep(Duration::from_millis(100));
                    continue;
                }
            };
            let Some(place) = Place::take(&self, viewer.ip()) else {
                say(format!("{viewer} was refused: too many are waiting"));
                continue;
            };
            let this = Arc::clone(&self);
            let thread = thread::Builder::new().spawn(move || {
                // An error ends this session, not the server.
                match this.receive(stream, place, &viewer, open) {
                    Ok(()) => say(format!("{viewer} left")),
                    Err(Error::Io(err)) if err.kind() == ErrorKind::UnexpectedEof => {
                        say(format!("{viewer} left before it was in"));
                    }
                    Err(err) => say(format!("{viewer} was disconnected: {err}")),
                }
            });
            if let Err(err) = thread {
                say(format!("error: {err}"));
            }
        }
    }

    /// Ends the session of the viewer that is in, so that no key stays pressed.
    /// Call it right before the program ends.
    pub(crate) fn stop(&self) {
        // Nobody else comes in while this is locked.
        let newest = lock(&self.newest);
        if let Some(socket) = newest.as_ref() {
            win::hang_up(socket);
        }
        // Not forever: a session that hangs must not keep the program open.
        for _ in 0..200 {
            if !matches!(self.screen.try_lock(), Err(TryLockError::WouldBlock)) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn receive<D: Desktop>(
        &self,
        stream: TcpStream,
        place: Place,
        name: &impl Display,
        open: impl Fn(IpAddr) -> Result<D, Error>,
    ) -> Result<(), Error> {
        let socket = stream.try_clone().map(Arc::new);
        let connection = session::admit(stream, self.guard.as_ref());
        let address = place.address;
        drop(place);
        let (socket, connection) = (socket?, connection?);

        say(format!("{name} connected"));
        // The last one may be a dead socket of the same person, so it has to go.
        let last = lock(&self.newest).replace(Arc::clone(&socket));
        if let Some(last) = last {
            win::hang_up(&last);
        }
        let screen = lock(&self.screen);
        let result = open(address)
            .and_then(|mut desktop| session::serve(connection, desktop.size(), &mut desktop));
        drop(screen);
        // `newest` still has the socket, which would keep it open.
        let _ = socket.shutdown(Shutdown::Both);
        result
    }
}

/// The place of one viewer at the door. It is free again when this goes, even if
/// the thread of the viewer panics.
struct Place {
    server: Arc<Server>,
    address: IpAddr,
}

impl Place {
    /// Takes a place, if there is room.
    fn take(server: &Arc<Server>, address: IpAddr) -> Option<Self> {
        let mut waiting = lock(&server.waiting);
        let same = waiting.iter().filter(|other| **other == address).count();
        if same >= WAITING_PER_ADDRESS || waiting.len() >= WAITING {
            return None;
        }
        waiting.push(address);
        Some(Self {
            server: Arc::clone(server),
            address,
        })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut waiting = lock(&self.server.waiting);
        if let Some(place) = waiting.iter().position(|other| *other == self.address) {
            waiting.swap_remove(place);
        }
    }
}

/// Writes a line for the person at this computer, without waiting for it: a
/// console stops all writing while somebody selects text in it.
fn say(line: String) {
    static LINES: OnceLock<SyncSender<String>> = OnceLock::new();
    let lines = LINES.get_or_init(|| {
        let (sender, lines) = sync_channel(1000);
        // Without this thread there are no lines, but still a server.
        let _ = thread::Builder::new().spawn(move || {
            for line in lines {
                println!("{line}");
            }
        });
        sender
    });
    // If nobody has read the last thousand, this one is lost.
    let _ = lines.try_send(line);
}

/// A thread that panicked leaves nothing half done behind these locks.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::SocketAddr;
    use std::ops::Range;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::rfb::{Cursor, Size};
    use crate::session::Input;

    /// A square screen.
    struct Grey {
        side: u16,
        pixels: Vec<u8>,
        /// How many keys the viewers released.
        released: &'static AtomicUsize,
    }

    impl Desktop for Grey {
        fn look(&mut self) -> Result<Range<u16>, Error> {
            Ok(0..self.side)
        }

        fn size(&self) -> Size {
            Size {
                width: self.side,
                height: self.side,
            }
        }

        fn pixels(&self) -> &[u8] {
            &self.pixels
        }

        fn cursor(&mut self) -> Option<Cursor> {
            None
        }

        fn send(&mut self, input: Input) {
            if let Input::Key { down: false, .. } = input {
                self.released.fetch_add(1, Ordering::Relaxed);
            }
        }

        fn show(&mut self, _: usize) {}

        fn copied(&mut self) -> bool {
            false
        }

        fn clipboard(&mut self) -> Option<String> {
            None
        }

        fn set_clipboard(&mut self, _: &str) {}
    }

    fn start() -> SocketAddr {
        start_with(Arc::default(), 1).0
    }

    /// Returns also how many keys the viewers released so far.
    fn start_with(server: Arc<Server>, side: u16) -> (SocketAddr, &'static AtomicUsize) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let released: &AtomicUsize = Box::leak(Box::default());
        let open = move |_| {
            Ok(Grey {
                side,
                pixels: vec![7; usize::from(side).pow(2) * 4],
                released,
            })
        };
        thread::spawn(move || server.run(&listener, open));
        (address, released)
    }

    fn knock(address: SocketAddr) -> TcpStream {
        let stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
    }

    /// Connects, and returns when the screen is there.
    fn enter(address: SocketAddr) -> TcpStream {
        let mut stream = knock(address);
        stream.write_all(b"RFB 003.008\n\x01\x01").unwrap();
        stream.read_exact(&mut [0; 12 + 2 + 4 + 28]).unwrap();
        stream
    }

    /// Whether the other side closed the socket.
    fn is_closed(stream: &mut TcpStream) -> bool {
        match stream.read(&mut [0; 64]) {
            Ok(count) => count == 0,
            // Closing with unread data resets the socket.
            Err(err) => err.kind() != ErrorKind::TimedOut,
        }
    }

    #[test]
    fn a_new_viewer_takes_the_place_of_the_last_one() {
        let address = start();
        let mut first = enter(address);
        let mut second = enter(address);
        assert!(is_closed(&mut first));
        second.write_all(&[3, 0, 0, 0, 0, 0, 0, 1, 0, 1]).unwrap();
        second.read_exact(&mut [0; 4 + 12 + 4]).unwrap();
    }

    #[test]
    fn stopping_releases_the_keys_of_the_viewer() {
        let server = Arc::new(Server::default());
        server.stop();
        let (address, released) = start_with(Arc::clone(&server), 1);
        let mut viewer = enter(address);
        // Presses Ctrl, and asks for the screen to know that it arrived.
        viewer.write_all(&[4, 1, 0, 0, 0, 0, 0xff, 0xe3]).unwrap();
        viewer.write_all(&[3, 0, 0, 0, 0, 0, 0, 1, 0, 1]).unwrap();
        viewer.read_exact(&mut [0; 4 + 12 + 4]).unwrap();
        assert_eq!(released.load(Ordering::Relaxed), 0);
        server.stop();
        assert_eq!(released.load(Ordering::Relaxed), 1);
        assert!(is_closed(&mut viewer));
    }

    #[test]
    fn stopping_releases_the_keys_of_a_viewer_that_does_not_read() {
        let server = Arc::new(Server::default());
        let (address, released) = start_with(Arc::clone(&server), 4000);
        let mut viewer = enter(address);
        viewer.write_all(&[4, 1, 0, 0, 0, 0, 0xff, 0xe3]).unwrap();
        // The first answer fits into the sockets, and the second does not.
        for _ in 0..2 {
            viewer.write_all(&[3, 0, 0, 0, 0, 0, 0, 1, 0, 1]).unwrap();
            thread::sleep(Duration::from_secs(1));
        }
        server.stop();
        assert_eq!(released.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn those_who_wait_do_not_keep_a_viewer_out() {
        let address = start();
        let _viewer = enter(address);
        let mut waiting: Vec<_> = (0..WAITING_PER_ADDRESS)
            .map(|_| {
                let mut stream = knock(address);
                stream.read_exact(&mut [0; 12]).unwrap();
                stream
            })
            .collect();
        assert!(is_closed(&mut knock(address)));
        // One gives up, which makes room.
        waiting.pop();
        thread::sleep(Duration::from_millis(200));
        enter(address);
    }

    #[test]
    fn a_panic_at_the_door_frees_the_place() {
        let server = Arc::new(Server::default());
        let address = IpAddr::from([127, 0, 0, 1]);
        for _ in 0..=WAITING_PER_ADDRESS {
            let place = Place::take(&server, address).unwrap();
            let thread = thread::spawn(move || {
                let _place = place;
                panic!("this one is on purpose");
            });
            assert!(thread.join().is_err());
        }
    }
}
