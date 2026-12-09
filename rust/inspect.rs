use crate::args::Options;
use crate::platform::{self, SocketTable};
use port_zap::recognition;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::PathBuf,
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Endpoint {
    pub port: u16,
    pub proto: &'static str,
    pub pid: u32,
    pub state: String,
    pub local: String,
    pub remote: String,
    pub remote_port: u16,
    #[cfg(target_os = "macos")]
    pub socket: u64,
}
fn protocols(opts: &Options) -> (bool, bool) {
    (
        opts.tcp || !opts.udp,
        (opts.udp || !opts.tcp) && !(opts.listen || opts.established || (opts.kill && opts.dev)),
    )
}

fn matches_port(opts: &Options, port: u16) -> bool {
    port != 0
        && (opts.ports.is_empty() || opts.ports.contains(&port))
        && opts.range.is_none_or(|(lo, hi)| (lo..=hi).contains(&port))
}
pub fn endpoints(opts: &Options) -> io::Result<Vec<Endpoint>> {
    let (tcp, udp) = protocols(opts);
    let mut rows = Vec::new();
    let mut collect = |r: platform::SocketRow| {
        if !matches_port(opts, r.port) {
            return;
        }
        let selected = match r.state {
            "Listen" => !opts.established || opts.listen,
            "Established" => {
                !(opts.kill && opts.dev) && (opts.established || (!opts.kill && !opts.listen))
            }
            "Bound" => udp,
            _ => !(opts.listen || opts.established || opts.kill),
        };
        if selected {
            let (remote, remote_port) = r
                .remote
                .map_or_else(|| (String::new(), 0), |(ip, port)| (ip.to_string(), port));
            rows.push(Endpoint {
                port: r.port,
                proto: if r.state == "Bound" { "UDP" } else { "TCP" },
                pid: r.pid,
                state: r.state.to_owned(),
                local: r.local.to_string(),
                remote,
                remote_port,
                #[cfg(target_os = "macos")]
                socket: r.socket,
            });
        }
    };
    if tcp {
        let table = if (opts.kill && opts.dev) || (!opts.established && (opts.listen || opts.kill))
        {
            SocketTable::Listeners
        } else if opts.established && !opts.listen {
            SocketTable::Connections
        } else {
            SocketTable::Tcp
        };
        platform::visit_sockets(table, &mut collect)?;
    }
    if udp {
        platform::visit_sockets(SocketTable::Udp, collect)?;
    }
    rows.sort_unstable();
    rows.dedup();
    Ok(rows)
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Info {
    pub name: String,
    pub stem: String,
    pub exe: Option<PathBuf>,
    pub cwd: Option<PathBuf>,
    pub cmd: Vec<String>,
    pub parent: Option<u32>,
    pub created: u64,
    pub birth: Option<u64>,
    pub session: Option<u32>,
    #[cfg(windows)]
    pub user: Option<sysinfo::Uid>,
    pub app: Option<&'static str>,
    pub kind: &'static str,
}
fn read_processes(pids: Option<&[Pid]>, safety: bool) -> BTreeMap<u32, Info> {
    let births: BTreeMap<_, _> = if safety {
        pids.into_iter()
            .flatten()
            .filter_map(|p| Some((p.as_u32(), crate::platform::birth(p.as_u32()).ok()?)))
            .collect()
    } else {
        BTreeMap::new()
    };
    let mut system = System::new();
    let mut refresh = ProcessRefreshKind::nothing()
        .with_cmd(UpdateKind::Always)
        .with_cwd(UpdateKind::Always)
        .with_exe(UpdateKind::Always);
    if safety {
        refresh = refresh.with_user(UpdateKind::Always);
    }
    system.refresh_processes_specifics(
        pids.map_or(ProcessesToUpdate::All, ProcessesToUpdate::Some),
        true,
        refresh,
    );
    system
        .processes()
        .iter()
        .filter(|(pid, _)| pid.as_u32() != 0)
        .map(|(pid, p)| {
            let name = p.name().to_string_lossy().into_owned();
            let lower = name.to_lowercase();
            let stem = lower.strip_suffix(".exe").unwrap_or(&lower).to_owned();
            let valid_command = p.cmd().iter().all(|arg| arg.to_str().is_some());
            let cmd = p
                .cmd()
                .iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            let app = recognition::app(&stem, &cmd, p.cwd());
            let kind = app.unwrap_or_else(|| recognition::label(&stem, &cmd));
            (
                pid.as_u32(),
                Info {
                    name,
                    stem,
                    exe: p.exe().map(Into::into),
                    cwd: p.cwd().map(|dir| dir.components().collect()),
                    cmd,
                    parent: p.parent().map(Pid::as_u32),
                    created: p.start_time(),
                    birth: births.get(&pid.as_u32()).copied().filter(|_| valid_command),
                    session: p.session_id().map(Pid::as_u32),
                    #[cfg(windows)]
                    user: p.user_id().cloned(),
                    app,
                    kind,
                },
            )
        })
        .collect()
}

pub fn processes(pids: Option<&[Pid]>, safety: bool) -> BTreeMap<u32, Info> {
    let mut infos = read_processes(pids, safety);
    let missing: BTreeSet<_> = infos
        .values()
        .filter_map(|info| {
            let parent = info.parent?;
            (recognition::python(&info.stem)
                && recognition::worker(&info.cmd, parent)
                && !infos.contains_key(&parent))
            .then_some(Pid::from_u32(parent))
        })
        .collect();
    if !missing.is_empty() {
        infos.extend(read_processes(
            Some(&missing.into_iter().collect::<Vec<_>>()),
            safety,
        ));
    }
    let workers = infos
        .iter()
        .filter_map(|(pid, info)| {
            let parent = info.parent?;
            if !recognition::python(&info.stem) || !recognition::worker(&info.cmd, parent) {
                return None;
            }
            let launcher = infos.get(&parent)?;
            (launcher.app == Some("Uvicorn/FastAPI")
                && launcher.cmd.iter().skip(1).any(|arg| arg == "--reload")
                && info.cwd.is_some()
                && info.cwd == launcher.cwd
                && port_zap::projects::app_project(launcher.cwd.as_deref()?, &launcher.cmd).is_ok())
            .then_some(*pid)
        })
        .collect::<Vec<_>>();
    for pid in workers {
        let worker = infos.get_mut(&pid).unwrap();
        worker.app = Some("Uvicorn/FastAPI");
        worker.kind = "Uvicorn/FastAPI";
    }
    infos
}

const DEV_PORTS: &[u16] = &[
    80, 443, 1433, 2375, 2376, 3000, 3001, 3306, 4200, 4317, 4318, 4321, 5000, 5001, 5173, 5174,
    5432, 5555, 5601, 5672, 5984, 6333, 6379, 8000, 8001, 8002, 8080, 8081, 8082, 8443, 8888, 9000,
    9090, 9092, 9200, 9229, 9411, 11211, 15672, 27017,
];
// Process patterns follow fnmatch: repeated stars match a sequence and an
// unclosed bracket is literal. Path globs give these spellings other meanings.
fn process_glob(pattern: &str) -> Option<glob::Pattern> {
    if let Ok(glob) = glob::Pattern::new(pattern) {
        return Some(glob);
    }
    let chars: Vec<_> = pattern.chars().collect();
    let last_close = chars.iter().rposition(|&c| c == ']');
    let mut normalized = String::with_capacity(pattern.len());
    let mut index = 0;
    while index < chars.len() {
        match chars[index] {
            '*' => {
                normalized.push('*');
                while chars.get(index + 1) == Some(&'*') {
                    index += 1;
                }
            }
            '[' => {
                let start = index + 1 + usize::from(chars.get(index + 1) == Some(&'!'));
                if last_close.is_some_and(|last| last > start) {
                    let end = start + 1 + chars[start + 1..].iter().position(|&c| c == ']')?;
                    normalized.extend(&chars[index..=end]);
                    index = end;
                } else {
                    normalized.push_str("[[]");
                }
            }
            c => normalized.push(c),
        }
        index += 1;
    }
    glob::Pattern::new(&normalized).ok()
}

pub fn select(opts: &Options, rows: &mut Vec<Endpoint>, infos: &BTreeMap<u32, Info>) {
    let pattern = opts.process.as_ref().map(|p| {
        let lower = p.to_lowercase();
        lower.strip_suffix(".exe").unwrap_or(&lower).to_owned()
    });
    let glob = pattern.as_deref().and_then(process_glob);
    let unknown = Info::default();
    rows.retain(|row| {
        let info = infos.get(&row.pid).unwrap_or(&unknown);
        let runtime = !(opts.node || opts.py || opts.uvicorn)
            || opts.node && recognition::node(&info.stem)
            || opts.py
                && (recognition::python(&info.stem)
                    || matches!(
                        info.kind,
                        "Python runtime"
                            | "Uvicorn/FastAPI"
                            | "Flask"
                            | "Django"
                            | "Gunicorn"
                            | "Hypercorn"
                    ))
            || opts.uvicorn && info.kind == "Uvicorn/FastAPI";
        runtime
            && pattern.as_ref().is_none_or(|p| {
                glob.as_ref()
                    .map_or(info.stem == *p, |glob| glob.matches(&info.stem))
            })
            && (!opts.dev
                || !info.kind.is_empty()
                || DEV_PORTS.binary_search(&row.port).is_ok()
                || (opts.kill && !opts.ports.is_empty()))
    });
}
pub type Snapshot = (Vec<Endpoint>, BTreeMap<u32, Info>);
fn summary_processes(pids: &[Pid]) -> BTreeMap<u32, Info> {
    let mut infos = BTreeMap::new();
    let mut detailed = Vec::new();
    for &pid in pids {
        if pid.as_u32() == 0 {
            continue;
        }
        let Some(stem) = crate::platform::image_stem(pid.as_u32()) else {
            detailed.push(pid);
            continue;
        };
        let kind = recognition::label(&stem, &[]);
        if recognition::node(&stem)
            || recognition::python(&stem)
            || matches!(kind, "Python runtime" | "Uvicorn/FastAPI")
            || matches!(stem.as_str(), "java" | "javaw")
        {
            detailed.push(pid);
        } else {
            infos.insert(
                pid.as_u32(),
                Info {
                    stem,
                    kind,
                    ..Info::default()
                },
            );
        }
    }
    if !detailed.is_empty() {
        infos.extend(processes(Some(&detailed), false));
    }
    infos
}

/// Tree output follows each owner's ancestors and descendants up to 32 levels.
fn tree_process_ids(owners: &[Pid], parents: &BTreeMap<u32, u32>) -> BTreeSet<Pid> {
    let mut wanted = BTreeSet::new();
    let mut children = BTreeMap::<u32, Vec<u32>>::new();
    for (&pid, &parent) in parents {
        children.entry(parent).or_default().push(pid);
    }
    let mut level = Vec::new();
    for owner in owners {
        let mut pid = owner.as_u32();
        if pid == 0 {
            continue;
        }
        level.push(pid);
        for _ in 0..32 {
            let Some(&parent) = parents.get(&pid) else {
                break;
            };
            if parent == 0 {
                break;
            }
            wanted.insert(Pid::from_u32(parent));
            pid = parent;
        }
    }
    let mut descendants: BTreeSet<_> = level.iter().copied().collect();
    for _ in 0..32 {
        let mut next = Vec::new();
        for pid in level {
            for &child in children.get(&pid).into_iter().flatten() {
                if descendants.insert(child) {
                    next.push(child);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        level = next;
    }
    wanted.extend(descendants.into_iter().map(Pid::from_u32));
    wanted
}

pub fn snapshot(opts: &Options) -> io::Result<Snapshot> {
    let mut rows = endpoints(opts)?;
    if rows.is_empty() {
        return Ok((rows, BTreeMap::new()));
    }
    let pids: Vec<_> = rows
        .iter()
        .map(|r| Pid::from_u32(r.pid))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut infos = if opts.tree {
        let mut wanted = tree_process_ids(&pids, &crate::platform::parents()?);
        if opts.kill {
            wanted.insert(Pid::from_u32(std::process::id()));
        }
        processes(Some(&wanted.into_iter().collect::<Vec<_>>()), opts.kill)
    } else if opts.kill {
        let parents = crate::platform::parents()?;
        let mut wanted: BTreeSet<_> = pids.iter().copied().collect();
        for p in &pids {
            if let Some(parent) = parents.get(&p.as_u32()) {
                wanted.insert(Pid::from_u32(*parent));
            }
        }
        for (pid, parent) in parents {
            if pids.binary_search(&Pid::from_u32(parent)).is_ok() {
                wanted.insert(Pid::from_u32(pid));
            }
        }
        wanted.insert(Pid::from_u32(std::process::id()));
        processes(Some(&wanted.into_iter().collect::<Vec<_>>()), true)
    } else if !opts.detail && pids.len() > 1 {
        summary_processes(&pids)
    } else {
        processes(Some(&pids), false)
    };
    if opts.detail && !opts.kill {
        for pid in pids {
            if let Some(info) = infos.get_mut(&pid.as_u32()) {
                info.birth = crate::platform::birth(pid.as_u32()).ok();
            }
        }
    }
    select(opts, &mut rows, &infos);
    Ok((rows, infos))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn socket_tables_report_real_ipv4_and_ipv6_owners_and_peers() {
        use std::net::{TcpListener, TcpStream, UdpSocket};
        for address in ["127.0.0.1", "::1"] {
            let listener = match TcpListener::bind((address, 0)) {
                Err(err)
                    if address == "::1"
                        && (platform::ipv6_unavailable(&err)
                            || err.kind() == io::ErrorKind::AddrNotAvailable) =>
                {
                    continue;
                }
                result => result.unwrap(),
            };
            let port = listener.local_addr().unwrap().port();
            let client = TcpStream::connect((address, port)).unwrap();
            let (_peer, remote) = listener.accept().unwrap();
            let udp = UdpSocket::bind((address, 0)).unwrap();
            let udp_port = udp.local_addr().unwrap().port();
            let mut opts = Options {
                ports: [port, udp_port].into(),
                ..Options::default()
            };
            let rows = endpoints(&opts).unwrap();
            let our_row = |r: &&Endpoint| r.pid == std::process::id() && r.local == address;
            assert!(
                rows.iter()
                    .filter(our_row)
                    .any(|r| r.port == udp_port && r.state == "Bound" && r.proto == "UDP")
            );
            assert!(
                rows.iter()
                    .filter(our_row)
                    .any(|r| r.port == port && r.state == "Listen" && r.remote.is_empty())
            );
            opts.established = true;
            let rows = endpoints(&opts).unwrap();
            assert!(
                rows.iter()
                    .all(|r| r.proto == "TCP" && r.state == "Established")
            );
            assert!(
                rows.iter().filter(our_row).any(|r| r.port == port
                    && r.remote == address
                    && r.remote_port == remote.port())
            );
            assert_eq!(client.local_addr().unwrap(), remote);
        }
    }

    #[test]
    fn tree_scope_includes_relatives_but_excludes_sibling_branches() {
        let parents = [(1, 0), (2, 1), (3, 2), (4, 2), (5, 3), (6, 5), (7, 4)].into();
        let ids = tree_process_ids(&[Pid::from_u32(3), Pid::from_u32(5)], &parents);
        assert_eq!(
            ids.into_iter().map(Pid::as_u32).collect::<Vec<_>>(),
            [1, 2, 3, 5, 6]
        );
    }
    fn listener(pid: u32, port: u16) -> Endpoint {
        Endpoint {
            port,
            proto: "TCP",
            pid,
            state: "Listen".into(),
            local: "127.0.0.1".into(),
            remote: String::new(),
            remote_port: 0,
            #[cfg(target_os = "macos")]
            socket: 1,
        }
    }
    #[test]
    fn combines_port_range_glob_and_runtime_filters() {
        let args = [
            "7999,8000",
            "-R",
            "8000-8002",
            "8002",
            "-p",
            "*O*.EXE",
            "-tcp",
            "-node",
            "-py",
            "-json",
        ];
        let opts = crate::args::parse(args.map(String::from)).unwrap().unwrap();
        assert_eq!(protocols(&opts), (true, false));
        assert!(process_glob("p**[yt]*").unwrap().matches("python"));
        assert!(process_glob("worker*[").unwrap().matches("worker["));
        let mut rows = vec![
            listener(101, 8000),
            listener(102, 8002),
            listener(101, 7999),
            listener(101, 8001),
            listener(103, 8000),
            listener(104, 8000),
        ];
        let infos = [(101, "node"), (102, "python"), (103, "py"), (104, "other")]
            .map(|(pid, name)| {
                (
                    pid,
                    Info {
                        stem: name.into(),
                        ..Info::default()
                    },
                )
            })
            .into();
        rows.retain(|row| matches_port(&opts, row.port));
        select(&opts, &mut rows, &infos);
        assert_eq!(rows, [listener(101, 8000), listener(102, 8002)]);
    }
    #[test]
    fn watch_reports_owner_changes_and_returns_130() {
        let opts = Options {
            watch: true,
            json: true,
            ..Options::default()
        };
        let old = listener(101, 8000);
        let new = listener(102, 8000);
        let mut snapshots = [
            (
                vec![
                    old.clone(),
                    Endpoint {
                        local: "::1".into(),
                        ..old
                    },
                ],
                BTreeMap::new(),
            ),
            (vec![new], BTreeMap::new()),
        ]
        .into_iter();
        let mut waits = [false, true].into_iter();
        let mut out = Vec::new();
        let code = crate::run_snapshots(
            &opts,
            || Ok(snapshots.next().unwrap()),
            |delay| {
                assert!(delay <= std::time::Duration::from_secs(opts.interval));
                waits.next().unwrap()
            },
            &mut out,
        )
        .unwrap();
        assert_eq!(code, std::process::ExitCode::from(130));
        let snapshots: Vec<serde_json::Value> = std::str::from_utf8(&out)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let [before, after] = snapshots.as_slice() else {
            panic!("expected two JSON lines")
        };
        assert_eq!(before["Ports"].as_array().unwrap().len(), 1);
        assert_eq!(before["Ports"][0]["PID"], 101);
        assert_eq!(after["Ports"][0]["PID"], 102);
        assert_eq!(before["Opened"], serde_json::json!([]));
        assert_eq!(before["Closed"], serde_json::json!([]));
        assert_eq!(after["Opened"], after["Ports"]);
        assert_eq!(after["Closed"], before["Ports"]);
    }
}
