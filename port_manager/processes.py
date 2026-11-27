import re
from pathlib import Path

import psutil

from .projects import app_project, local_path, project

SHARED = {
    "PostgreSQL": "postgres postmaster",
    "Redis": "redis-server redis memurai",
    "MongoDB": "mongo mongod mongos",
    "MySQL": "mysqld mariadbd",
    "Docker": "docker dockerd docker-proxy vpnkit",
    "Web server": "nginx httpd caddy traefik",
    "Dev service": "prometheus grafana-server grafana qdrant influxd mailpit minio",
}


SHARED_NAMES = {name: label for label, names in SHARED.items() for name in names.split()}


PYTHON = re.compile(r"(?:python(?:\d+(?:\.\d+)*)?w?|py)\Z")


NODE = {"node", "nodejs"}


APP_STEMS = {"app", "server", "main", "index"}


PY_FLAGS = {"-u", "-B", "-O", "-OO", "-I", "-E", "-s"}


def app_kind(name, argv, cwd):
    """Match executable entry points and subcommands, never arbitrary command-line substrings."""
    if not argv or not cwd:
        return ""
    args = argv[1:]
    module = ""
    entry = ""
    if name in NODE or PYTHON.fullmatch(name):
        safe_flags = (
            PY_FLAGS
            if name not in NODE
            else {"--enable-source-maps", "--watch", "--no-warnings", "--inspect", "--inspect-brk"}
        )
        while args and args[0] in safe_flags:
            args = args[1:]
        if name not in NODE and len(args) >= 2 and args[0] == "-m":
            module, args = args[1], args[2:]
        elif args and not args[0].startswith("-"):
            entry, args = args[0], args[1:]
        else:
            return ""
    elif name in {"uvicorn", "fastapi", "flask", "django-admin", "hypercorn", "gunicorn"}:
        module = name
    else:
        return ""

    if module == "uvicorn" and any(re.fullmatch(r"[\w.]+:[\w.]+", options) for options in args):
        return "Uvicorn/FastAPI"
    if module == "fastapi" and args[:1] in (["dev"], ["run"]):
        return "Uvicorn/FastAPI"
    if module == "flask" and "run" in args:
        return "Flask"
    if module in {"django", "django-admin"} and args[:1] == ["runserver"]:
        return "Django"
    if module == "http.server":
        return "Python HTTP server"
    if module in {"hypercorn", "gunicorn"} and any(":" in options for options in args):
        return module.title()
    if not entry:
        return ""
    path = local_path(local_path(cwd) / entry).resolve()
    # A script in another checkout, an editor extension, or a dependency named
    # server.js is insufficient evidence for plain-app cleanup.
    if not path.is_file() or not path.is_relative_to(project(cwd)):
        return ""
    parts = path.as_posix().casefold()
    if name in NODE:
        if parts.endswith("/node_modules/vite/bin/vite.js") and (
            not args or args[0] in {"dev", "serve", "preview"} or args[0].startswith("-")
        ):
            return "Vite"
        if parts.endswith("/node_modules/next/dist/bin/next") and (
            not args or args[0] in {"dev", "start"} or args[0].startswith("-")
        ):
            return "Next.js"
        if parts.endswith("/node_modules/next/dist/server/lib/start-server.js"):
            return "Next.js"
    if any(
        p.casefold() in {"node_modules", "site-packages", ".venv", "venv", ".vscode", "extensions"}
        for p in path.parts
    ) or project(path.parent) != project(cwd):
        return ""
    if name not in NODE and path.name.casefold() == "manage.py" and args[:1] == ["runserver"]:
        return "Django"
    if path.stem.casefold() in APP_STEMS:
        if name in NODE and path.suffix.lower() in {".js", ".cjs", ".mjs", ".ts"}:
            return "Node app"
        if name not in NODE and path.suffix.lower() == ".py":
            return "Python app"
    return ""


def spawn_worker(argv, parent_pid):
    args = (argv or [])[1:]
    while args and args[0] in PY_FLAGS:
        args = args[1:]
    return (
        len(args) == 3
        and args[0] == "-c"
        and args[2] == "--multiprocessing-fork"
        and re.fullmatch(
            r"from multiprocessing\.spawn import spawn_main; "
            rf"spawn_main\(parent_pid={int(parent_pid or 0)}, pipe_handle=\d+\)",
            args[1],
        )
        is not None
    )


def inspect_process(pid):
    if pid <= 0:
        return {}
    try:
        proc = psutil.Process(pid)
        info = proc.as_dict(["name", "exe", "cwd", "cmdline", "ppid", "create_time", "username"])
        if not proc.is_running():
            return {}
    except psutil.Error:
        return {}
    name = (info["name"] or "").casefold().removesuffix(".exe")
    info["stem"] = name
    try:
        app = app_kind(name, info["cmdline"], info["cwd"])
        # A Windows Uvicorn reload worker has a multiprocessing bootstrap as its
        # entry point. Require a verified launcher in the same working directory.
        if not app and PYTHON.fullmatch(name) and spawn_worker(info["cmdline"], info["ppid"]):
            parent = proc.parent()
            if parent and Path(parent.cwd()).resolve(strict=True) == Path(info["cwd"]).resolve(
                strict=True
            ):
                parent_cmd = parent.cmdline()
                parent_cwd = parent.cwd()
                if app_kind(
                    Path(parent.name()).stem.casefold(), parent_cmd, parent_cwd
                ) == "Uvicorn/FastAPI" and app_project(
                    {"cmdline": parent_cmd, "cwd": parent_cwd}
                ) == project(info["cwd"]):
                    app = "Uvicorn/FastAPI"
    except (OSError, ValueError, RuntimeError, TypeError, psutil.Error):
        app = ""
    label = SHARED_NAMES.get(name, "")
    if name.startswith("com.docker."):
        label = "Docker"
    elif name in NODE:
        label = "Node.js"
    elif PYTHON.fullmatch(name):
        label = "Python"
    elif name in {
        "uv",
        "uvx",
        "uvicorn",
        "fastapi",
        "flask",
        "django-admin",
        "gunicorn",
        "hypercorn",
    }:
        label = "Python runtime"
    elif name in {"bun", "deno"}:
        label = "JS runtime"
    elif name in {"dotnet", "iisexpress", "php", "ruby", "cargo", "go"}:
        label = "Dev runtime"
    elif name in {"java", "javaw"} and re.search(
        "kafka|spring-boot|gradle|maven|elasticsearch",
        " ".join(info["cmdline"] or []),
        re.IGNORECASE,
    ):
        label = "Java dev service"
    # Inspection can describe an unverified launcher without authorizing bulk termination.
    if not app and label in {"Python", "Python runtime"}:
        launchers = {"uvicorn", "uvicorn.exe", "fastapi", "fastapi.exe"}
        if name in launchers or any(
            Path(arg).name.casefold() in launchers for arg in (info["cmdline"] or [])[1:]
        ):
            label = "Uvicorn/FastAPI"
    info.update(app=app, kind=app or label)
    return info
