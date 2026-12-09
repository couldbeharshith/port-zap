use libc::{c_int, proc_bsdinfo, proc_fdinfo};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    os::unix::ffi::OsStrExt,
    path::Path,
    ptr,
};

#[path = "macos/process.rs"]
mod process;

pub use process::{
    Pinned, ensure_cleanup_supported, interactive_input, protected_image, services, verify_account,
};

pub const SESSION_LABEL: &str = "macOS audit session";

const PROC_ALL_PIDS: u32 = 1;
const PROX_FDTYPE_SOCKET: u32 = 2;
const PROC_PIDFDSOCKETINFO: c_int = 3;
const SOCKINFO_IN: c_int = 1;
const SOCKINFO_TCP: c_int = 2;
const INI_IPV4: u8 = 1;
const INI_IPV6: u8 = 2;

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

// Prefixes of the public Darwin sys/proc_info.h structures. The kernel writes
// the entire socket_fdinfo, including the protocol union, into aligned storage.
#[repr(C)]
struct InternetSocket {
    foreign_port: c_int,
    local_port: c_int,
    generation: u64,
    flags: u32,
    flow: u32,
    versions: u8,
    ttl: u8,
    reserved: u32,
    foreign_address: [u8; 16],
    local_address: [u8; 16],
    v4_tos: u8,
    v6: InternetSocketV6,
}

#[repr(C)]
struct InternetSocketV6 {
    hlim: u8,
    checksum: c_int,
    ifindex: u16,
    hops: i16,
}

#[repr(C)]
struct SocketInfoPrefix {
    file_info: [u64; 3],
    stat: libc::vinfo_stat,
    socket: u64,
    pcb: u64,
    socket_type: c_int,
    protocol: c_int,
    family: c_int,
    options: [u16; 8],
    oobmark: u32,
    buffers: [u32; 12],
    kind: c_int,
    reserved: u32,
    internet: InternetSocket,
    tcp_state: c_int,
}

fn pids() -> io::Result<Vec<c_int>> {
    // proc_listpids sizes and return values are in bytes.
    let needed = unsafe { libc::proc_listpids(PROC_ALL_PIDS, 0, ptr::null_mut(), 0) };
    if needed <= 0 {
        return Err(io::Error::last_os_error());
    }
    let mut entries = vec![0; needed as usize / size_of::<c_int>() + 64];
    loop {
        let capacity =
            c_int::try_from(size_of_val(entries.as_slice())).map_err(io::Error::other)?;
        let bytes =
            unsafe { libc::proc_listpids(PROC_ALL_PIDS, 0, entries.as_mut_ptr().cast(), capacity) };
        if bytes <= 0 {
            return Err(io::Error::last_os_error());
        }
        if bytes < capacity {
            entries.truncate(bytes as usize / size_of::<c_int>());
            entries.retain(|&pid| pid > 0);
            return Ok(entries);
        }
        entries.resize(entries.len() * 2, 0);
    }
}

fn bsd_info(pid: c_int) -> io::Result<proc_bsdinfo> {
    // The C structure consists of scalar fields and character arrays.
    let mut info: proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = size_of::<proc_bsdinfo>() as c_int;
    let read =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    if read != size {
        return Err(if read <= 0 {
            io::Error::last_os_error()
        } else {
            io::Error::other("incomplete process information")
        });
    }
    Ok(info)
}

fn start_time(info: &proc_bsdinfo) -> u64 {
    info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec
}

pub fn birth(pid: u32) -> io::Result<u64> {
    bsd_info(pid as c_int).map(|info| start_time(&info))
}

pub fn started_micros(micros: u64) -> Option<i64> {
    i64::try_from(micros).ok()
}

pub fn parents() -> io::Result<BTreeMap<u32, u32>> {
    Ok(pids()?
        .into_iter()
        .filter_map(|pid| {
            let info = bsd_info(pid).ok()?;
            Some((pid as u32, info.pbi_ppid))
        })
        .collect())
}

pub fn image_stem(pid: u32) -> Option<String> {
    let mut path = [0u8; 4096];
    let bytes =
        unsafe { libc::proc_pidpath(pid as c_int, path.as_mut_ptr().cast(), path.len() as u32) };
    if bytes <= 0 || bytes as usize >= path.len() {
        return None;
    }
    let path = path.split(|&byte| byte == 0).next()?;
    Some(
        Path::new(OsStr::from_bytes(path))
            .file_name()?
            .to_str()?
            .to_lowercase(),
    )
}

pub fn exit_on_interrupt() -> io::Result<()> {
    ctrlc::set_handler(|| std::process::exit(130)).map_err(io::Error::other)
}

pub fn ipv6_unavailable(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::EAFNOSUPPORT | libc::EPROTONOSUPPORT)
    )
}

pub fn bind_conflict(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::AddrInUse
}

fn tcp_state(code: c_int) -> &'static str {
    match code {
        0 => "Close",
        1 => "Listen",
        2 => "SynSent",
        3 => "SynRecv",
        4 => "Established",
        5 => "CloseWait",
        6 => "FinWait1",
        7 => "Closing",
        8 => "LastAck",
        9 => "FinWait2",
        10 => "TimeWait",
        _ => "Unknown",
    }
}

fn addresses(socket: &SocketInfoPrefix) -> impl Iterator<Item = (IpAddr, IpAddr)> {
    let ip = &socket.internet;
    let v4 = (ip.versions & INI_IPV4 != 0).then(|| {
        let address =
            |bytes: [u8; 16]| IpAddr::V4(Ipv4Addr::new(bytes[12], bytes[13], bytes[14], bytes[15]));
        (address(ip.local_address), address(ip.foreign_address))
    });
    let v6 = (socket.family == libc::AF_INET6 && ip.versions & INI_IPV6 != 0).then(|| {
        (
            Ipv6Addr::from(ip.local_address).into(),
            Ipv6Addr::from(ip.foreign_address).into(),
        )
    });
    v4.into_iter().chain(v6)
}

pub fn visit_sockets(table: SocketTable, mut visit: impl FnMut(SocketRow)) -> io::Result<()> {
    let empty_fd = proc_fdinfo {
        proc_fd: 0,
        proc_fdtype: 0,
    };
    let mut fds = Vec::new();
    let mut rows = Vec::new();
    for pid in pids()? {
        // Processes can exit or deny access while walking the descriptor table.
        let Ok(info) = bsd_info(pid) else { continue };
        if info.pbi_nfiles == 0 {
            continue;
        }
        fds.resize(info.pbi_nfiles as usize + 32, empty_fd);
        let count = loop {
            let capacity =
                c_int::try_from(size_of_val(fds.as_slice())).map_err(io::Error::other)?;
            let bytes = unsafe {
                libc::proc_pidinfo(
                    pid,
                    libc::PROC_PIDLISTFDS,
                    0,
                    fds.as_mut_ptr().cast(),
                    capacity,
                )
            };
            if bytes <= 0 || bytes < capacity {
                break bytes.max(0) as usize / size_of::<proc_fdinfo>();
            }
            fds.resize(fds.len() * 2, empty_fd);
        };
        for fd in &fds[..count] {
            if fd.proc_fdtype != PROX_FDTYPE_SOCKET {
                continue;
            }
            let mut data = [0u64; 128];
            let read = unsafe {
                libc::proc_pidfdinfo(
                    pid,
                    fd.proc_fd,
                    PROC_PIDFDSOCKETINFO,
                    data.as_mut_ptr().cast(),
                    size_of_val(&data) as c_int,
                )
            };
            if read < size_of::<SocketInfoPrefix>() as c_int {
                continue;
            }
            // The initialized prefix contains only integers and byte arrays.
            let socket = unsafe { &*data.as_ptr().cast::<SocketInfoPrefix>() };
            if !matches!(socket.family, libc::AF_INET | libc::AF_INET6) {
                continue;
            }
            let state = match (socket.kind, socket.protocol, table) {
                (SOCKINFO_IN, libc::IPPROTO_UDP, SocketTable::Udp) => "Bound",
                (SOCKINFO_TCP, libc::IPPROTO_TCP, SocketTable::Tcp) => tcp_state(socket.tcp_state),
                (SOCKINFO_TCP, libc::IPPROTO_TCP, SocketTable::Listeners)
                    if socket.tcp_state == 1 =>
                {
                    "Listen"
                }
                (SOCKINFO_TCP, libc::IPPROTO_TCP, SocketTable::Connections)
                    if socket.tcp_state != 1 =>
                {
                    tcp_state(socket.tcp_state)
                }
                _ => continue,
            };
            let port = u16::from_be(socket.internet.local_port as u16);
            let peer = u16::from_be(socket.internet.foreign_port as u16);
            if port != 0 {
                rows.extend(addresses(socket).map(|(local, remote)| {
                    SocketRow {
                        pid: pid as u32,
                        local,
                        port,
                        remote: (peer != 0 && !matches!(state, "Bound" | "Listen"))
                            .then_some((remote, peer)),
                        state,
                        socket: socket.socket,
                    }
                }));
            }
        }
        if !rows.is_empty() && birth(pid as u32).ok() == Some(start_time(&info)) {
            rows.drain(..).for_each(&mut visit);
        } else {
            rows.clear();
        }
    }
    Ok(())
}
