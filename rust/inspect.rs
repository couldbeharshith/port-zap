use crate::args::Options;
use netstat2::{
    self as net, AddressFamilyFlags as Families, ProtocolFlags as Protocols, ProtocolSocketInfo,
};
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
}
pub fn endpoints(opts: &Options) -> io::Result<Vec<Endpoint>> {
    let mut protocols = Protocols::empty();
    if opts.tcp || !opts.udp {
        protocols |= Protocols::TCP;
    }
    if (opts.udp || !opts.tcp) && !(opts.listen || opts.established) {
        protocols |= Protocols::UDP;
    }
    let sockets = net::get_sockets_info(Families::IPV4 | Families::IPV6, protocols)
        .map_err(io::Error::other)?;
    let mut rows = Vec::new();
    for sock in sockets {
        let port = sock.local_port();
        if port == 0
            || (!opts.ports.is_empty() && !opts.ports.contains(&port))
            || opts
                .range
                .is_some_and(|(lo, hi)| !(lo..=hi).contains(&port))
        {
            continue;
        }
        let local = sock.local_addr().to_string();
        let (proto, state, remote, remote_port) = match sock.protocol_socket_info {
            ProtocolSocketInfo::Udp(_) => ("UDP", "Bound".to_owned(), String::new(), 0),
            ProtocolSocketInfo::Tcp(t) => {
                let state = match t.state {
                    net::TcpState::SynReceived => "SynRcvd".into(),
                    s => format!("{s:?}"),
                };
                let has_peer = t.state != net::TcpState::Listen && t.remote_port != 0;
                (
                    "TCP",
                    state,
                    if has_peer {
                        t.remote_addr.to_string()
                    } else {
                        String::new()
                    },
                    if has_peer { t.remote_port } else { 0 },
                )
            }
        };
        if (opts.listen || opts.established)
            && !(opts.listen && state == "Listen" || opts.established && state == "Established")
            || opts.kill
                && ((opts.dev && state != "Listen")
                    || (!opts.established && state != "Listen" && state != "Bound"))
        {
            continue;
        }
        rows.push(Endpoint {
            port,
            proto,
            pid: sock.associated_pids.first().copied().unwrap_or_default(),
            state,
            local,
            remote,
            remote_port,
        });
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
    pub user: Option<sysinfo::Uid>,
    pub app: Option<&'static str>,
    pub kind: &'static str,
}
pub fn processes(pids: Option<&[Pid]>, safety: bool) -> BTreeMap<u32, Info> {
    let births: BTreeMap<_, _> = if safety {
        pids.into_iter()
            .flatten()
            .filter_map(|p| Some((p.as_u32(), crate::windows::birth(p.as_u32()).ok()?)))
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
    let mut infos: BTreeMap<_, _> = system
        .processes()
        .iter()
        .map(|(pid, p)| {
            let name = p.name().to_string_lossy().into_owned();
            let lower = name.to_lowercase();
            let stem = lower.trim_end_matches(".exe").to_owned();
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
                    cwd: p.cwd().map(Into::into),
                    cmd,
                    parent: p.parent().map(Pid::as_u32),
                    created: p.start_time(),
                    birth: births.get(&pid.as_u32()).copied(),
                    session: p.session_id().map(Pid::as_u32),
                    user: p.user_id().cloned(),
                    app,
                    kind,
                },
            )
        })
        .collect();
    let workers = infos
        .iter()
        .filter_map(|(pid, info)| {
            let parent = info.parent?;
            if !recognition::python(&info.stem) || !recognition::worker(&info.cmd, parent) {
                return None;
            }
            let launcher = infos.get(&parent)?;
            (launcher.app == Some("Uvicorn/FastAPI")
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
pub fn select(opts: &Options, rows: &mut Vec<Endpoint>, infos: &BTreeMap<u32, Info>) {
    let pattern = opts
        .process
        .as_ref()
        .map(|p| p.to_lowercase().trim_end_matches(".exe").to_owned());
    let glob = pattern.as_ref().and_then(|p| glob::Pattern::new(p).ok());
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
                || DEV_PORTS.contains(&row.port)
                || (opts.kill && !opts.ports.is_empty()))
    });
}
pub type Snapshot = (Vec<Endpoint>, BTreeMap<u32, Info>);
pub fn snapshot(opts: &Options) -> io::Result<Snapshot> {
    let mut rows = endpoints(opts)?;
    let pids: Vec<_> = rows
        .iter()
        .map(|r| Pid::from_u32(r.pid))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let infos = if opts.kill && opts.tree {
        let pids = crate::windows::parents()?
            .into_keys()
            .map(Pid::from_u32)
            .collect::<Vec<_>>();
        processes(Some(&pids), true)
    } else if opts.kill {
        let parents = crate::windows::parents()?;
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
    } else if opts.tree {
        processes(None, opts.kill)
    } else if pids.is_empty() {
        BTreeMap::new()
    } else {
        processes(Some(&pids), false)
    };
    select(opts, &mut rows, &infos);
    Ok((rows, infos))
}
