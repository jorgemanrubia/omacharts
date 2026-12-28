//! Another computer, for tests: a real sshd to go through.

use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::{Ssh, Tunnel};

/// An sshd on this machine, run as whoever runs the test, with keys of its
/// own: another computer called `desk`.
pub struct Desk {
    pub dir: PathBuf,
    server: Child,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn run(program: &str, args: &[&str]) {
    assert!(Command::new(program).args(args).stdout(Stdio::null()).status().unwrap().success(), "{program}");
}

pub fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

impl Desk {
    /// `None` where there is no sshd to run.
    pub fn start(name: &str) -> Option<Desk> {
        let sshd = ["/usr/bin/sshd", "/usr/sbin/sshd"].into_iter().find(|path| Path::new(path).exists())?;
        std::env::var_os("XDG_RUNTIME_DIR")?;
        let dir = std::env::temp_dir().join(format!("tunnel-{}-{name}", std::process::id()));
        std::fs::create_dir_all(dir.join("shares")).unwrap();
        let at = |name: &str| dir.join(name).to_str().unwrap().to_string();
        for key in ["host", "mine", "strange"] {
            run("ssh-keygen", &["-q", "-t", "ed25519", "-N", "", "-f", &at(key)]);
        }
        std::fs::copy(at("mine.pub"), at("authorized")).unwrap();
        let port = free_port();
        std::fs::write(
            at("sshd"),
            format!(
                "Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nAuthorizedKeysFile {}\nStrictModes no\nUsePAM no\n\
                 PidFile none\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n\
                 SetEnv OMACHARTS_RITHMIC_SOCKET_DIR={}\n",
                at("host"),
                at("authorized"),
                at("shares"),
            ),
        )
        .unwrap();
        let known = std::fs::read_to_string(at("host.pub")).unwrap();
        std::fs::write(at("known"), format!("[127.0.0.1]:{port} {known}")).unwrap();
        let client = |key: &str, known: &str| {
            format!(
                "Host desk\n HostName 127.0.0.1\n Port {port}\n IdentityFile {}\n IdentitiesOnly yes\n IdentityAgent none\n\
                 \x20UserKnownHostsFile {}\n GlobalKnownHostsFile none\n LocalForward 127.0.0.1:{port} 127.0.0.1:1\n",
                at(key),
                at(known),
            )
        };
        std::fs::write(at("client"), client("mine", "known")).unwrap();
        std::fs::write(at("wrong-key"), client("strange", "known")).unwrap();
        std::fs::write(at("unknown"), client("mine", "nobody")).unwrap();
        let server = Command::new(sshd).args(["-D", "-e", "-f", &at("sshd")]).stderr(Stdio::null()).spawn().unwrap();
        let desk = Desk { dir, server };
        let deadline = Instant::now() + Duration::from_secs(5);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(Instant::now() < deadline, "sshd did not start");
            std::thread::sleep(Duration::from_millis(20));
        }
        Some(desk)
    }

    /// A tunnel to it, by one of `client`, `wrong-key` and `unknown`.
    pub fn tunnel(&self, config: &str) -> Tunnel {
        Tunnel::new("desk", Ssh { program: "ssh".into(), config: Some(self.dir.join(config)) })
    }
}

/// The one ssh `tunnel` runs, told `signal`.
fn signal(tunnel: &Tunnel, signal: &str) {
    let home = tunnel.shared("x").unwrap().parent().unwrap().to_path_buf();
    told(&home, signal);
}

fn running(home: &Path) -> String {
    let found = Command::new("pgrep").args(["-f", &format!("^ssh .*{}/", home.display())]).output().unwrap();
    String::from_utf8(found.stdout).unwrap().trim().to_string()
}

fn told(home: &Path, signal: &str) {
    let ssh = running(home);
    assert!(!ssh.is_empty() && !ssh.contains('\n'), "one ssh: {ssh:?}");
    run("kill", &[signal, &ssh]);
}

/// Cut `tunnel`'s connection.
pub fn cut(tunnel: &Tunnel) {
    signal(tunnel, "-KILL");
}

/// `tunnel`'s connection stalled: there, and nothing moves on it. Moving
/// again once dropped, unless it was ended meanwhile.
pub struct Held(PathBuf);

impl Held {
    pub fn hold(tunnel: &Tunnel) -> Held {
        let home = tunnel.shared("x").unwrap().parent().unwrap().to_path_buf();
        told(&home, "-STOP");
        Held(home)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if !running(&self.0).is_empty() {
            told(&self.0, "-CONT");
        }
    }
}
