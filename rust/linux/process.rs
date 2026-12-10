use super::{birth, stat};
use std::{
    fs, io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::Path,
    ptr,
};

pub struct Pinned {
    pid: u32,
    start: u64,
    fd: OwnedFd,
}

fn open(pid: u32) -> io::Result<OwnedFd> {
    let pid = i32::try_from(pid).map_err(io::Error::other)?;
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd as i32) })
}

fn signal(fd: &OwnedFd, code: i32) -> io::Result<()> {
    let status = unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            fd.as_raw_fd(),
            code,
            ptr::null::<libc::siginfo_t>(),
            0,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn exited(fd: &OwnedFd, timeout_ms: i32) -> io::Result<bool> {
    let mut entry = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let result = unsafe { libc::poll(&raw mut entry, 1, timeout_ms) };
    match result {
        0 => Ok(false),
        1 if entry.revents & (libc::POLLIN | libc::POLLHUP) != 0 => Ok(true),
        -1 => Err(io::Error::last_os_error()),
        _ => Err(io::Error::other("invalid Linux process handle")),
    }
}

pub fn ensure_cleanup_supported() -> io::Result<()> {
    let fd = open(std::process::id()).map_err(|error| {
        io::Error::other(format!("Linux cleanup requires accessible pidfds: {error}"))
    })?;
    signal(&fd, 0)
}

impl Pinned {
    pub fn new(pid: u32, expected: Option<u64>) -> io::Result<Self> {
        let start = expected.ok_or_else(|| io::Error::other("missing process identity"))?;
        let fd = open(pid)?;
        let handle = Self { pid, start, fd };
        handle.check()?;
        signal(&handle.fd, 0)?;
        Ok(handle)
    }

    pub fn check(&self) -> io::Result<()> {
        if exited(&self.fd, 0)? || birth(self.pid)? != self.start {
            return Err(io::Error::other("process identity changed or exited"));
        }
        verify_account(self.pid)
    }

    pub fn stop(&self) -> io::Result<()> {
        self.check()?;
        signal(&self.fd, libc::SIGKILL)?;
        if !exited(&self.fd, 3000)? {
            return Err(io::Error::other("termination could not be confirmed"));
        }
        Ok(())
    }
}

fn unprivileged_account(status: &str, uid: u32) -> bool {
    let uids = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .unwrap_or("")
        .split_ascii_whitespace()
        .map(|value| value.parse::<u32>().ok());
    uids.eq([Some(uid); 4])
        && ["CapEff:", "CapPrm:"].iter().all(|prefix| {
            status
                .lines()
                .find_map(|line| line.strip_prefix(prefix))
                .and_then(|value| u64::from_str_radix(value.trim(), 16).ok())
                == Some(0)
        })
}

fn managed_service(cgroup: &str, uid: u32) -> bool {
    let user_manager = format!("user@{uid}.service");
    cgroup
        .split(['/', '\n'])
        .any(|item| item == "system.slice" || (item.ends_with(".service") && item != user_manager))
}

pub fn verify_account(pid: u32) -> io::Result<()> {
    let caller = std::process::id();
    let uid = unsafe { libc::getuid() };
    let target = stat(pid)?;
    if uid == 0
        || uid != unsafe { libc::geteuid() }
        || target.session == 0
        || target.session != stat(caller)?.session
        || target.parent <= 1
    {
        return Err(io::Error::other(
            "another account or Linux session, or a system process",
        ));
    }
    let prefix = format!("/proc/{pid}");
    let status = fs::read_to_string(format!("{prefix}/status"))?;
    if !unprivileged_account(&status, uid) {
        return Err(io::Error::other("another account or privileged process"));
    }
    for namespace in ["pid", "user", "net", "mnt"] {
        if fs::read_link(format!("{prefix}/ns/{namespace}"))?
            != fs::read_link(format!("/proc/self/ns/{namespace}"))?
        {
            return Err(io::Error::other("another Linux namespace"));
        }
    }
    let cgroup = fs::read_to_string(format!("{prefix}/cgroup"))?;
    if managed_service(&cgroup, uid) {
        return Err(io::Error::other("managed Linux service"));
    }
    Ok(())
}

pub fn protected_image(exe: &Path, stem: &str) -> bool {
    matches!(
        stem,
        "bash"
            | "dash"
            | "sh"
            | "zsh"
            | "fish"
            | "nu"
            | "pwsh"
            | "tmux"
            | "screen"
            | "ssh"
            | "sshd"
            | "ssh-agent"
            | "systemd"
            | "tailscaled"
            | "code"
            | "cursor"
            | "firefox"
            | "chrome"
            | "chromium"
            | "brave"
            | "gnome-shell"
            | "kwin_wayland"
    ) || [
        "/usr/sbin",
        "/usr/libexec",
        "/usr/lib/systemd",
        "/usr/lib/openssh",
    ]
    .iter()
    .any(|root| exe.starts_with(root))
        || exe
            .components()
            .any(|p| matches!(p.as_os_str().to_str(), Some(".vscode" | ".cursor")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_status_requires_all_four_uids_and_both_capability_masks() {
        let valid = "Name:\tpython\nUid:\t1000\t1000\t1000\t1000\nCapPrm:\t0000000000000000\nCapEff:\t0000000000000000\n";
        assert!(unprivileged_account(valid, 1000));
        for (field, changed) in [
            ("Uid:\t1000\t1000\t1000\t1000", "Uid:\t1000\t0\t1000\t1000"),
            ("Uid:\t1000\t1000\t1000\t1000", "Uid:\t1000\t1000\t1000"),
            (
                "Uid:\t1000\t1000\t1000\t1000",
                "Uid:\t1000\t1000\tbad\t1000\t1000",
            ),
            ("CapPrm:\t0000000000000000", "CapPrm:\t0000000000000001"),
            ("CapEff:\t0000000000000000", "CapEff:\tnot-a-mask"),
            ("CapEff:\t0000000000000000", ""),
        ] {
            assert!(
                !unprivileged_account(&valid.replace(field, changed), 1000),
                "{changed:?}"
            );
        }
    }

    #[test]
    fn user_scopes_are_allowed_but_managed_services_are_protected() {
        let session = "0::/user.slice/user-1000.slice/";
        assert!(!managed_service(
            &format!("{session}session-2.scope\n"),
            1000
        ));
        assert!(!managed_service(
            &format!("{session}user@1000.service/app.slice/run-dev.scope\n"),
            1000
        ));
        for cgroup in [
            format!("{session}user@1000.service/app.slice/dev.service\n"),
            format!("{session}user@1001.service/app.slice/run-dev.scope\n"),
            "0::/system.slice/run-dev.scope\n".into(),
        ] {
            assert!(managed_service(&cgroup, 1000), "{cgroup:?}");
        }
    }
}
