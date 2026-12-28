use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// A connection to a broker's program, directly or through the tunnel.
#[derive(Debug)]
pub enum Stream {
    Direct(TcpStream),
    Through(UnixStream),
}

macro_rules! either {
    ($self:expr, $stream:ident => $what:expr) => {
        match $self {
            Stream::Direct($stream) => $what,
            Stream::Through($stream) => $what,
        }
    };
}

impl Stream {
    pub fn is_through(&self) -> bool {
        matches!(self, Stream::Through(_))
    }

    pub fn try_clone(&self) -> io::Result<Stream> {
        Ok(match self {
            Stream::Direct(stream) => Stream::Direct(stream.try_clone()?),
            Stream::Through(stream) => Stream::Through(stream.try_clone()?),
        })
    }

    /// Send what is written at once. ssh does already.
    pub fn set_nodelay(&self, on: bool) -> io::Result<()> {
        match self {
            Stream::Direct(stream) => stream.set_nodelay(on),
            Stream::Through(_) => Ok(()),
        }
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        either!(self, stream => stream.set_read_timeout(timeout))
    }

    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        either!(self, stream => stream.set_write_timeout(timeout))
    }

    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        either!(self, stream => stream.shutdown(how))
    }
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        either!(self, stream => stream.read(buffer))
    }
}

impl Write for Stream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        either!(self, stream => stream.write(buffer))
    }

    fn flush(&mut self) -> io::Result<()> {
        either!(self, stream => stream.flush())
    }
}
