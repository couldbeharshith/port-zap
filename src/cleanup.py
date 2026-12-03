import time
from collections import defaultdict
from contextlib import ExitStack
from dataclasses import dataclass
from pathlib import Path

import psutil

from .display import emit, show
from .ports import Endpoint, bindable, endpoints
from .processes import inspect_process, spawn_worker
from .projects import project
from .safety import OutsideProject, eligible, session_protection


@dataclass
class PinnedProcess:
    pid: int
    handle: int
    info: dict


@dataclass
class Target(PinnedProcess):
    root: Path
    rows: set[Endpoint]
    worker: PinnedProcess | None = None


def identity(info):
    return tuple(
        info.get(k) for k in ("create_time", "stem", "exe", "username", "cmdline", "cwd", "app")
    )


def reload_worker(options, windows, target, handles, protected, scope):
    info = target.info
    if not options.dev or info["app"] != "Uvicorn/FastAPI" or "--reload" not in info["cmdline"][1:]:
        return None
    children = psutil.Process(target.pid).children()
    if len(children) != 1:
        raise ValueError("reload worker is ambiguous; use Ctrl+C in the server terminal")
    child = children[0]
    handle = handles.enter_context(windows.pinned(child.pid))
    data = inspect_process(child.pid)
    if (
        not data
        or data["app"] != "Uvicorn/FastAPI"
        or data["ppid"] != target.pid
        or not spawn_worker(data["cmdline"], target.pid)
        or data["create_time"] < info["create_time"]
        or eligible(options, windows, handle, child.pid, data, protected, scope) != target.root
    ):
        raise ValueError("could not verify the reload worker; use Ctrl+C in the server terminal")
    return PinnedProcess(child.pid, handle, data)


def recheck(options, windows, target, scope):
    now = inspect_process(target.pid)
    if identity(now) != identity(target.info):
        raise ValueError("identity or server command changed")
    if (
        eligible(
            options, windows, target.handle, target.pid, now, session_protection(windows), scope
        )
        != target.root
    ):
        raise ValueError("project changed")
    if not target.rows.intersection(endpoints()):
        raise ValueError("no longer owns a selected endpoint")


def stop(windows, process):
    windows.check_live(process.handle)
    windows.check(windows.terminate(process.handle, 1))
    if windows.wait(process.handle, 3000) != 0:
        raise ValueError(f"termination of PID {process.pid} has not been confirmed")
    emit(f"Stopped {process.info['stem']} ({process.pid}).")


def verify(checked):
    if not checked:
        return True
    time.sleep(0.7)  # allow common reloaders to reopen the listener
    latest = endpoints()
    ok = True
    for port, proto in sorted(checked):
        matches = [e for e in latest if (e.port, e.proto) == (port, proto)]
        owners = sorted({e.pid for e in matches if e.pid})
        if owners:
            status = "Windows still reports PID(s) " + ", ".join(map(str, owners))
        elif bindable(port, [proto]):
            emit(f"{port}/{proto}: available")
            continue
        else:
            status = "still unavailable for exclusive bind"
        emit(f"{port}/{proto}: {status}")
        ok = False
    return ok


def plan_targets(options, windows, rows, infos, scope, handles):
    if not rows:
        return [], False
    by_pid = defaultdict(set)
    for endpoint in rows:
        by_pid[endpoint.pid].add(endpoint)
    protected = session_protection(windows)
    targets = []
    failed = False
    for pid, owned in by_pid.items():
        info = infos[pid]
        # These are inspection matches, outside the requested dev kill set.
        if options.dev and not info.get("app"):
            if options.ports:
                emit(f"Skipped PID {pid}: no verified app-server command")
                failed = True
            continue
        try:
            if pid <= 4:
                raise ValueError("system or unowned endpoint")
            handle = handles.enter_context(windows.pinned(pid))
            now = inspect_process(pid)
            if not now or identity(info) != identity(now):
                raise ValueError("owner changed during inspection")
            root = eligible(options, windows, handle, pid, now, protected, scope)
            target = Target(pid, handle, now, root, owned)
            target.worker = reload_worker(options, windows, target, handles, protected, scope)
            targets.append(target)
        except (ValueError, OSError, RuntimeError, psutil.Error) as exc:
            emit(f"Skipped {info.get('stem', 'unknown')} ({pid}): {exc}")
            if not isinstance(exc, OutsideProject) or options.ports:
                failed = True
    return targets, failed


def show_targets(targets):
    emit("Processes selected for termination (all connections of each process will close):")
    for target in targets:
        ports = ", ".join(sorted({f"{e.port}/{e.proto}" for e in target.rows}))
        emit(
            f"  {target.info['stem']} ({target.pid})  {ports}  {target.info['kind']}  {target.root}"
        )
        if target.worker:
            emit(f"    Uvicorn reload worker ({target.worker.pid}) sharing the server socket")


def confirmed(windows):
    if not windows.interactive_input():
        raise ValueError("confirmation requires a terminal; use --dry-run or explicitly add -f")
    try:
        return input("Stop these processes? [y/N] ").strip().casefold() in {"y", "yes"}
    except EOFError:
        return False


def stop_target(options, windows, target, scope, checked):
    recheck(options, windows, target, scope)
    if target.worker:
        # Validate the very same child after confirmation. Stop the
        # worker while the live supervisor relationship is provable.
        with ExitStack() as temporary:
            live = reload_worker(
                options, windows, target, temporary, session_protection(windows), scope
            )
            if (
                not live
                or live.pid != target.worker.pid
                or identity(live.info) != identity(target.worker.info)
            ):
                raise ValueError("reload worker changed")
            checked.update((e.port, e.proto) for e in target.rows)
            stop(windows, target.worker)
        if psutil.Process(target.pid).children():
            raise ValueError("supervisor started another worker; preview again")
        recheck(options, windows, target, scope)
    checked.update((e.port, e.proto) for e in target.rows)
    stop(windows, target)


def cleanup(options, windows, rows, infos):
    scope = project(Path.cwd()) if options.dev and not options.all else None
    if options.dev:
        emit(f"Dev cleanup scope: {scope or 'all projects in your Windows session'}")
    if options.detail or options.tree:
        show(options, windows, rows, infos, None)
    checked = set()
    with ExitStack() as handles:
        targets, failed = plan_targets(options, windows, rows, infos, scope, handles)
        if not targets:
            emit("No eligible processes.")
            return int(failed)
        show_targets(targets)
        if options.dry_run:
            emit("Dry run complete.")
            return int(failed)
        if not options.force and not confirmed(windows):
            emit("Cancelled.")
            return 0
        for target in targets:
            try:
                stop_target(options, windows, target, scope, checked)
            except (OSError, ValueError, RuntimeError, psutil.Error) as exc:
                emit(f"Could not stop PID {target.pid}: {exc}")
                failed = True
    available = verify(checked)
    return int(failed or not available)
