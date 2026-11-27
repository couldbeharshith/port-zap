import os
import re
from pathlib import Path

MARKERS = (
    ".git",
    "package.json",
    "pyproject.toml",
    "setup.py",
    "setup.cfg",
    "requirements.txt",
    "manage.py",
    "deno.json",
    "Cargo.toml",
    "go.mod",
)


def local_path(path):
    # Never probe a UNC/device path taken from another process's command line.
    path = Path(path)
    if not path.is_absolute() or not re.fullmatch(r"[A-Za-z]:", path.drive):
        raise ValueError("unverified or non-local path")
    return path


def project(path):
    path = local_path(path).resolve(strict=True)
    for folder in (path, *path.parents):
        if folder == Path.home() or folder == folder.parent:
            break
        if any((folder / marker).exists() for marker in MARKERS):
            return folder
    return path


def in_scope(root, scope):
    if root == scope:
        return True
    if not root.is_relative_to(scope) or not (scope / ".git").exists():
        return False
    return git_root(root) == scope


def git_root(directory):
    return next(
        (folder for folder in (directory, *directory.parents) if (folder / ".git").exists()),
        None,
    )


def app_project(info):
    root = project(info["cwd"])
    if (
        root == root.parent
        or root == Path.home()
        or any(
            root.is_relative_to(Path(os.environ[key]).resolve())
            for key in (
                "SystemRoot",
                "ProgramFiles",
                "ProgramFiles(x86)",
                "ProgramData",
                "LOCALAPPDATA",
                "APPDATA",
            )
            if os.environ.get(key)
        )
    ):
        raise ValueError("working directory is a shared system, profile, or application directory")
    # A launcher run in A can explicitly serve B. Reject cross-project path
    # arguments, including framework directory overrides and absolute entries.
    argv = info["cmdline"][1:]
    checkout = git_root(root)
    path_flags = {"--app-dir", "--directory", "--root", "--cwd", "--chdir", "--reload-dir"}
    for i, arg in enumerate(argv):
        option, equal, value = arg.partition("=")
        if option in path_flags:
            if not equal and i + 1 >= len(argv):
                raise ValueError("incomplete server directory argument")
            raw = value if equal else argv[i + 1]
        elif arg.startswith("-") or ":" in arg and not os.path.splitdrive(arg)[0]:
            continue
        else:
            raw = arg
        if not raw or "\0" in raw:
            continue
        path = local_path(Path(info["cwd"], raw))
        if option in path_flags or path.exists():
            real = path.resolve(strict=True)
            if not real.is_relative_to(root):
                raise ValueError("server command references a path outside its project")
            directory = real if real.is_dir() else real.parent
            if git_root(directory) != checkout or (real.is_dir() and project(real) != root):
                raise ValueError("server command references another project")
    return root
