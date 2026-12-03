"""Compare warm, end-to-end CLI latency on a disposable Windows loopback server."""

import json
import math
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SAMPLES = 20
SERVER = """import socket, time
with socket.socket() as listener:
    listener.bind(("127.0.0.1", 0))
    listener.listen()
    print(listener.getsockname()[1], flush=True)
    time.sleep(300)
"""


def compare(directory, port, pid):
    commands = [[sys.executable, ROOT / "pz.py"], [ROOT / "target/release/pz.exe"]]
    for name, args in [
        ("Help", ["--help"]),
        ("Filtered snapshot", [port, "-l", "-json"]),
        ("Dev dry-run", [port, "-dev", "--dry-run"]),
    ]:
        timings = [[], []]
        for trial in range(SAMPLES + 1):
            for index in (0, 1) if trial % 2 == 0 else (1, 0):
                start = time.perf_counter_ns()
                result = subprocess.run(
                    [*commands[index], *args],
                    cwd=directory,
                    stdin=subprocess.DEVNULL,
                    capture_output=True,
                    check=True,
                    timeout=20,
                )
                elapsed = (time.perf_counter_ns() - start) / 1e6
                if "-json" in args:
                    assert [row["PID"] for row in json.loads(result.stdout)] == [pid]
                if "--dry-run" in args:
                    assert f"({pid})".encode() in result.stdout
                if trial:
                    timings[index].append(elapsed)
        for label, samples in zip(("Python", "Rust"), timings):
            p95 = sorted(samples)[math.ceil(0.95 * len(samples)) - 1]
            print(
                f"{name:18} {label:6} median {statistics.median(samples):7.2f} ms  p95 {p95:7.2f} ms"
            )


def main():
    with tempfile.TemporaryDirectory(dir=ROOT) as folder:
        directory = Path(folder)
        (directory / "app.py").write_text(SERVER, encoding="utf-8")
        (directory / "pyproject.toml").touch()
        with subprocess.Popen(
            [sys._base_executable, "app.py"], cwd=directory, stdout=subprocess.PIPE, text=True
        ) as server:
            try:
                compare(directory, str(int(server.stdout.readline())), server.pid)
            finally:
                server.terminate()


if __name__ == "__main__":
    main()
