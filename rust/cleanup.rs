use crate::{
    args::Options,
    display, free,
    inspect::{self, Endpoint, Info},
    platform::{self, Pinned},
};
use port_zap::{projects, recognition};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use sysinfo::Pid;

#[cfg(windows)]
const PROTECTED: &[&str] = &[
    "audiodg",
    "bash",
    "brave",
    "chatgpt",
    "chrome",
    "cmd",
    "code",
    "codex",
    "conhost",
    "csrss",
    "cursor",
    "devenv",
    "dllhost",
    "docker desktop",
    "dwm",
    "explorer",
    "firefox",
    "fontdrvhost",
    "idea64",
    "idle",
    "lsaiso",
    "lsass",
    "memory compression",
    "msedge",
    "msedgewebview2",
    "msmpeng",
    "onedrive",
    "openconsole",
    "opera",
    "powershell",
    "powershell_ise",
    "pwsh",
    "pycharm64",
    "registry",
    "rider64",
    "rundll32",
    "runtimebroker",
    "secure system",
    "securityhealthservice",
    "services",
    "sgrmbroker",
    "sihost",
    "smss",
    "ssh",
    "ssh-agent",
    "sshd",
    "svchost",
    "system",
    "tailscaled",
    "taskhostw",
    "vmcompute",
    "vmmem",
    "vmmemwsl",
    "vmwp",
    "windowsterminal",
    "wininit",
    "winlogon",
    "wsl",
    "wslhost",
    "wslrelay",
];

struct Protection {
    #[cfg(windows)]
    caller: Info,
    ancestors: BTreeSet<u32>,
    #[cfg(not(target_os = "linux"))]
    services: BTreeSet<u32>,
    parents: BTreeMap<u32, u32>,
}
impl Protection {
    fn with_caller(_caller: Info) -> io::Result<Self> {
        let caller_pid = std::process::id();
        let parents = platform::parents()?;
        let mut ancestors = BTreeSet::new();
        let mut pid = caller_pid;
        while pid != 0 && ancestors.insert(pid) {
            let Some(parent) = parents.get(&pid) else {
                break;
            };
            pid = *parent;
        }
        Ok(Self {
            #[cfg(windows)]
            caller: _caller,
            ancestors,
            parents,
            #[cfg(not(target_os = "linux"))]
            services: platform::services()?,
        })
    }
    fn children(&self, pid: u32) -> Vec<u32> {
        self.parents
            .iter()
            .filter_map(|(child, parent)| (*parent == pid).then_some(*child))
            .collect()
    }
}
fn eligible(
    opts: &Options,
    pid: u32,
    i: &Info,
    ctx: &Protection,
    scope: Option<&Path>,
) -> io::Result<Option<PathBuf>> {
    if pid <= 4 || ctx.ancestors.contains(&pid) {
        return Err(io::Error::other("system, service, or calling process"));
    }
    #[cfg(not(target_os = "linux"))]
    if ctx.services.contains(&pid) {
        return Err(io::Error::other("system, service, or calling process"));
    }
    #[cfg(windows)]
    if i.session.unwrap_or(0) == 0
        || i.session != ctx.caller.session
        || i.user.is_none()
        || i.user != ctx.caller.user
    {
        return Err(io::Error::other("another account or Windows session"));
    }
    #[cfg(unix)]
    platform::verify_account(pid)?;
    let (Some(exe), Some(cwd), Some(_birth)) = (&i.exe, &i.cwd, i.birth) else {
        return Err(io::Error::other("incomplete identity"));
    };
    if i.cmd.is_empty() || i.stem.is_empty() || i.created == 0 {
        return Err(io::Error::other("incomplete identity"));
    }
    let exe = projects::local(exe)?;
    #[cfg(windows)]
    let system = projects::local(Path::new(
        &env::var_os("SystemRoot").ok_or_else(|| io::Error::other("missing system directory"))?,
    ))?;
    #[cfg(windows)]
    let protected = PROTECTED.binary_search(&i.stem.as_str()).is_ok()
        || exe.starts_with(system)
        || exe.components().any(|p| {
            matches!(
                p.as_os_str().to_string_lossy().to_lowercase().as_str(),
                "windowsapps"
                    | "microsoft vs code"
                    | "docker"
                    | "microsoft edge"
                    | "google chrome"
                    | "jetbrains"
                    | ".vscode"
                    | ".cursor"
            )
        });
    #[cfg(unix)]
    let protected = platform::protected_image(&exe, &i.stem);
    if protected || recognition::shared(&i.stem).is_some() {
        return Err(io::Error::other(
            "protected system, desktop, or shared-service process",
        ));
    }
    if opts.dev {
        if i.app.is_none() {
            return Err(io::Error::other("no verified app-server command"));
        }
        let root = projects::app_project(cwd, &i.cmd)?;
        if let Some(scope) = scope
            && !projects::in_scope(&root, scope)?
        {
            return Ok(None);
        }
        return Ok(Some(root));
    }
    if opts.ports.is_empty()
        && i.app.is_none()
        && opts
            .process
            .as_ref()
            .is_none_or(|s| s.contains(['*', '?', '[']))
    {
        return Err(io::Error::other(
            "specify an individual port or exact process name",
        ));
    }
    Ok(Some(cwd.clone()))
}

struct Owner {
    pid: u32,
    info: Info,
    handle: Pinned,
}
struct Target {
    owner: Owner,
    worker: Option<Owner>,
    root: PathBuf,
    rows: Vec<Endpoint>,
}

fn reload_children(
    ctx: &Protection,
    owner: u32,
    _info: &Info,
    _infos: &BTreeMap<u32, Info>,
) -> Vec<u32> {
    let children = ctx.children(owner);
    #[cfg(unix)]
    let children = children
        .into_iter()
        .filter(|pid| {
            !_infos.get(pid).is_some_and(|child| {
                child.parent == Some(owner)
                    && child.cwd == _info.cwd
                    && child.exe == _info.exe
                    && child.birth.is_some()
                    && child.birth >= _info.birth
                    && recognition::python(&child.stem)
                    && recognition::resource_tracker(&child.cmd)
            })
        })
        .collect();
    children
}

fn metadata(parent: u32, child: Option<u32>) -> BTreeMap<u32, Info> {
    let pids = std::iter::once(parent)
        .chain(child)
        .map(Pid::from_u32)
        .collect::<Vec<_>>();
    inspect::processes(Some(&pids), true)
}
fn same_identity(preview: &Info, now: Option<&Info>) -> io::Result<()> {
    if preview.birth.is_none() || Some(preview) != now {
        return Err(io::Error::other("identity or server command changed"));
    }
    Ok(())
}
fn owns(rows: &[Endpoint], current: &[Endpoint]) -> io::Result<()> {
    if !rows.iter().any(|e| current.contains(e)) {
        return Err(io::Error::other("no longer owns a selected endpoint"));
    }
    Ok(())
}

#[cfg(unix)]
fn shares_listener(row: &Endpoint, pid: u32, current: &[Endpoint]) -> bool {
    row.socket != 0 && row.state == "Listen" && current.contains(&Endpoint { pid, ..row.clone() })
}

fn recheck_sockets(opts: &Options, rows: &[Endpoint], _worker: Option<&Owner>) -> io::Result<()> {
    let current = inspect::endpoints(opts)?;
    owns(rows, &current)?;
    #[cfg(unix)]
    if let Some(worker) = _worker
        && !rows
            .iter()
            .any(|row| current.contains(row) && shares_listener(row, worker.pid, &current))
    {
        return Err(io::Error::other(
            "reload worker no longer shares the selected listener",
        ));
    }
    Ok(())
}
fn plan(
    opts: &Options,
    pid: u32,
    rows: Vec<Endpoint>,
    infos: &BTreeMap<u32, Info>,
    ctx: &Protection,
    scope: Option<&Path>,
) -> io::Result<Option<Target>> {
    let info = infos
        .get(&pid)
        .ok_or_else(|| io::Error::other("incomplete identity"))?;
    let handle = Pinned::new(pid, info.birth)?;
    let root = match eligible(opts, pid, info, ctx, scope)? {
        Some(r) => r,
        None => return Ok(None),
    };
    let reload = opts.dev
        && info.app == Some("Uvicorn/FastAPI")
        && info.cmd.iter().skip(1).any(|s| s == "--reload");
    let child = if reload {
        let children = reload_children(ctx, pid, info, infos);
        let &[child] = children.as_slice() else {
            return Err(io::Error::other("ambiguous reload worker"));
        };
        Some(child)
    } else {
        None
    };
    let fresh = metadata(pid, child.or(info.parent));
    same_identity(info, fresh.get(&pid))?;
    let worker = if let Some(child) = child {
        let data = infos
            .get(&child)
            .ok_or_else(|| io::Error::other("missing reload worker"))?;
        same_identity(data, fresh.get(&child))?;
        let handle = Pinned::new(child, data.birth)?;
        if data.app != Some("Uvicorn/FastAPI")
            || data.parent != Some(pid)
            || !recognition::worker(&data.cmd, pid)
            || data.birth < info.birth
            || eligible(opts, child, data, ctx, scope)?.as_ref() != Some(&root)
        {
            return Err(io::Error::other("could not verify reload worker"));
        }
        Some(Owner {
            pid: child,
            handle,
            info: data.clone(),
        })
    } else {
        None
    };
    recheck_sockets(opts, &rows, worker.as_ref())?;
    Ok(Some(Target {
        owner: Owner {
            pid,
            info: info.clone(),
            handle,
        },
        worker,
        root,
        rows,
    }))
}
fn recheck(
    opts: &Options,
    target: &Target,
    scope: Option<&Path>,
    with_worker: bool,
) -> io::Result<()> {
    let owner = &target.owner;
    let worker = target.worker.as_ref().filter(|_| with_worker);
    let caller_pid = std::process::id();
    let pids = [
        Some(owner.pid),
        worker.map(|w| w.pid).or(owner.info.parent),
        Some(caller_pid),
    ]
    .into_iter()
    .flatten()
    .map(Pid::from_u32);
    #[cfg(unix)]
    let pids = pids.chain(
        target
            .worker
            .as_ref()
            .map(|_| platform::parents())
            .transpose()?
            .into_iter()
            .flatten()
            .filter_map(|(pid, parent)| (parent == owner.pid).then_some(Pid::from_u32(pid))),
    );
    let pids: Vec<_> = pids.collect::<BTreeSet<_>>().into_iter().collect();
    let mut infos = inspect::processes(Some(&pids), true);
    let caller = infos
        .remove(&caller_pid)
        .ok_or_else(|| io::Error::other("missing caller identity"))?;
    let ctx = Protection::with_caller(caller)?;
    for proc in std::iter::once(owner).chain(worker) {
        proc.handle.check()?;
        same_identity(&proc.info, infos.get(&proc.pid))?;
        if eligible(opts, proc.pid, &proc.info, &ctx, scope)?.as_ref() != Some(&target.root) {
            return Err(io::Error::other("project changed"));
        }
    }
    if target.worker.is_some()
        && reload_children(&ctx, owner.pid, &owner.info, &infos)
            != worker.iter().map(|p| p.pid).collect::<Vec<_>>()
    {
        return Err(io::Error::other("reload worker changed"));
    }
    recheck_sockets(opts, &target.rows, worker)
}

#[cfg(unix)]
fn group_reload_owners(owners: &mut BTreeMap<u32, Vec<Endpoint>>, infos: &BTreeMap<u32, Info>) {
    let duplicates: Vec<_> = owners
        .iter()
        .filter_map(|(&pid, rows)| {
            let info = infos.get(&pid)?;
            let parent = info.parent?;
            let parent_rows = owners.get(&parent)?;
            if info.app == Some("Uvicorn/FastAPI")
                && recognition::worker(&info.cmd, parent)
                && rows
                    .iter()
                    .all(|row| shares_listener(row, parent, parent_rows))
            {
                Some(pid)
            } else {
                None
            }
        })
        .collect();
    for pid in duplicates {
        owners.remove(&pid);
    }
}

pub fn run(opts: &Options) -> io::Result<ExitCode> {
    #[cfg(unix)]
    platform::ensure_cleanup_supported()?;
    let scope = (opts.dev && !opts.all)
        .then(|| projects::project(&env::current_dir()?))
        .transpose()?;
    let mut out = io::stdout().lock();
    if opts.dev {
        writeln!(
            out,
            "Dev cleanup scope: {}",
            scope.as_ref().map_or_else(
                || format!("all projects in your {}", platform::SESSION_LABEL),
                |p| display::safe(&p.display().to_string())
            )
        )?;
    }
    let snapshot = inspect::snapshot(opts)?;
    if opts.detail || opts.tree {
        display::show(opts, &snapshot, None, &mut out)?;
    }
    let (rows, infos) = snapshot;
    if rows.is_empty() {
        writeln!(out, "No eligible processes.")?;
        return Ok(ExitCode::SUCCESS);
    }
    let mut owners = BTreeMap::<_, Vec<_>>::new();
    for e in rows {
        owners.entry(e.pid).or_default().push(e);
    }
    #[cfg(unix)]
    if opts.dev {
        group_reload_owners(&mut owners, &infos);
    }
    let mut failed = false;
    let mut targets = Vec::new();
    let caller = infos
        .get(&std::process::id())
        .ok_or_else(|| io::Error::other("missing caller identity"))?;
    let ctx = Protection::with_caller(caller.clone())?;
    for (pid, rows) in owners {
        #[cfg(unix)]
        if opts.dev
            && infos.get(&pid).is_some_and(|info| {
                info.app == Some("Uvicorn/FastAPI")
                    && info
                        .parent
                        .is_some_and(|parent| recognition::worker(&info.cmd, parent))
            })
        {
            writeln!(
                out,
                "Skipped PID {pid}: reload worker requires its verified supervisor"
            )?;
            failed = true;
            continue;
        }
        if opts.dev && infos.get(&pid).and_then(|i| i.app).is_none() && opts.ports.is_empty() {
            continue;
        }
        match plan(opts, pid, rows, &infos, &ctx, scope.as_deref()) {
            Ok(Some(t)) => targets.push(t),
            Ok(None) => {
                writeln!(out, "Skipped PID {pid}: another project")?;
                failed |= !opts.ports.is_empty();
            }
            Err(err) => {
                writeln!(
                    out,
                    "Skipped PID {pid}: {}",
                    display::safe(&err.to_string())
                )?;
                failed = true;
            }
        }
    }
    if targets.is_empty() {
        writeln!(out, "No eligible processes.")?;
        return Ok(ExitCode::from(failed as u8));
    }
    writeln!(
        out,
        "Processes selected for termination (all connections of each process will close):"
    )?;
    for t in &targets {
        let ports = t
            .rows
            .iter()
            .map(|e| format!("{}/{}", e.port, e.proto))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(
            out,
            "  {} ({})  {ports}  {}  {}",
            display::safe(&t.owner.info.stem),
            t.owner.pid,
            t.owner.info.kind,
            display::safe(&t.root.display().to_string())
        )?;
        if let Some(w) = &t.worker {
            writeln!(
                out,
                "    Uvicorn reload worker ({}) sharing the server socket",
                w.pid
            )?;
        }
    }
    if opts.dry_run {
        writeln!(out, "Dry run complete.")?;
        return Ok(ExitCode::from(failed as u8));
    }
    if !opts.force {
        if !platform::interactive_input() {
            return Err(io::Error::other(
                "confirmation requires a terminal; use --dry-run or explicitly add -f",
            ));
        }
        write!(out, "Stop these processes? [y/N] ")?;
        out.flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            writeln!(out, "Cancelled.")?;
            return Ok(ExitCode::SUCCESS);
        }
    }
    let mut checked = BTreeSet::new();
    for t in targets {
        let result = (|| -> io::Result<()> {
            recheck(opts, &t, scope.as_deref(), true)?;
            checked.extend(t.rows.iter().map(|e| (e.port, e.proto)));
            if let Some(w) = &t.worker {
                w.handle.stop()?;
                recheck(opts, &t, scope.as_deref(), false)?;
            }
            t.owner.handle.stop()?;
            writeln!(
                out,
                "Stopped {} ({}).",
                display::safe(&t.owner.info.stem),
                t.owner.pid
            )
        })();
        if let Err(err) = result {
            failed = true;
            writeln!(
                out,
                "Could not stop PID {}: {}",
                t.owner.pid,
                display::safe(&err.to_string())
            )?;
        }
    }
    if !checked.is_empty() {
        std::thread::sleep(Duration::from_millis(700));
        let latest = inspect::endpoints(&Options::default())?;
        for (port, proto) in checked {
            let pids: BTreeSet<_> = latest
                .iter()
                .filter(|e| e.port == port && e.proto == proto && e.pid != 0)
                .map(|e| e.pid)
                .collect();
            if !pids.is_empty() {
                failed = true;
                writeln!(out, "{port}/{proto}: still owned by PID(s) {pids:?}")?;
            } else if free::bindable(port, proto == "TCP", proto == "UDP")? {
                writeln!(out, "{port}/{proto}: available")?;
            } else {
                failed = true;
                writeln!(out, "{port}/{proto}: still unavailable for exclusive bind")?;
            }
        }
    }
    Ok(ExitCode::from(failed as u8))
}
#[cfg(test)]
mod tests {
    use super::*;

    fn listener() -> Endpoint {
        Endpoint {
            port: 8000,
            proto: "TCP",
            pid: 31,
            state: "Listen".into(),
            local: "127.0.0.1".into(),
            remote: String::new(),
            remote_port: 0,
            #[cfg(unix)]
            socket: 1,
        }
    }

    #[cfg(windows)]
    #[test]
    fn force_preserves_identity_and_system_protections() {
        let opts = Options {
            dev: true,
            all: true,
            kill: true,
            force: true,
            ..Options::default()
        };
        let info = Info {
            session: Some(1),
            user: Some("S-1-5-21-101".parse().unwrap()),
            exe: Some(env::current_exe().unwrap()),
            cwd: Some(env::current_dir().unwrap()),
            birth: Some(10),
            created: 1,
            stem: "python".into(),
            cmd: vec!["python".into(), "app.py".into()],
            app: Some("Python app"),
            ..Info::default()
        };
        let mut ctx = Protection {
            caller: info.clone(),
            ancestors: BTreeSet::new(),
            services: BTreeSet::new(),
            parents: BTreeMap::new(),
        };
        assert!(eligible(&opts, 31, &info, &ctx, None).unwrap().is_some());
        for changed in [
            Info {
                session: Some(0),
                ..info.clone()
            },
            Info {
                session: Some(2),
                ..info.clone()
            },
            Info {
                user: Some("S-1-5-21-102".parse().unwrap()),
                ..info.clone()
            },
            Info {
                exe: None,
                ..info.clone()
            },
            Info {
                stem: "postgres".into(),
                ..info.clone()
            },
        ] {
            assert!(eligible(&opts, 31, &changed, &ctx, None).is_err());
        }
        ctx.ancestors.insert(31);
        assert!(eligible(&opts, 31, &info, &ctx, None).is_err());
        ctx.ancestors.clear();
        ctx.services.insert(31);
        assert!(eligible(&opts, 31, &info, &ctx, None).is_err());
    }
    #[test]
    fn revalidation_rejects_pid_reuse_and_endpoint_handoff() {
        let old = Info {
            birth: Some(10),
            cmd: vec!["python".into(), "app.py".into()],
            ..Info::default()
        };
        let reused = Info {
            birth: Some(11),
            ..old.clone()
        };
        let changed_command = Info {
            cmd: vec!["python".into(), "other.py".into()],
            ..old.clone()
        };
        assert!(same_identity(&old, Some(&old)).is_ok());
        for now in [None, Some(&reused), Some(&changed_command)] {
            assert!(same_identity(&old, now).is_err());
        }
        let missing_birth = Info { birth: None, ..old };
        assert!(same_identity(&missing_birth, Some(&missing_birth)).is_err());
        let row = listener();
        assert!(
            owns(
                std::slice::from_ref(&row),
                &[Endpoint {
                    pid: 32,
                    ..row.clone()
                }]
            )
            .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn revalidation_rejects_a_rebound_socket_with_the_same_owner_and_address() {
        let row = listener();
        let selected = std::slice::from_ref(&row);
        assert!(owns(selected, selected).is_ok());
        let rebound = Endpoint {
            socket: 2,
            ..row.clone()
        };
        assert!(owns(selected, &[rebound]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn reload_worker_grouping_requires_a_shared_listener_for_every_selected_row() {
        let parent = listener();
        let worker = Endpoint {
            pid: 32,
            ..parent.clone()
        };
        let infos = BTreeMap::from([(
            worker.pid,
            Info {
                parent: Some(parent.pid),
                app: Some("Uvicorn/FastAPI"),
                cmd: [
                    "python",
                    "-c",
                    "from multiprocessing.spawn import spawn_main; spawn_main(tracker_fd=3, pipe_handle=52)",
                    "--multiprocessing-fork",
                ].map(String::from).to_vec(),
                ..Info::default()
            },
        )]);
        let independent = Endpoint {
            socket: 2,
            ..worker.clone()
        };
        let with_unknown_socket = Endpoint {
            socket: 0,
            ..worker.clone()
        };
        for (rows, grouped) in [
            (vec![worker.clone()], true),
            (vec![worker.clone(), independent], false),
            (vec![with_unknown_socket], false),
        ] {
            let mut owners =
                BTreeMap::from([(parent.pid, vec![parent.clone()]), (worker.pid, rows)]);
            group_reload_owners(&mut owners, &infos);
            assert!(owners.contains_key(&parent.pid));
            assert_eq!(owners.contains_key(&worker.pid), !grouped);
        }
    }
}
