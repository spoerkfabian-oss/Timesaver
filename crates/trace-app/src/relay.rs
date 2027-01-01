//! A live view passes everything that programs send on to the measuring in the background, so that
//! this does not miss anything while the live view has the port.
//!
//! What is passed on is the same trace, in parts with their length in front. An empty part says
//! that the program is gone. If the connection ends without one, only the live view is gone.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How long connecting and sending may take. The live view and the program come first.
const PATIENCE: Duration = Duration::from_millis(500);

/// The connection to the measuring in the background for one program.
#[derive(Debug)]
pub(crate) struct Relay(TcpStream);

impl Relay {
    /// `None` if nobody listens.
    pub(crate) fn connect(port: u16) -> Option<Self> {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let stream = TcpStream::connect_timeout(&address, PATIENCE).ok()?;
        stream.set_write_timeout(Some(PATIENCE)).ok()?;
        Some(Self(stream))
    }

    fn send(&mut self, part: &[u8]) -> io::Result<()> {
        let length = u32::try_from(part.len()).map_err(io::Error::other)?;
        self.0.write_all(&length.to_le_bytes())?;
        self.0.write_all(part)
    }
}

/// Reads from a program and passes everything on.
pub(crate) struct Passing<R, F> {
    input: R,
    /// `None` if nobody listens, or not any more.
    relay: Option<Relay>,
    /// Whether the live view has closed the connection, and not the program.
    is_closed: F,
}

impl<R: Read, F: Fn() -> bool> Passing<R, F> {
    pub(crate) fn new(input: R, relay: Option<Relay>, is_closed: F) -> Self {
        Self {
            input,
            relay,
            is_closed,
        }
    }
}

impl<R: Read, F: Fn() -> bool> Read for Passing<R, F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let result = self.input.read(buffer);
        let read = match &result {
            Ok(read) => *read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return result,
            Err(_) => 0,
        };
        let Some(relay) = &mut self.relay else {
            return result;
        };
        if read > 0 {
            if relay.send(&buffer[..read]).is_err() {
                self.relay = None;
            }
        } else if !buffer.is_empty() {
            if !(self.is_closed)() {
                // If this fails, the other side is gone too.
                let _ = relay.send(&[]);
            }
            self.relay = None;
        }
        result
    }
}

/// Puts the parts together again.
pub(crate) struct Parts<R> {
    input: R,
    /// What is left of the current part.
    left: u32,
    /// Set once it is certain that the program is gone.
    program_ended: Arc<AtomicBool>,
}

impl<R: Read> Parts<R> {
    pub(crate) fn new(input: R, program_ended: Arc<AtomicBool>) -> Self {
        Self {
            input,
            left: 0,
            program_ended,
        }
    }
}

impl<R: Read> Read for Parts<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() || self.program_ended.load(Ordering::SeqCst) {
            return Ok(0);
        }
        if self.left == 0 {
            let mut length = [0; 4];
            match self.input.read_exact(&mut length) {
                Ok(()) => self.left = u32::from_le_bytes(length),
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(0),
                Err(error) => return Err(error),
            }
            if self.left == 0 {
                self.program_ended.store(true, Ordering::SeqCst);
                return Ok(0);
            }
        }
        let wanted = buffer.len().min(self.left as usize);
        let read = self.input.read(&mut buffer[..wanted])?;
        self.left -= read as u32;
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    /// What arrives of some bytes, and whether the program is known to be gone.
    fn passed(bytes: &[u8], is_closed: bool) -> (Vec<u8>, bool) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let receiving = thread::spawn(move || {
            let ended = Arc::new(AtomicBool::new(false));
            let (stream, _) = listener.accept().unwrap();
            let mut all = Vec::new();
            let mut parts = Parts::new(stream, Arc::clone(&ended));
            parts.read_to_end(&mut all).unwrap();
            (all, ended.load(Ordering::SeqCst))
        });
        let mut passing = Passing::new(bytes, Relay::connect(port), || is_closed);
        let mut copy = Vec::new();
        passing.read_to_end(&mut copy).unwrap();
        assert_eq!(copy, bytes);
        receiving.join().unwrap()
    }

    #[test]
    fn everything_arrives_and_tells_who_has_gone() {
        let bytes: Vec<u8> = (0..100_000_u32)
            .map(|number| (number % 251) as u8)
            .collect();
        assert_eq!(passed(&bytes, false), (bytes.clone(), true));
        assert_eq!(passed(&bytes, true), (bytes, false));
    }

    #[test]
    fn a_program_is_read_also_if_the_measuring_goes_away() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let relay = Relay::connect(listener.local_addr().unwrap().port());
        assert!(relay.is_some());
        drop(listener.accept().unwrap());
        drop(listener);
        let bytes = vec![7; 10_000_000];
        let mut copy = Vec::new();
        let mut passing = Passing::new(&*bytes, relay, || false);
        passing.read_to_end(&mut copy).unwrap();
        assert!(copy == bytes && passing.relay.is_none());
    }
}
