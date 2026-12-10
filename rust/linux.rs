use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    io::IsTerminal,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::Path,
};

#[path = "linux/process.rs"]
mod process;
pub use process::{Pinned, ensure_cleanup_supported, protected_image, verify_account};

pub const SESSION_LABEL: &str = "Linux session";

pub struct SocketRow {
    pub port: u16,
    pub pid: u32,
    pub local: IpAddr,
    pub remote: Option<(IpAddr, u16)>,
    pub state: &'static str,
    pub socket: u64,
}

#[derive(Clone, Copy)]
pub enum SocketTable {
    Listeners,
    Connections,
    Tcp,
    Udp,
}

fn pids() -> io::Result<impl Iterator<Item = u32>> {
    Ok(fs::read_dir("/proc")?.filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok()))
}

struct ProcessStat {
    state: u8,
    parent: u32,
    session: u32,
    start: u64,
}

fn stat(pid: u32) -> io::Result<ProcessStat> {
    parse_stat(&fs::read(format!("/proc/{pid}/stat"))?)
}

fn parse_stat(data: &[u8]) -> io::Result<ProcessStat> {
    // The comm field can contain whitespace and closing parentheses.
    let suffix = data
        .iter()
        .rposition(|&b| b == b')')
        .and_then(|end| std::str::from_utf8(data.get(end + 2..)?).ok())
        .ok_or_else(|| io::Error::other("invalid process stat"))?;
    let invalid = || io::Error::other("incomplete process stat");
    let mut fields = suffix.split_ascii_whitespace();
    let state = fields
        .next()
        .and_then(|s| s.bytes().next())
        .ok_or_else(invalid)?;
    let parent = fields
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(invalid)?;
    let session = fields
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(invalid)?;
    let start = fields
        .nth(15)
        .and_then(|s| s.parse().ok())
        .ok_or_else(invalid)?;
    Ok(ProcessStat {
        state,
        parent,
        session,
        start,
    })
}

pub fn birth(pid: u32) -> io::Result<u64> {
    stat(pid).map(|info| info.start)
}

pub fn started_micros(_ticks: u64) -> Option<i64> {
    // The process stat identity is measured in clock ticks since boot.
    // Display falls back to sysinfo's wall-clock start time.
    None
}

pub fn parents() -> io::Result<BTreeMap<u32, u32>> {
    Ok(pids()?
        .filter_map(|pid| {
            let info = stat(pid).ok()?;
            // A reloader can leave a terminated worker as a zombie until it
            // next joins the child. Only live children can retain its socket.
            (!matches!(info.state, b'Z' | b'X')).then_some((pid, info.parent))
        })
        .collect())
}

pub fn image_stem(pid: u32) -> Option<String> {
    let path = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    Some(path.file_name()?.to_str()?.to_lowercase())
}

pub fn exit_on_interrupt() -> io::Result<()> {
    ctrlc::set_handler(|| std::process::exit(130)).map_err(io::Error::other)
}

pub fn interactive_input() -> bool {
    io::stdin().is_terminal()
}

pub fn ipv6_unavailable(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::EAFNOSUPPORT | libc::EPROTONOSUPPORT)
    )
}

pub fn bind_conflict(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
    )
}

fn address(field: &str) -> Option<(IpAddr, u16)> {
    let (ip, port) = field.split_once(':')?;
    let ip = match ip.len() {
        8 => Ipv4Addr::from(u32::from_str_radix(ip, 16).ok()?.to_ne_bytes()).into(),
        32 => {
            let mut bytes = [0; 16];
            for (index, word) in bytes.chunks_exact_mut(4).enumerate() {
                let start = index * 8;
                word.copy_from_slice(
                    &u32::from_str_radix(ip.get(start..start + 8)?, 16)
                        .ok()?
                        .to_ne_bytes(),
                );
            }
            Ipv6Addr::from(bytes).into()
        }
        _ => return None,
    };
    Some((ip, u16::from_str_radix(port, 16).ok()?))
}

fn parse_row(line: &str, table: SocketTable) -> Option<SocketRow> {
    let mut fields = line.split_ascii_whitespace().skip(1);
    let (local, port) = address(fields.next()?)?;
    let remote = address(fields.next()?)?;
    let code = u8::from_str_radix(fields.next()?, 16).ok()?;
    let socket = fields.nth(5)?.parse().ok()?;
    let state = match (table, code) {
        (SocketTable::Udp, _) => "Bound",
        (SocketTable::Listeners, code) if code != 10 => return None,
        (SocketTable::Connections, 10) => return None,
        (_, 1) => "Established",
        (_, 2) => "SynSent",
        (_, 3 | 12) => "SynRecv",
        (_, 4) => "FinWait1",
        (_, 5) => "FinWait2",
        (_, 6) => "TimeWait",
        (_, 7) => "Close",
        (_, 8) => "CloseWait",
        (_, 9) => "LastAck",
        (_, 10) => "Listen",
        (_, 11) => "Closing",
        _ => "Unknown",
    };
    (port != 0).then_some(SocketRow {
        port,
        pid: 0,
        local,
        remote: (remote.1 != 0 && !matches!(state, "Listen" | "Bound")).then_some(remote),
        state,
        socket,
    })
}

fn socket_inode(path: &Path) -> Option<u64> {
    let path = fs::read_link(path).ok()?;
    path.as_os_str()
        .to_str()?
        .strip_prefix("socket:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

pub fn visit_sockets(table: SocketTable, mut visit: impl FnMut(SocketRow)) -> io::Result<()> {
    let files = match table {
        SocketTable::Udp => ["udp", "udp6"],
        _ => ["tcp", "tcp6"],
    };
    let mut rows = Vec::new();
    for file in files {
        let data = match fs::read_to_string(format!("/proc/self/net/{file}")) {
            Err(err) if file.ends_with('6') && err.kind() == io::ErrorKind::NotFound => continue,
            result => result?,
        };
        rows.extend(
            data.lines()
                .skip(1)
                .filter_map(|line| parse_row(line, table)),
        );
    }
    let mut owners: BTreeMap<u64, Vec<u32>> = rows
        .iter()
        .filter(|row| row.socket != 0)
        .map(|row| (row.socket, Vec::new()))
        .collect();
    if !owners.is_empty() {
        for pid in pids()? {
            let Ok(start) = birth(pid) else { continue };
            let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else {
                continue;
            };
            let matched: BTreeSet<_> = fds
                .filter_map(|fd| socket_inode(&fd.ok()?.path()))
                .filter(|inode| owners.contains_key(inode))
                .collect();
            if !matched.is_empty() && birth(pid).ok() == Some(start) {
                for inode in matched {
                    owners.get_mut(&inode).unwrap().push(pid);
                }
            }
        }
    }
    for row in rows {
        match owners.get(&row.socket).map(Vec::as_slice) {
            Some(pids) if !pids.is_empty() => {
                for &pid in pids {
                    visit(SocketRow { pid, ..row });
                }
            }
            _ => visit(row),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_reads_start_time_after_a_non_utf8_command_with_parentheses() {
        let row = b"410 (worker \xff) (dev)) S 41 42 43 0 -1 4194560 25 0 0 0 1 2 0 0 20 0 2 0 987654 4096";
        let stat = parse_stat(row).unwrap();
        assert_eq!(
            (stat.state, stat.parent, stat.session, stat.start),
            (b'S', 41, 43, 987654)
        );
        assert!(parse_stat(b"410 (worker) S 41 42 43").is_err());
    }

    #[test]
    fn proc_socket_rows_decode_ipv4_listeners_and_ipv6_peers() {
        let listen = " 0: 0100007F:1F40 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 192837";
        let row = parse_row(listen, SocketTable::Listeners).unwrap();
        assert_eq!((row.local, row.port), ("127.0.0.1".parse().unwrap(), 8000));
        assert_eq!(
            (row.state, row.remote, row.socket),
            ("Listen", None, 192837)
        );
        assert!(parse_row(listen, SocketTable::Connections).is_none());

        let connected = " 1: B80D0120000000000000000001000000:1F40 B80D0120000000000000000002000000:C350 01 00000000:00000000 00:00000000 00000000 1000 0 192838";
        let row = parse_row(connected, SocketTable::Connections).unwrap();
        assert_eq!(row.local, "2001:db8::1".parse::<IpAddr>().unwrap());
        assert_eq!(row.remote, Some(("2001:db8::2".parse().unwrap(), 50_000)));
        assert_eq!(row.state, "Established");
        assert!(parse_row(connected, SocketTable::Listeners).is_none());
    }

    #[test]
    fn proc_udp_rows_require_a_valid_bound_port_and_inode_field() {
        let bound = " 2: 0100007F:14E9 00000000:0000 07 00000000:00000000 00:00000000 00000000 1000 0 192839";
        let row = parse_row(bound, SocketTable::Udp).unwrap();
        assert_eq!(
            (row.port, row.state, row.remote, row.socket),
            (5353, "Bound", None, 192839)
        );
        for invalid in [
            bound.replace("14E9", "0000"),
            bound.replace("0100007F", "0100007X"),
            bound.replace("192839", ""),
            bound.replace("192839", "unknown"),
        ] {
            assert!(
                parse_row(&invalid, SocketTable::Udp).is_none(),
                "{invalid:?}"
            );
        }
    }
}
