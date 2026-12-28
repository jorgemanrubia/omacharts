//! Through a real sshd, run for the test as whoever runs it, with keys of
//! its own. Skipped where there is none.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::time::{Duration, Instant};

use tunnel::desk::{Desk, Held, free_port};
use tunnel::{Standing, Tunnel};

/// Says back what it hears.
fn echoing() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut buffer = [0; 64];
                while let Ok(count @ 1..) = stream.read(&mut buffer) {
                    let _ = stream.write_all(&buffer[..count]);
                }
            });
        }
    });
    port
}

fn says_back(stream: &mut (impl Read + Write)) {
    stream.write_all(b"hello").unwrap();
    let mut heard = [0; 5];
    stream.read_exact(&mut heard).unwrap();
    assert_eq!(&heard, b"hello");
}

fn soon(done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    done()
}

#[test]
fn a_port_and_a_shared_socket_are_reached_and_nobody_else_can() {
    let Some(desk) = Desk::start("reach") else { return };
    let tunnel = desk.tunnel("client");
    assert_eq!(tunnel.standing(), Standing::Idle);
    assert!(!tunnel.alive(), "nothing is connected yet");

    let mut stream = tunnel.dial(echoing()).expect("a way through");
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    says_back(&mut stream);
    assert!(stream.is_through());
    assert_eq!(tunnel.standing(), Standing::Up);
    assert!(tunnel.alive());

    let listener = UnixListener::bind(desk.dir.join("shares/login.sock")).unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut heard = [0; 5];
        stream.read_exact(&mut heard).unwrap();
        stream.write_all(&heard).unwrap();
    });
    let path = tunnel.shared("login.sock").expect("a socket");
    says_back(&mut std::os::unix::net::UnixStream::connect(&path).unwrap());
    assert_eq!(tunnel.shared("login.sock").as_ref(), Ok(&path), "the same way again");

    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&path), mode(path.parent().unwrap())), (0o600, 0o700));

    // Nothing listening there is an end, not a wait.
    let mut nothing = tunnel.dial(free_port()).expect("ssh takes it");
    nothing.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    assert!(matches!(nothing.read(&mut [0; 8]), Ok(0) | Err(_)));
    says_back(&mut stream);

    let home = path.parent().unwrap().to_path_buf();
    tunnel.close();
    assert!(!home.exists(), "nothing left behind");
    assert!(matches!(stream.read(&mut [0; 8]), Ok(0) | Err(_)));
}

#[test]
fn a_computer_nobody_knows_or_that_refuses_the_key_is_not_connected_to() {
    let Some(desk) = Desk::start("refuse") else { return };
    let unknown = desk.tunnel("unknown");
    let why = unknown.dial(1).unwrap_err();
    assert!(why.contains("not a computer ssh knows"), "{why}");
    assert_eq!(unknown.standing(), Standing::Down(why.clone()));
    // Asked again at once, it says so without trying: ssh servers shut out
    // whoever keeps failing.
    let asked = Instant::now();
    assert_eq!(unknown.dial(1).unwrap_err(), why);
    assert!(asked.elapsed() < Duration::from_millis(20));

    let refused = desk.tunnel("wrong-key").dial(1).unwrap_err();
    assert!(refused.contains("refused your ssh key"), "{refused}");
}

/// A link that stalls is not alive, so nothing is written to it to arrive
/// later; and once it ends it is made again.
#[test]
fn a_stalled_link_is_not_alive_and_a_lost_one_is_made_again() {
    let Some(desk) = Desk::start("stall") else { return };
    let tunnel = desk.tunnel("client");
    let port = echoing();
    let mut stream = tunnel.dial(port).expect("a way through");
    says_back(&mut stream);
    std::thread::sleep(Duration::from_millis(600));
    let held = Held::hold(&tunnel);
    let asked = Instant::now();
    assert!(!tunnel.alive());
    assert!(asked.elapsed() < Duration::from_secs(3));
    drop(held);
    assert!(tunnel.alive(), "moving again");

    tunnel::desk::cut(&tunnel);
    assert!(soon(|| matches!(tunnel.standing(), Standing::Down(_))), "nobody noticed");
    assert!(!tunnel.alive());
    let mut again = tunnel.dial(port).expect("made again");
    says_back(&mut again);
    assert_eq!(tunnel.standing(), Standing::Up);
}

/// Kept, it comes back with nobody asking, until it is closed.
#[test]
fn a_kept_link_comes_back_by_itself_until_it_is_closed() {
    let Some(desk) = Desk::start("keep") else { return };
    let tunnel: &'static Tunnel = Box::leak(Box::new(desk.tunnel("client")));
    tunnel.keep();
    assert!(soon(|| tunnel.standing() == Standing::Up));
    tunnel::desk::cut(tunnel);
    assert!(soon(|| tunnel.standing() != Standing::Up), "nobody noticed");
    assert!(soon(|| tunnel.standing() == Standing::Up), "not made again");
    assert!(tunnel.alive());
    tunnel.close();
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(tunnel.standing(), Standing::Idle);
    assert!(tunnel.reach().is_err() && !tunnel.alive());
}
