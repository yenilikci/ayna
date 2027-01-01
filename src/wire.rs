//! The connection to a viewer.

use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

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

    /// Lets the viewer stay. From now on, reading waits only for `poll`.
    pub(crate) fn keep(&mut self, poll: Duration) -> io::Result<()> {
        self.deadline = None;
        self.stream.set_read_timeout(Some(poll))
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
