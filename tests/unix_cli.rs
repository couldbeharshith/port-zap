#![cfg(unix)]

use serde_json::Value;
use std::{
    fs::{self, File},
    net::{TcpListener, UdpSocket},
    os::unix::process::{CommandExt, ExitStatusExt},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

fn pz(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pz"))
        .current_dir(cwd)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn expect(output: Output, code: i32) -> String {
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
}

#[cfg(target_os = "macos")]
fn cleanup_available() -> bool {
    let available = unsafe {
        !libc::dlsym(libc::RTLD_DEFAULT, c"proc_signal_with_audittoken".as_ptr()).is_null()
    };
    assert!(
        available || std::env::var_os("PZ_TEST_REQUIRE_MACOS_CLEANUP").is_none(),
        "this runner must expose Darwin audit-token signaling"
    );
    available
}

#[cfg(target_os = "linux")]
fn cleanup_available() -> bool {
    let unprivileged = unsafe { libc::geteuid() } != 0;
    assert!(
        unprivileged || std::env::var_os("PZ_TEST_REQUIRE_LINUX_CLEANUP").is_none(),
        "run Linux cleanup tests as a regular user"
    );
    unprivileged
}

struct Server {
    child: Child,
    cwd: PathBuf,
    port: u16,
}

impl Server {
    fn launch(base: &Path, name: &str, entry: &str, reload: bool) -> Self {
        let cwd = base.join(name);
        fs::create_dir(&cwd).unwrap();
        fs::write(cwd.join("pyproject.toml"), "").unwrap();
        let mut command =
            Command::new(std::env::var_os("PZ_TEST_PYTHON").unwrap_or_else(|| "python3".into()));
        if reload {
            fs::write(
                cwd.join("fixture.py"),
                "async def api(scope, receive, send): pass\n",
            )
            .unwrap();
            command.args([
                "-m",
                "uvicorn",
                "fixture:api",
                "--host",
                "127.0.0.1",
                "--port",
                "0",
                "--lifespan",
                "off",
                "--reload",
                "--no-use-colors",
            ]);
        } else {
            fs::write(
                cwd.join(entry),
                r#"import socket, time
with socket.socket() as listener:
    listener.bind(("127.0.0.1", 0))
    listener.listen()
    print(listener.getsockname()[1], flush=True)
    time.sleep(90)
"#,
            )
            .unwrap();
            command.arg(entry);
        }
        let log = cwd.join("fixture.log");
        let file = File::create(&log).unwrap();
        let child = command
            .current_dir(&cwd)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(file.try_clone().unwrap())
            .stderr(file)
            .spawn()
            .unwrap();
        let mut server = Self {
            child,
            cwd,
            port: 0,
        };
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let log = fs::read_to_string(&log).unwrap();
            assert!(server.running(), "fixture exited during startup\n{log}");
            let port = if reload {
                log.contains("Started server process")
                    .then(|| {
                        log.split_once("http://127.0.0.1:")?
                            .1
                            .split_whitespace()
                            .next()?
                            .parse()
                            .ok()
                    })
                    .flatten()
            } else {
                log.trim().parse().ok()
            };
            if let Some(port) = port {
                server.port = port;
                return server;
            }
            assert!(
                Instant::now() < deadline,
                "fixture startup timed out\n{log}"
            );
            thread::sleep(Duration::from_millis(25));
        }
    }

    fn running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    fn run(&self, args: &[&str], code: i32) -> String {
        let port = self.port.to_string();
        let args: Vec<_> = std::iter::once(port.as_str())
            .chain(args.iter().copied())
            .collect();
        expect(pz(&self.cwd, &args), code)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.child.try_wait().is_ok_and(|status| status.is_none()) {
            // The fixture is a group leader, so teardown also covers its reload children.
            unsafe { libc::killpg(self.child.id() as i32, libc::SIGKILL) };
            let _ = self.child.wait();
        }
    }
}

#[test]
fn lists_tcp_and_udp_and_checks_exclusive_binds() {
    let tcp = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let udp = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let tcp_port = tcp.local_addr().unwrap().port();
    let udp_port = udp.local_addr().unwrap().port();
    let dir = tempfile::tempdir().unwrap();
    let out = expect(
        pz(
            dir.path(),
            &[&format!("{tcp_port},{udp_port}"), "-d", "-tree", "-json"],
        ),
        0,
    );
    let frame: Value = serde_json::from_str(&out).unwrap();
    let ports = frame["Ports"].as_array().unwrap();
    for (port, proto, state) in [(tcp_port, "TCP", "Listen"), (udp_port, "UDP", "Bound")] {
        assert!(
            ports.iter().any(|row| row["Port"] == port
                && row["Protocol"] == proto
                && row["PID"] == std::process::id()
                && row["State"] == state
                && row["LocalAddress"] == "127.0.0.1"),
            "{out}"
        );
    }
    assert!(frame["Trees"].is_array());
    if udp_port != u16::MAX {
        let out = expect(
            pz(
                dir.path(),
                &[&udp_port.to_string(), "-free", "-udp", "-json"],
            ),
            0,
        );
        let free: Value = serde_json::from_str(&out).unwrap();
        assert!(free["Port"].as_u64().unwrap() > u64::from(udp_port));
    }
}

#[test]
fn project_cleanup_previews_then_releases_only_its_listener() {
    let base = tempfile::tempdir().unwrap();
    let mut app = Server::launch(base.path(), "app", "app.py", false);
    if !cleanup_available() {
        #[cfg(target_os = "macos")]
        {
            let output = pz(&app.cwd, &[&app.port.to_string(), "-dev", "--dry-run"]);
            assert!(String::from_utf8_lossy(&output.stderr).contains("audit-token signaling"));
            expect(output, 1);
        }
        assert!(app.running());
        return;
    }
    let mut sibling = Server::launch(base.path(), "neighbor", "app.py", false);
    let sibling_port = sibling.port.to_string();
    let preview = app.run(&[&sibling_port, "-dev", "--dry-run"], 1);
    assert!(preview.contains(&format!("({})", app.child.id())));
    assert!(preview.contains("another project"));
    assert!(app.running() && sibling.running());
    let redirected = pz(&app.cwd, &[&app.port.to_string(), "-dev", "-k"]);
    assert!(
        String::from_utf8_lossy(&redirected.stderr).contains("confirmation requires a terminal")
    );
    expect(redirected, 1);
    assert!(app.running());
    let out = app.run(&["-dev", "-k", "-f"], 0);
    assert!(
        out.contains(&format!("{}/TCP: available", app.port)),
        "{out}"
    );
    assert_eq!(app.child.wait().unwrap().signal(), Some(libc::SIGKILL));
    assert!(sibling.running());
}

#[test]
fn unrecognized_python_listener_survives_forced_dev_cleanup() {
    if !cleanup_available() {
        return;
    }
    let base = tempfile::tempdir().unwrap();
    let mut server = Server::launch(base.path(), "app", "worker.py", false);
    assert!(
        server
            .run(&["-dev", "-k", "-f"], 1)
            .contains("no verified app-server command")
    );
    assert!(server.running());
}

#[test]
fn uvicorn_reload_previews_one_worker_and_releases_the_shared_socket() {
    if !cleanup_available() {
        return;
    }
    let base = tempfile::tempdir().unwrap();
    let mut server = Server::launch(base.path(), "reload", "fixture.py", true);
    let preview = server.run(&["-dev", "--dry-run"], 0);
    assert_eq!(
        preview.matches("Uvicorn reload worker (").count(),
        1,
        "{preview}"
    );
    assert!(server.running());
    let out = server.run(&["-dev", "-k", "-f"], 0);
    assert!(
        out.contains(&format!("{}/TCP: available", server.port)),
        "{out}"
    );
    assert_eq!(server.child.wait().unwrap().signal(), Some(libc::SIGKILL));
}
