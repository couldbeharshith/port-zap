use super::{bsd_info, start_time};
use libc::{c_int, mach_port_t};
use std::{
    collections::BTreeSet,
    io::{self, IsTerminal},
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

const TASK_AUDIT_TOKEN: u32 = 15;
const PROC_FLAG_SYSTEM: u32 = 1;
const PROC_FLAG_INEXIT: u32 = 4;
const PROC_FLAG_PSUGID: u32 = 0x2000;

#[repr(C)]
#[derive(Clone, Copy, Eq, PartialEq)]
struct AuditToken {
    words: [u32; 8],
}

unsafe extern "C" {
    static mach_task_self_: mach_port_t;
    fn task_name_for_pid(task: mach_port_t, pid: c_int, name: *mut mach_port_t) -> c_int;
    fn task_info(task: mach_port_t, flavor: u32, info: *mut u32, count: *mut u32) -> c_int;
    fn mach_port_deallocate(task: mach_port_t, name: mach_port_t) -> c_int;
}

fn audit_token(pid: u32) -> io::Result<AuditToken> {
    let own = unsafe { mach_task_self_ };
    let mut task = 0;
    let status = unsafe { task_name_for_pid(own, pid as c_int, &mut task) };
    if status != libc::KERN_SUCCESS || task == 0 {
        return Err(io::Error::other(format!(
            "cannot verify PID {pid} (Mach status {status})"
        )));
    }
    let mut token = AuditToken { words: [0; 8] };
    let mut count = token.words.len() as u32;
    let status = unsafe { task_info(task, TASK_AUDIT_TOKEN, token.words.as_mut_ptr(), &mut count) };
    unsafe { mach_port_deallocate(own, task) };
    if status != libc::KERN_SUCCESS || count != token.words.len() as u32 || token.words[5] != pid {
        return Err(io::Error::other(format!(
            "cannot verify audit identity for PID {pid}"
        )));
    }
    Ok(token)
}

type Signal = unsafe extern "C" fn(*mut AuditToken, c_int) -> c_int;

fn signal_api() -> io::Result<Signal> {
    // Resolve at runtime so inspection also works on Darwin versions without
    // this API. Darwin validates the process generation in the audit token.
    let symbol =
        unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"proc_signal_with_audittoken".as_ptr()) };
    if symbol.is_null() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "macOS cleanup requires Darwin audit-token signaling (proc_signal_with_audittoken)",
        ));
    }
    Ok(unsafe { std::mem::transmute::<*mut libc::c_void, Signal>(symbol) })
}

pub fn ensure_cleanup_supported() -> io::Result<()> {
    signal_api().map(|_| ())
}

fn same_login(target: AuditToken, caller: AuditToken) -> bool {
    let effective_uid = caller.words[1];
    let session = caller.words[6];
    effective_uid != 0
        && caller.words[3] == effective_uid
        && target.words[1] == effective_uid
        && target.words[3] == effective_uid
        && !matches!(session, 0 | u32::MAX)
        && target.words[6] == session
}

pub fn verify_account(pid: u32) -> io::Result<()> {
    if !same_login(audit_token(pid)?, audit_token(std::process::id())?) {
        return Err(io::Error::other("another account or macOS audit session"));
    }
    Ok(())
}

pub fn protected_image(exe: &Path, stem: &str) -> bool {
    let python_framework = port_zap::recognition::python(stem)
        && exe
            .components()
            .any(|part| part.as_os_str() == "Python.framework");
    matches!(
        stem,
        "bash"
            | "fish"
            | "sh"
            | "zsh"
            | "ksh"
            | "dash"
            | "tcsh"
            | "nu"
            | "pwsh"
            | "ssh"
            | "sshd"
            | "ssh-agent"
            | "launchd"
            | "login"
            | "tmux"
            | "screen"
            | "tailscaled"
    ) || [
        "/System",
        "/Library/Apple",
        "/Applications",
        "/bin",
        "/sbin",
        "/usr/bin",
        "/usr/libexec",
        "/usr/sbin",
    ]
    .iter()
    .any(|dir| exe.starts_with(dir))
        || exe.components().any(|part| {
            let name = part.as_os_str().to_string_lossy().to_ascii_lowercase();
            (name.ends_with(".app") && !(python_framework && name == "python.app"))
                || matches!(name.as_str(), ".vscode" | ".cursor" | "docker")
        })
}

pub struct Pinned {
    pid: u32,
    birth: u64,
    token: AuditToken,
    signal: Signal,
}

impl Pinned {
    pub fn new(pid: u32, expected: Option<u64>) -> io::Result<Self> {
        let identity = Self {
            pid,
            birth: expected.ok_or_else(|| io::Error::other("missing process identity"))?,
            token: audit_token(pid)?,
            signal: signal_api()?,
        };
        identity.check()?;
        // Signal zero checks POSIX permissions without delivering a signal.
        if unsafe { libc::kill(pid as c_int, 0) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(identity)
    }

    pub fn check(&self) -> io::Result<()> {
        let info = bsd_info(self.pid as c_int)?;
        if start_time(&info) != self.birth || audit_token(self.pid)? != self.token {
            return Err(io::Error::other("process identity changed"));
        }
        if info.pbi_status == libc::SZOMB
            || info.pbi_flags & (PROC_FLAG_SYSTEM | PROC_FLAG_INEXIT | PROC_FLAG_PSUGID) != 0
            || info.pbi_ppid <= 1
        {
            return Err(io::Error::other(
                "system, managed, privileged, or exiting process",
            ));
        }
        Ok(())
    }

    pub fn stop(&self) -> io::Result<()> {
        self.check()?;
        let mut token = self.token;
        let status = unsafe { (self.signal)(&mut token, libc::SIGKILL) };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status));
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match bsd_info(self.pid as c_int) {
                Ok(info) if start_time(&info) != self.birth || info.pbi_status == libc::SZOMB => {
                    return Ok(());
                }
                Ok(_) => {}
                Err(err) if err.raw_os_error() == Some(libc::ESRCH) => return Ok(()),
                Err(err) => return Err(err),
            }
            if Instant::now() >= deadline {
                return Err(io::Error::other("termination could not be confirmed"));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

pub fn services() -> io::Result<BTreeSet<u32>> {
    let output = Command::new("/bin/launchctl").arg("list").output()?;
    if !output.status.success() {
        return Err(io::Error::other("cannot verify launchd services"));
    }
    let listing = std::str::from_utf8(&output.stdout).map_err(io::Error::other)?;
    let mut lines = listing.lines();
    if lines.next() != Some("PID\tStatus\tLabel") {
        return Err(io::Error::other("invalid launchd service listing"));
    }
    lines
        .map(|line| {
            let (pid, _) = line
                .split_once('\t')
                .ok_or_else(|| io::Error::other("invalid launchd service entry"))?;
            if pid == "-" {
                return Ok(None);
            }
            pid.parse().map(Some).map_err(io::Error::other)
        })
        .filter_map(Result::transpose)
        .collect()
}

pub fn interactive_input() -> bool {
    io::stdin().is_terminal()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_login_requires_nonroot_real_and_effective_uids_and_audit_session() {
        let caller = AuditToken {
            words: [501, 501, 20, 501, 20, 20, 100_000, 1],
        };
        assert!(same_login(caller, caller));
        for (field, value) in [(1, 0), (1, 502), (3, 502), (6, 100_001)] {
            let mut target = caller;
            target.words[field] = value;
            assert!(!same_login(target, caller));
        }
        let mut unknown = caller;
        unknown.words[6] = 0;
        assert!(!same_login(unknown, unknown));
    }
}
