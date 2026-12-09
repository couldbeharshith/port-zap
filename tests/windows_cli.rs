#![cfg(windows)]

use netstat2::{AddressFamilyFlags, ProtocolFlags, ProtocolSocketInfo, TcpState, get_sockets_info};
use std::{
    fs, io,
    net::{TcpListener, TcpStream},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject,
};

fn python() -> &'static Path {
    static PYTHON: OnceLock<PathBuf> = OnceLock::new();
    PYTHON.get_or_init(|| {
        if let Some(executable) = std::env::var_os("PZ_TEST_PYTHON") {
            return PathBuf::from(executable);
        }
        let result = Command::new("py")
            .args(["-3", "-c", "import sys; print(sys._base_executable)"])
            .output()
            .expect("install Python 3 for the server fixtures");
        assert!(result.status.success());
        PathBuf::from(String::from_utf8(result.stdout).unwrap().trim())
    })
}
struct Server {
    process: Child,
    job: OwnedHandle,
    dir: PathBuf,
    port: u16,
}
impl Drop for Server {
    fn drop(&mut self) {
        unsafe {
            TerminateJobObject(self.job.as_raw_handle(), 1);
        }
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
impl Server {
    fn launch(base: &Path, project: &str, entry: &str, reload: bool) -> Self {
        let dir = base.join(project);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("pyproject.toml"), "").unwrap();
        let mut cmd = Command::new(python());
        if reload {
            fs::write(
                dir.join("fixture.py"),
                "async def api(scope, receive, send): pass\n",
            )
            .unwrap();
            cmd.args([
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
            ]);
        } else {
            let server = r#"import socket, time
with socket.socket() as listener:
    listener.bind(("127.0.0.1", 0))
    listener.listen()
    time.sleep(90)
"#;
            fs::write(dir.join(entry), server).unwrap();
            cmd.arg(entry);
        }
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        assert!(!job.is_null(), "{}", io::Error::last_os_error());
        let job = unsafe { OwnedHandle::from_raw_handle(job) };
        let process = cmd
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut server = Self {
            process,
            job,
            dir,
            port: 0,
        };
        assert_ne!(
            unsafe {
                AssignProcessToJobObject(server.job.as_raw_handle(), server.process.as_raw_handle())
            },
            0,
            "{}",
            io::Error::last_os_error()
        );
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            assert!(
                server.process.try_wait().unwrap().is_none(),
                "fixture exited during startup"
            );
            let sockets = get_sockets_info(AddressFamilyFlags::IPV4, ProtocolFlags::TCP).unwrap();
            if let Some(port) = sockets.iter().find_map(|s| match &s.protocol_socket_info {
                ProtocolSocketInfo::Tcp(t)
                    if t.state == TcpState::Listen
                        && s.associated_pids.contains(&server.process.id()) =>
                {
                    Some(t.local_port)
                }
                _ => None,
            }) && TcpStream::connect(("127.0.0.1", port)).is_ok()
            {
                server.port = port;
                return server;
            }
            assert!(Instant::now() < deadline, "server startup timed out");
            thread::sleep(Duration::from_millis(50));
        }
    }
    fn running(&mut self) -> bool {
        self.process.try_wait().unwrap().is_none()
    }
    fn cli(&self, args: &[&str], code: i32) -> String {
        let result = Command::new(env!("CARGO_BIN_EXE_pz"))
            .current_dir(&self.dir)
            .arg(self.port.to_string())
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let out = String::from_utf8(result.stdout).unwrap();
        assert_eq!(
            result.status.code(),
            Some(code),
            "{out}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
        out
    }
}

#[test]
fn project_cleanup_releases_only_its_listener() {
    let temp = tempfile::tempdir_in(".").unwrap();
    let mut app = Server::launch(temp.path(), "project", "app.py", false);
    let mut sibling = Server::launch(temp.path(), "project-old", "app.py", false);
    let rows: serde_json::Value = serde_json::from_str(&app.cli(&["-l", "-json"], 0)).unwrap();
    assert_eq!(rows[0]["PID"], app.process.id());
    let preview = app.cli(&[&sibling.port.to_string(), "-dev", "-a", "--dry-run"], 0);
    for s in [&mut app, &mut sibling] {
        assert!(preview.contains(&format!("({})", s.process.id())));
        assert!(s.running());
    }
    let refusal = Command::new(env!("CARGO_BIN_EXE_pz"))
        .current_dir(&app.dir)
        .args([&sibling.port.to_string(), "-dev", "-k", "-f"])
        .output()
        .unwrap();
    assert_eq!(refusal.status.code(), Some(1));
    assert!(sibling.running());
    assert!(
        app.cli(&["-dev", "-k", "-f"], 0)
            .contains(&format!("{}/TCP: available", app.port))
    );
    assert_eq!(app.process.wait().unwrap().code(), Some(1));
    assert!(sibling.running());
    TcpListener::bind(("127.0.0.1", app.port)).unwrap();
}

#[test]
fn unknown_python_listener_survives_forced_dev_cleanup() {
    let temp = tempfile::tempdir_in(".").unwrap();
    let mut server = Server::launch(temp.path(), "project", "worker.py", false);
    server.cli(&["-dev", "-k", "-f"], 1);
    assert!(server.running());
}
#[test]
fn redirected_confirmation_requires_force() {
    let temp = tempfile::tempdir_in(".").unwrap();
    let mut server = Server::launch(temp.path(), "project", "app.py", false);
    server.cli(&["-dev", "-k"], 1);
    assert!(server.running());
}
#[test]
fn uvicorn_reload_releases_its_shared_socket() {
    let temp = tempfile::tempdir_in(".").unwrap();
    let mut server = Server::launch(temp.path(), "project", "fixture.py", true);
    let preview = server.cli(&["-dev", "--dry-run"], 0);
    let worker: u32 = preview
        .split_once("reload worker (")
        .unwrap()
        .1
        .split_once(')')
        .unwrap()
        .0
        .parse()
        .unwrap();
    use windows_sys::Win32::{
        Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, worker) };
    assert!(!handle.is_null());
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    assert_eq!(
        unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) },
        WAIT_TIMEOUT
    );
    assert!(
        server
            .cli(&["-dev", "-k", "-f"], 0)
            .contains(&format!("{}/TCP: available", server.port))
    );
    assert_eq!(
        unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) },
        WAIT_OBJECT_0
    );
    assert!(!server.running());
}
