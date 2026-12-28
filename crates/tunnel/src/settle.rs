//! Whether it is known yet where trading goes. Until it is, nothing may
//! connect: a login that signed in from here first would put out the program
//! signed in to it on the other computer.

use std::sync::{Condvar, Mutex, MutexGuard};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Where {
    Known,
    Asking,
    /// This process connects to nothing more: it is on its way out.
    Never,
}

static WHERE: Mutex<Where> = Mutex::new(Where::Known);
static TOLD: Condvar = Condvar::new();

fn now() -> MutexGuard<'static, Where> {
    WHERE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn tell(known: Where) {
    let mut now = now();
    if *now != Where::Never {
        *now = known;
    }
    TOLD.notify_all();
}

/// The thread that asks, which cannot wait for its own answer.
static ASKING: Mutex<Option<std::thread::ThreadId>> = Mutex::new(None);

/// Hold every connection back until [`settle`] or [`never`]. Called on the
/// thread that will say which.
pub fn hold() {
    *ASKING.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(std::thread::current().id());
    tell(Where::Asking);
}

/// It is known: let everything connect.
pub fn settle() {
    tell(Where::Known);
}

/// Let nothing connect from this process again.
pub fn never() {
    tell(Where::Never);
}

/// Can a connection be made without waiting?
pub fn is_settled() -> bool {
    *now() == Where::Known
}

/// Wait until it is known. On the thread that is asking, an error instead.
pub fn settled() -> Result<(), String> {
    let asking = *ASKING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut now = now();
    while *now == Where::Asking {
        if asking == Some(std::thread::current().id()) {
            return Err("Omacharts is still starting".into());
        }
        now = TOLD.wait(now).unwrap_or_else(|poisoned| poisoned.into_inner());
    }
    match *now {
        Where::Never => Err("Omacharts is closing".into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn nothing_connects_until_it_is_known_where() {
        let ask = || {
            let (tell, told) = mpsc::channel();
            std::thread::spawn(move || tell.send(settled()));
            told
        };
        assert_eq!(settled(), Ok(()), "known unless somebody holds it");
        hold();
        let waiting = ask();
        assert!(waiting.recv_timeout(Duration::from_millis(50)).is_err());
        assert!(settled().is_err(), "the thread that asks never waits for itself");
        settle();
        assert_eq!(waiting.recv_timeout(Duration::from_secs(2)), Ok(Ok(())));

        hold();
        let waiting = ask();
        never();
        assert!(waiting.recv_timeout(Duration::from_secs(2)).unwrap().is_err());
        settle();
        assert!(!is_settled(), "never is never");
    }
}
