//! What is written as the network goes, on a network of the test's own, so
//! that it can be taken away and given back: the kernel holds on to it, and
//! would deliver it whenever the network returned.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tunnel::Standing;
use tunnel::desk::Desk;

const INSIDE: &str = "TUNNEL_TEST_INSIDE";

fn network(up: bool) {
    let to = if up { "up" } else { "down" };
    assert!(Command::new("ip").args(["link", "set", "lo", to]).status().unwrap().success());
}

/// Writes down what it is sent.
fn listening() -> (u16, Arc<Mutex<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (port, heard) = (listener.local_addr().unwrap().port(), Arc::<Mutex<String>>::default());
    let hearing = heard.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let hearing = hearing.clone();
            std::thread::spawn(move || {
                let mut buffer = [0; 64];
                while let Ok(count @ 1..) = stream.read(&mut buffer) {
                    hearing.lock().unwrap().push_str(&String::from_utf8_lossy(&buffer[..count]));
                }
            });
        }
    });
    (port, heard)
}

fn soon(limit: u64, done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(limit);
    while !done() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    done()
}

#[test]
fn an_order_written_as_the_network_goes_never_arrives_late() {
    if std::env::var_os(INSIDE).is_none() {
        let apart = ["--user", "--net", "--map-current-user", "--keep-caps"];
        let can = Command::new("unshare").args(apart).args(["ip", "link", "set", "lo", "up"]).output();
        if !can.is_ok_and(|ran| ran.status.success()) {
            assert!(std::env::var_os("TUNNEL_TESTS_MUST_RUN").is_none(), "no network of its own to be had here");
            eprintln!("skipped: no network of its own to be had here");
            return;
        }
        let ran = Command::new("unshare").args(apart).arg(std::env::current_exe().unwrap()).arg("--nocapture").env(INSIDE, "1").output().unwrap();
        assert!(ran.status.success(), "{}{}", String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
        return;
    }
    network(true);
    let Some(desk) = Desk::start("late") else { return };
    let tunnel = desk.tunnel("client");
    let (port, heard) = listening();
    let mut stream = tunnel.dial(port).unwrap();
    stream.write_all(b"first ").unwrap();
    assert!(soon(5, || *heard.lock().unwrap() == "first "));

    // Held up for a moment, it arrives: this is how it could arrive late.
    network(false);
    stream.write_all(b"held ").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    network(true);
    assert!(soon(5, || heard.lock().unwrap().ends_with("held ")), "nothing was held");

    network(false);
    stream.write_all(b"ORDER ").unwrap();
    tunnel.watch();
    assert!(soon(4, || matches!(tunnel.standing(), Standing::Down(_))), "still waiting to send it");
    network(true);
    // The kernel tries again within a couple of seconds, when it has it.
    std::thread::sleep(Duration::from_secs(8));
    assert_eq!(*heard.lock().unwrap(), "first held ");

    let mut again = tunnel.dial(port).unwrap();
    again.write_all(b"next ").unwrap();
    tunnel.watch();
    assert!(soon(5, || heard.lock().unwrap().ends_with("next ")));
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(tunnel.standing(), Standing::Up, "one that arrived ends nothing");
}
