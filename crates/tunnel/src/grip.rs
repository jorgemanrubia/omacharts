//! A hold on a running ssh and whatever it runs to connect, enough to end it
//! with nothing left on its way.
//!
//! What a program has written and the network has not taken yet is the
//! kernel's, which goes on trying to deliver it for minutes after the program
//! is gone. An order in there would be placed once the network is back.
//! So ssh's connections are told, from here, to drop what is unsent when they
//! close; and ending ssh closes them.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::Path;

const PIDFD_SEND_SIGNAL: i64 = 424;
const PIDFD_OPEN: i64 = 434;
const PIDFD_GETFD: i64 = 438;
const SIGKILL: i32 = 9;
const SOL_SOCKET: i32 = 1;
const SO_LINGER: i32 = 13;
const SO_PROTOCOL: i32 = 38;
const TCP: i32 = 6;

unsafe extern "C" {
    fn syscall(number: i64, ...) -> i64;
    fn setsockopt(fd: i32, level: i32, name: i32, value: *const i32, length: u32) -> i32;
    fn getsockopt(fd: i32, level: i32, name: i32, value: *mut i32, length: *mut u32) -> i32;
}

/// The processes, by handles that never come to mean others.
pub(crate) struct Grip(Vec<OwnedFd>);

impl Grip {
    /// Take hold of `pid`, connected. An error when no connection of its
    /// could be told to drop what is unsent.
    pub fn of(pid: u32) -> Result<Grip, String> {
        let mut held = Vec::new();
        let mut told = 0;
        for pid in family(pid) {
            let Some(process) = descriptor(unsafe { syscall(PIDFD_OPEN, pid as i64, 0i64) }) else { continue };
            for entry in std::fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten() {
                let socket = std::fs::read_link(entry.path()).is_ok_and(|to| to.to_string_lossy().starts_with("socket:"));
                let Some(fd) = entry.file_name().to_str().and_then(|fd| fd.parse::<i64>().ok()).filter(|_| socket) else { continue };
                // A second handle on the same socket, let go of at once.
                let copy = descriptor(unsafe { syscall(PIDFD_GETFD, process.as_raw_fd() as i64, fd, 0i64) });
                told += usize::from(copy.is_some_and(|copy| drops_unsent(copy.as_raw_fd())));
            }
            held.push(process);
        }
        match told {
            0 => Err("its connection belongs to another program, such as an ssh to a jump host left open, so what is unsent when it is lost could not be dropped".into()),
            _ => Ok(Grip(held)),
        }
    }

    /// End them, and with them whatever they had not sent.
    pub fn end(&self) {
        for process in &self.0 {
            unsafe { syscall(PIDFD_SEND_SIGNAL, process.as_raw_fd() as i64, SIGKILL as i64, 0i64, 0i64) };
        }
    }
}

fn descriptor(fd: i64) -> Option<OwnedFd> {
    // SAFETY: just made by the kernel, and nobody else's.
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd as RawFd) })
}

/// `pid`, and every process under it: ssh connects through others when told
/// to, a jump host among them.
fn family(pid: u32) -> Vec<u32> {
    let mut all = vec![pid];
    let mut at = 0;
    while let Some(pid) = all.get(at).copied() {
        at += 1;
        let children = std::fs::read_to_string(Path::new("/proc").join(format!("{pid}/task/{pid}/children"))).unwrap_or_default();
        all.extend(children.split_whitespace().filter_map(|child| child.parse::<u32>().ok()));
    }
    all
}

/// Have the socket drop what is unsent when it closes, if it is a TCP one.
fn drops_unsent(socket: RawFd) -> bool {
    let (mut protocol, mut length) = (0i32, 4u32);
    let now = [1i32, 0];
    // SAFETY: the kernel reads and writes no more than the lengths given.
    unsafe {
        getsockopt(socket, SOL_SOCKET, SO_PROTOCOL, &mut protocol, &mut length) == 0
            && protocol == TCP
            && setsockopt(socket, SOL_SOCKET, SO_LINGER, now.as_ptr(), 8) == 0
    }
}
