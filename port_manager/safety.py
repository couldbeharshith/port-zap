import os
from pathlib import Path

import psutil

from .processes import SHARED_NAMES
from .projects import app_project, in_scope, local_path

PROTECTED = {
    "idle",
    "system",
    "registry",
    "smss",
    "csrss",
    "wininit",
    "winlogon",
    "services",
    "lsass",
    "lsaiso",
    "svchost",
    "fontdrvhost",
    "dwm",
    "audiodg",
    "msmpeng",
    "securityhealthservice",
    "sgrmbroker",
    "sihost",
    "explorer",
    "cmd",
    "conhost",
    "openconsole",
    "windowsterminal",
    "pwsh",
    "powershell",
    "powershell_ise",
    "bash",
    "wsl",
    "wslhost",
    "wslrelay",
    "vmmem",
    "vmmemwsl",
    "vmcompute",
    "vmwp",
    "code",
    "cursor",
    "devenv",
    "rider64",
    "idea64",
    "pycharm64",
    "codex",
    "chatgpt",
    "chrome",
    "msedge",
    "firefox",
    "brave",
    "opera",
    "msedgewebview2",
    "ssh",
    "sshd",
    "ssh-agent",
    "tailscaled",
    "onedrive",
    "dllhost",
    "rundll32",
    "taskhostw",
    "runtimebroker",
} | {"secure system", "memory compression", "docker desktop"}


class OutsideProject(ValueError):
    """The server belongs to a different project."""


def session_protection(windows):
    current = psutil.Process()
    return (
        windows.session(current.pid),
        current.username().casefold(),
        {current.pid, *(p.pid for p in current.parents())},
        windows.services(),
    )


def eligible(options, windows, handle, pid, info, protected, scope):
    windows.check_live(handle)
    session, user, ancestors, services = protected
    if pid <= 4 or pid in ancestors or pid in services:
        raise ValueError("system, service, or calling process")
    if not session or windows.session(pid) != session:
        raise ValueError("service or another Windows session")
    if not all(
        info.get(field) for field in ("exe", "stem", "cwd", "username", "create_time", "cmdline")
    ):
        raise ValueError("incomplete process identity")
    if info["username"].casefold() != user:
        raise ValueError("another user")
    name = info["stem"]
    exe = local_path(info["exe"]).resolve(strict=True)
    if (
        name in PROTECTED
        or name in SHARED_NAMES
        or name.startswith("com.docker.")
        or exe.is_relative_to(Path(os.environ["SystemRoot"]).resolve())
        or any(
            p.casefold()
            in {
                "windowsapps",
                "microsoft vs code",
                "docker",
                "microsoft edge",
                "google chrome",
                "jetbrains",
                ".vscode",
                ".cursor",
            }
            for p in exe.parts
        )
    ):
        raise ValueError("protected system, desktop, or shared-service process")
    if options.dev:
        if not info.get("app"):
            raise ValueError("unrecognized app-server command")
        root = app_project(info)
        if not options.all and not in_scope(root, scope):
            raise OutsideProject(f"another project ({root})")
        return root
    exact_name = options.process and not any(c in options.process for c in "*?[")
    if not (options.ports or exact_name or info.get("app")):
        raise ValueError("for this process specify an individual port or exact process name")
    return Path(info["cwd"])
