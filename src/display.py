import json
import subprocess
import sys
import time
from datetime import datetime

import psutil


def emit(text=""):
    # Process metadata may contain terminal escapes, bidi overrides or newlines.
    print("".join(c if c.isprintable() else ascii(c)[1:-1] for c in str(text)), flush=True)


def row_dict(endpoint, info, detail, windows):
    row = {
        "Port": endpoint.port,
        "Protocol": endpoint.proto,
        "PID": endpoint.pid,
        "Process": info.get("stem") or ("-" if endpoint.pid == 0 else "<unknown>"),
        "State": endpoint.state,
        "Kind": info.get("kind", ""),
    }
    if detail:
        try:
            session = windows.session(endpoint.pid)
        except OSError:
            session = None
        cmd = info.get("cmdline")
        created = info.get("create_time")
        row.update(
            LocalAddress=endpoint.local,
            RemoteAddress=endpoint.remote,
            RemotePort=endpoint.remote_port if endpoint.proto == "TCP" else None,
            Path=info.get("exe"),
            CommandLine=subprocess.list2cmdline(cmd) if cmd else None,
            ParentPID=info.get("ppid"),
            Created=timestamp(created) if created else None,
            SessionId=session,
            WorkingDirectory=info.get("cwd"),
        )
    return row


def timestamp(value=None):
    return datetime.fromtimestamp(time.time() if value is None else value).astimezone().isoformat()


def process_tree(pid, info):
    related = []
    try:
        root = psutil.Process(pid)
        if root.create_time() != info.get("create_time"):
            raise ValueError("owner exited or changed")
        seen = {pid}

        def add(proc, relation, depth):
            seen.add(proc.pid)
            data = proc.as_dict(["name", "cmdline"])
            related.append(
                {
                    "Relation": relation,
                    "Depth": depth,
                    "PID": proc.pid,
                    "Process": data["name"],
                    "CommandLine": subprocess.list2cmdline(data["cmdline"] or []),
                }
            )

        for depth, proc in enumerate(root.parents()[:32], 1):
            add(proc, "Parent", depth)
        level = [root]
        for depth in range(1, 33):
            children = []
            for proc in level:
                for child in proc.children():
                    if child.pid not in seen:
                        add(child, "Child", depth)
                        children.append(child)
            if not children:
                break
            level = children
    except (psutil.Error, ValueError) as exc:
        return {"PID": pid, "Process": info.get("name"), "Related": related, "Error": str(exc)}
    return {"PID": pid, "Process": info.get("name"), "Related": related}


def show(options, windows, rows, infos, previous):
    groups = {
        endpoint.group(): row_dict(endpoint, infos[endpoint.pid], False, windows)
        for endpoint in rows
    }
    opened = [
        item for k, item in groups.items() if previous is not None and previous.get(k) != item
    ]
    closed = [item for k, item in (previous or {}).items() if groups.get(k) != item]
    output = (
        [row_dict(endpoint, infos[endpoint.pid], True, windows) for endpoint in rows]
        if options.detail
        else list(groups.values())
    )
    trees = (
        [process_tree(pid, infos[pid]) for pid in sorted({e.pid for e in rows if e.pid})]
        if options.tree
        else []
    )
    if options.json:
        if options.watch or options.tree:
            result = {"Timestamp": timestamp(), "Ports": output}
            if options.watch:
                result.update(Opened=opened, Closed=closed)
            if options.tree:
                result["Trees"] = trees
        else:
            result = output
        print(json.dumps(result), flush=True)
    else:
        if options.watch:
            if sys.stdout.isatty():
                print("\x1b[2J\x1b[H", end="")
            emit(f"{timestamp()} | refresh {options.interval}s | Ctrl+C to stop")
        if groups:
            emit(" PORT  PROTO      PID  PROCESS                   STATE          TYPE")
        for row in groups.values():
            emit(
                "{Port:5}  {Protocol:5}  {PID:7}  {Process:24.24}  {State:13}  {Kind}".format(**row)
            )
        if not groups:
            emit("No matching endpoints.")
        if options.watch:
            for word, changes in [("Opened", opened), ("Closed", closed)]:
                for item in changes:
                    emit(word + " {Port}/{Protocol} PID {PID} ({Process}) [{State}]".format(**item))
        emit(
            f"{len({e.port for e in rows})} ports | {len(groups)} endpoint groups | "
            f"{len({e.pid for e in rows if e.pid})} processes"
        )
        if options.detail:
            for row in output:
                emit()
                for key, value in row.items():
                    emit(f"{key}: {value}")
        for tree in trees:
            emit(f"Tree for {tree['Process']} ({tree['PID']})")
            for item in tree["Related"]:
                emit("  " * item["Depth"] + "{Relation}: {Process} ({PID})".format(**item))
            if "Error" in tree:
                emit(tree["Error"])
    return groups
