"""Measure warm end-to-end Windows CLI latency on disposable loopback fixtures."""

import argparse
import json
import math
import os
import shutil
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import ExitStack, contextmanager
from pathlib import Path

import psutil

ROOT = Path(__file__).resolve().parents[1]
SERVER = """import socket
import time

with socket.socket() as listener:
    listener.bind(("127.0.0.1", 0))
    listener.listen(128)
    print(listener.getsockname()[1], flush=True)
    time.sleep(1800)
"""


@contextmanager
def fixture(directory, entry="app.py", reload=False):
    python = getattr(sys, "_base_executable", sys.executable)
    if reload:
        args = [
            "-m",
            "uvicorn",
            "fixture:api",
            "--host",
            "127.0.0.1",
            "--port",
            "0",
            "--reload",
            "--lifespan",
            "off",
        ]
    else:
        args = [entry]
    with subprocess.Popen(
        [python, *args],
        cwd=directory,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
    ) as server:
        family = psutil.Process(server.pid)
        children = []
        try:
            if reload:
                deadline = time.monotonic() + 15
                while time.monotonic() < deadline and server.poll() is None:
                    listeners = [
                        c.laddr.port for c in family.net_connections("tcp") if c.status == "LISTEN"
                    ]
                    if listeners and family.children():
                        try:
                            with socket.create_connection(("127.0.0.1", listeners[0]), timeout=0.2):
                                break
                        except OSError:
                            pass
                    time.sleep(0.05)
                else:
                    raise RuntimeError("Uvicorn fixture failed to start")
                port = listeners[0]
                children = family.children(recursive=True)
            else:
                port = int(server.stdout.readline())
            yield str(port), server.pid
        finally:
            if server.poll() is None:
                if reload:
                    children.extend(family.children(recursive=True))
                server.terminate()
            for child in set(children):
                try:
                    child.kill()
                except psutil.NoSuchProcess:
                    pass
            if children:
                psutil.wait_procs(children, timeout=3)


def invoke(command, directory, args, code=0):
    start = time.perf_counter_ns()
    result = subprocess.run(
        [*command, *args],
        cwd=directory,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=30,
        check=False,
    )
    ms = (time.perf_counter_ns() - start) / 1e6
    if result.returncode not in (code if isinstance(code, tuple) else (code,)):
        raise RuntimeError(
            f"{args}: {result.returncode}, {result.stdout[-500:]}, {result.stderr[-500:]}"
        )
    return ms, result.stdout


def watch(command, directory, port, pid, as_json):
    args = [port, "-l", "-w"] + (["-json"] if as_json else [])
    start = time.perf_counter_ns()
    with subprocess.Popen(
        [*command, *args],
        cwd=directory,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        stdin=subprocess.DEVNULL,
    ) as process:
        timer = threading.Timer(15, process.kill)
        timer.start()
        frames = []
        try:
            while len(frames) < 3:
                line = process.stdout.readline()
                if not line:
                    raise RuntimeError("watch ended before the third frame")
                if as_json:
                    assert json.loads(line)["Ports"][0]["PID"] == pid
                elif b"endpoint groups" not in line:
                    continue
                frames.append(time.perf_counter_ns())
        finally:
            timer.cancel()
            process.kill()
    return [(frames[0] - start) / 1e6, (frames[-1] - frames[0]) / 2e6]


def compare(directory, commands, trials, report, only):
    def measure(name, run, metrics=("total",)):
        if only and name not in only:
            return
        timings = [[[] for _ in metrics] for _ in commands]
        for trial in range(trials + 1):
            for index in range(len(commands)) if trial % 2 == 0 else reversed(range(len(commands))):
                values = run(commands[index][1])
                if trial:
                    for samples, value in zip(timings[index], values, strict=True):
                        samples.append(value)
        for i, metric in enumerate(metrics):
            row = {}
            for j, (label, _) in enumerate(commands):
                times = timings[j][i]
                row[label] = {
                    "median": round(statistics.median(times), 2),
                    "p95": round(sorted(times)[math.ceil(0.95 * len(times)) - 1], 2),
                }
            key = name if len(metrics) == 1 else f"{name} {metric}"
            report[key] = row
            print(key, *(f"{k}: {v['median']:.1f} ms" for k, v in row.items()), flush=True)

    with fixture(directory) as (port, pid), socket.socket(type=socket.SOCK_DGRAM) as udp:
        udp.bind(("127.0.0.1", 0))
        udp_port = str(udp.getsockname()[1])
        with socket.create_connection(("127.0.0.1", int(port))) as client:
            client_port = str(client.getsockname()[1])
            cases = [
                ("Help", ["--help"], 0),
                ("Invalid arguments", ["-ki", port], 2),
                ("Default table", [], 0),
                ("All JSON", ["-json"], 0),
                ("Dev inspection", ["-dev"], 0),
                ("TCP", ["-tcp", "-json"], 0),
                ("UDP", [udp_port, "-udp", "-json"], 0),
                ("Listeners", ["-l", "-json"], 0),
                ("Filtered listener", [port, "-l", "-json"], 0),
                ("Established", [client_port, "-e", "-json"], 0),
                (
                    "Combined filters",
                    [port, "-r", f"{port}-{port}", "-p", "py*", "-py", "-node", "-l", "-json"],
                    0,
                ),
                ("No matches", [port, "-p", "pz-no-such-process", "-json"], 0),
                ("Detail", [port, "-d", "-json"], 0),
                ("Tree", [port, "-tree", "-json"], 0),
                ("Detail and tree text", [port, "-d", "-tree"], 0),
                ("Free TCP", [port, "-free", "-tcp", "-json"], 0),
                ("Free UDP", [udp_port, "-free", "-udp", "-json"], 0),
                ("Free TCP and UDP", [port, "-free", "-json"], 0),
                ("Dev preview", [port, "-dev", "--dry-run"], 0),
                ("All-project preview", [port, "-dev", "-a", "--dry-run"], 0),
                ("Exact port preview", [port, "--dry-run"], 0),
                ("Redirected confirmation", [port, "-dev", "-k"], 1),
            ]
            for name, args, code in cases:

                def run(cmd, args=args, code=code, name=name):
                    ms, out = invoke(cmd, directory, args, code)
                    if "-json" in args:
                        data = json.loads(out)
                        if "-free" in args:
                            assert data["Available"] and data["Port"] > int(args[0])
                        elif name == "No matches":
                            assert data == []
                        else:
                            rows = data["Ports"] if "-tree" in args else data
                            expected = {os.getpid()} if name in {"UDP", "Established"} else {pid}
                            assert any(row["PID"] in expected for row in rows)
                    elif "--dry-run" in args:
                        assert f"({pid})".encode() in out
                    return [ms]

                measure(name, run)
            for as_json in [False, True]:
                measure(
                    "Watch JSON" if as_json else "Watch text",
                    lambda cmd, as_json=as_json: watch(cmd, directory, port, pid, as_json),
                    ("first frame", "refresh interval"),
                )
    for name, entry, reload, code in [
        ("Forced dev cleanup", "app.py", False, 0),
        ("Unknown owner refusal", "worker.py", False, 1),
        ("Uvicorn reload cleanup", "fixture.py", True, 0),
    ]:

        def cleanup(cmd, entry=entry, reload=reload, code=code):
            with fixture(directory, entry, reload) as (port, pid):
                ms, out = invoke(cmd, directory, [port, "-dev", "-k", "-f"], code)
                if code:
                    assert psutil.pid_exists(pid)
                else:
                    assert f"{port}/TCP: available".encode() in out and not psutil.pid_exists(pid)
                return [ms]

        measure(name, cleanup)

    def inspect_fixture(
        cmd, *, entry="app.py", flags=(), reload=False, other_project=False, code=0
    ):
        with fixture(directory, entry, reload) as (port, pid):
            cwd = directory / "neighbor" if other_project else directory
            ms, out = invoke(cmd, cwd, [port, *flags], code)
            if "-json" in flags:
                assert any(row["PID"] == pid for row in json.loads(out))
            elif code == 0:
                assert f"({pid})".encode() in out
            else:
                assert b"No eligible processes." in out
            return [ms]

    neighbor = directory / "neighbor"
    neighbor.mkdir()
    (neighbor / "pyproject.toml").touch()
    measure(
        "Other project refusal",
        lambda cmd: inspect_fixture(cmd, flags=("-dev", "--dry-run"), other_project=True, code=1),
    )
    measure(
        "Uvicorn selector",
        lambda cmd: inspect_fixture(cmd, flags=("-uvicorn", "-json"), reload=True),
    )
    measure(
        "Exact process preview",
        lambda cmd: inspect_fixture(
            cmd, entry="worker.py", flags=("-p", "python.exe", "--dry-run")
        ),
    )

    if shutil.which("node"):
        (directory / "server.js").write_text(
            "const server=require('node:net').createServer();\n"
            "server.listen(0,'127.0.0.1',()=>console.log(server.address().port));\n",
            encoding="utf-8",
        )

        def node(cmd):
            with subprocess.Popen(
                ["node", "server.js"], cwd=directory, stdout=subprocess.PIPE, text=True
            ) as server:
                try:
                    port = str(int(server.stdout.readline()))
                    ms, out = invoke(cmd, directory, [port, "-node", "-json"])
                    assert [(row["PID"], row["Kind"]) for row in json.loads(out)] == [
                        (server.pid, "Node app")
                    ]
                    return [ms]
                finally:
                    server.terminate()

        measure("Node selector", node)

    def batch(cmd):
        with fixture(directory) as (a, pa), fixture(directory) as (b, pb):
            ms, out = invoke(cmd, directory, [a, b, "-dev", "-k", "-f"])
            for port, pid in ((a, pa), (b, pb)):
                assert f"{port}/TCP: available".encode() in out and not psutil.pid_exists(pid)
            return [ms]

    measure("Two-server dev cleanup", batch)

    def established(cmd):
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            client = (
                "import socket,time; s=socket.create_connection(('127.0.0.1',"
                f"{listener.getsockname()[1]})); print(s.getsockname()[1],flush=True); time.sleep(90)"
            )
            with subprocess.Popen(
                [sys._base_executable, "-c", client],
                cwd=directory,
                stdout=subprocess.PIPE,
                text=True,
            ) as child:
                try:
                    with listener.accept()[0]:
                        port = str(int(child.stdout.readline()))
                        ms, out = invoke(
                            cmd, directory, [port, "-p", "python*", "-e", "-k", "-f"], (0, 1)
                        )
                        assert child.wait(timeout=3) == 1 and f"({child.pid})".encode() in out
                        return [ms]
                finally:
                    if child.poll() is None:
                        child.kill()

    measure("Established TCP cleanup", established)

    if not only or "Dense UDP free search" in only:
        with ExitStack() as sockets:
            base = 0
            for _ in range(100):
                try:
                    for i in range(512):
                        sock = sockets.enter_context(socket.socket(type=socket.SOCK_DGRAM))
                        sock.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
                        sock.bind(("127.0.0.1", base + i if i else 0))
                        if i == 0:
                            base = sock.getsockname()[1]
                            if base + 512 > 65535:
                                break
                    else:
                        break
                except OSError:
                    pass
                sockets.close()
            else:
                raise RuntimeError("Could not reserve 512 consecutive UDP ports")

            def dense(cmd):
                ms, out = invoke(cmd, directory, [str(base), "-udp", "-free", "-json"])
                assert json.loads(out)["Port"] >= base + 512
                return [ms]

            measure("Dense UDP free search", dense)

    def console(cmd, answer):
        with fixture(directory) as (port, pid):
            flags = ["-w", "-json"] if answer == "interrupt" else ["-dev", "-k"]
            startup = subprocess.STARTUPINFO()
            startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
            startup.wShowWindow = 0
            driver = Path(__file__).with_name("console_driver.py")
            result = subprocess.run(
                [sys.executable, driver, answer, *cmd, port, *flags],
                creationflags=subprocess.CREATE_NEW_CONSOLE,
                startupinfo=startup,
                cwd=directory,
                capture_output=True,
                timeout=25,
                check=True,
            )
            assert psutil.pid_exists(pid) == (answer != "y")
            return [float(result.stdout)]

    for label, answer in [
        ("Confirm cleanup", "y"),
        ("Cancel cleanup", "n"),
        ("Interrupt watch", "interrupt"),
    ]:
        measure(label, lambda cmd, answer=answer: console(cmd, answer))

    def explicit(cmd, udp):
        entry = "udp.py" if udp else "worker.py"
        with fixture(directory, entry) as (port, pid):
            ms, out = invoke(
                cmd, directory, [port, "-p", "python*", "-udp" if udp else "-tcp", "-k", "-f"]
            )
            proto = "UDP" if udp else "TCP"
            assert f"{port}/{proto}: available".encode() in out and not psutil.pid_exists(pid)
            return [ms]

    (directory / "udp.py").write_text(
        SERVER.replace("socket.socket()", "socket.socket(type=socket.SOCK_DGRAM)").replace(
            "    listener.listen(128)", ""
        ),
        encoding="utf-8",
    )
    measure("Explicit TCP cleanup", lambda cmd: explicit(cmd, False))
    measure("Explicit UDP cleanup", lambda cmd: explicit(cmd, True))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--samples", type=int, default=7)
    parser.add_argument("--rust", type=Path, default=ROOT / "target/release/pz.exe")
    parser.add_argument("--baseline", type=Path, help="Optional previous Rust release executable")
    parser.add_argument(
        "--output", type=Path, help="Write median and p95 values in milliseconds as JSON"
    )
    parser.add_argument(
        "--only", action="append", default=[], help="Time only this named workload (repeatable)"
    )
    opts = parser.parse_args()
    if opts.samples < 1:
        parser.error("--samples must be positive")
    commands = [("Python", [sys.executable, ROOT / "pz.py"])]
    if opts.baseline:
        commands.append(("Previous Rust", [opts.baseline.resolve()]))
    commands.append(("Rust", [opts.rust.resolve()]))
    report = {}
    with tempfile.TemporaryDirectory(dir=ROOT) as folder:
        directory = Path(folder)
        (directory / "pyproject.toml").touch()
        for entry in ("app.py", "worker.py"):
            (directory / entry).write_text(SERVER, encoding="utf-8")
        (directory / "fixture.py").write_text(
            "async def api(scope, receive, send): pass\n", encoding="utf-8"
        )
        compare(directory, commands, opts.samples, report, opts.only)
    if opts.output:
        opts.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
