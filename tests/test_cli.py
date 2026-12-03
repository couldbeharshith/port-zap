import importlib.util
import io
import json
import socket
import subprocess
import sys
import tempfile
import time
import unittest
from contextlib import redirect_stdout
from dataclasses import replace
from pathlib import Path
from unittest.mock import patch

import psutil

from src.cli import main
from src.ports import Endpoint

SCRIPT = Path(__file__).resolve().parents[1] / "pz.py"
SERVER = """
import socket
import time

with socket.socket() as listener:
    listener.bind(('127.0.0.1', 0))
    listener.listen()
    print(listener.getsockname()[1], flush=True)
    time.sleep(60)
"""


@unittest.skipUnless(sys.platform == "win32", "Windows CLI")
class InspectionTests(unittest.TestCase):
    def test_snapshot_combines_port_range_process_and_runtime_filters(self):
        node = Endpoint(8000, "TCP", 101, "Listen", "127.0.0.1", "", 0)
        python = replace(node, port=8002, pid=102)
        rows = [
            node,
            python,
            replace(node, port=7999),  # Selected port outside the range.
            replace(node, port=8001),  # In range but missing from the port list.
            replace(node, proto="UDP", state="Bound"),
            replace(node, pid=103),  # Runtime matches but process glob excludes it.
            replace(node, pid=104),  # Glob matches but runtime excludes it.
        ]
        infos = {
            101: {"stem": "node"},
            102: {"stem": "python"},
            103: {"stem": "py"},
            104: {"stem": "other"},
        }
        argv = ["7999,8000", "-R", "8000-8002", "8002", "-p", "*O*.EXE", "-tcp"]
        with (
            patch("src.ports.endpoints", return_value=rows),
            patch("src.ports.inspect_process", side_effect=infos.__getitem__),
            redirect_stdout(io.StringIO()) as stdout,
        ):
            self.assertEqual(main([*argv, "-node", "-py", "-json"]), 0)
        self.assertEqual(
            [(row["Port"], row["PID"]) for row in json.loads(stdout.getvalue())],
            [(8000, 101), (8002, 102)],
        )

    def test_watch_json_reports_owner_changes_and_returns_130_on_interrupt(self):
        old = Endpoint(8000, "TCP", 101, "Listen", "127.0.0.1", "", 0)
        new = replace(old, pid=102)
        first = ([old, replace(old, local="::1")], {101: {"stem": "python"}})
        second = ([new], {102: {"stem": "node"}})
        with (
            patch("src.ports.snapshot", side_effect=[first, second]),
            patch("src.cli.time.sleep", side_effect=[None, KeyboardInterrupt]),
            redirect_stdout(io.StringIO()) as stdout,
        ):
            self.assertEqual(main(["-w", "-json"]), 130)
        before, after = map(json.loads, stdout.getvalue().splitlines())
        self.assertEqual([row["PID"] for row in before["Ports"]], [101])
        self.assertEqual([row["PID"] for row in after["Ports"]], [102])
        self.assertEqual((before["Opened"], before["Closed"]), ([], []))
        self.assertEqual(after["Opened"], after["Ports"])
        self.assertEqual(after["Closed"], before["Ports"])

    def test_free_skips_occupied_udp_port_missing_from_snapshot(self):
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as occupied:
            occupied.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
            occupied.bind(("127.0.0.1", 0))
            port = occupied.getsockname()[1]
            if port == 65535:
                self.skipTest("OS assigned the last possible port")
            with (
                patch("src.ports.endpoints", return_value=[]),
                redirect_stdout(io.StringIO()) as stdout,
            ):
                self.assertEqual(main([str(port), "-free", "-json"]), 0)
        result = json.loads(stdout.getvalue())
        self.assertGreater(result["Port"], port)
        self.assertEqual(result["Protocols"], ["TCP", "UDP"])
        self.assertIs(result["Available"], True)


@unittest.skipUnless(sys.platform == "win32", "Windows endpoint ownership")
class LocalServerTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(dir=Path.cwd())
        self.addCleanup(temp.cleanup)
        self.scratch = Path(temp.name)

    def launch(self, name, entry="app.py"):
        directory = self.scratch / name
        directory.mkdir()
        (directory / "pyproject.toml").touch()
        (directory / entry).write_text(SERVER, encoding="utf-8")
        process = subprocess.Popen(
            [getattr(sys, "_base_executable", sys.executable), entry],
            cwd=directory,
            stdout=subprocess.PIPE,
            stdin=subprocess.DEVNULL,
            text=True,
        )

        def clean():
            if process.poll() is None:
                process.terminate()
            process.communicate(timeout=5)

        self.addCleanup(clean)
        return process, directory, int(process.stdout.readline())

    def cli(self, cwd, *argv, code=0):
        result = subprocess.run(
            [sys.executable, str(SCRIPT), *map(str, argv)],
            cwd=cwd,
            capture_output=True,
            check=False,
            text=True,
            stdin=subprocess.DEVNULL,
            timeout=15,
        )
        self.assertEqual(result.returncode, code, result.stdout + result.stderr)
        return result.stdout

    def test_project_cleanup_releases_only_its_listener(self):
        app, directory, port = self.launch("project")
        sibling, _, other_port = self.launch("project-old")
        self.assertEqual(json.loads(self.cli(directory, port, "-l", "-json"))[0]["PID"], app.pid)
        preview = self.cli(directory, port, other_port, "-dev", "-a", "--dry-run")
        self.assertIn(f"({sibling.pid})", preview)
        self.assertIn(f"({app.pid})", preview)
        self.assertIsNone(app.poll())
        self.assertIsNone(sibling.poll())
        self.cli(directory, other_port, "-dev", "-k", "-f", code=1)
        self.assertIsNone(sibling.poll())
        result = self.cli(directory, port, "-dev", "-k", "-f")
        self.assertIn(f"{port}/TCP: available", result)
        self.assertEqual(app.wait(3), 1)
        self.assertIsNone(sibling.poll())
        with socket.socket() as reusable:
            reusable.bind(("127.0.0.1", port))

    def test_unknown_python_listener_survives_forced_dev_cleanup(self):
        process, directory, port = self.launch("worker", "worker.py")
        self.cli(directory, port, "-dev", "-k", "-f", code=1)
        self.assertIsNone(process.poll())

    def test_redirected_input_requires_explicit_force(self):
        process, directory, port = self.launch("server")
        self.cli(directory, port, "-dev", "-k", code=1)
        self.assertIsNone(process.poll())

    @unittest.skipUnless(importlib.util.find_spec("uvicorn"), "install the test extra for Uvicorn")
    def test_uvicorn_reload_releases_its_shared_socket(self):
        directory = self.scratch
        (directory / "pyproject.toml").touch()
        (directory / "fixture.py").write_text("async def api(scope, receive, send): pass\n")
        with socket.socket() as reservation:
            reservation.bind(("127.0.0.1", 0))
            port = reservation.getsockname()[1]
        server = subprocess.Popen(
            [
                sys.executable,
                "-m",
                "uvicorn",
                "fixture:api",
                "--host",
                "127.0.0.1",
                "--port",
                str(port),
                "--lifespan",
                "off",
                "--reload",
            ],
            cwd=directory,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        launcher = psutil.Process(server.pid)
        workers = []
        try:
            deadline = time.monotonic() + 10
            while time.monotonic() < deadline and server.poll() is None:
                try:
                    with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                        break
                except OSError:
                    time.sleep(0.1)
            else:
                self.fail("Uvicorn fixture did not start")
            family = {p.pid: p for p in [launcher, *launcher.children(recursive=True)]}
            owners = {
                c.pid
                for c in psutil.net_connections("tcp")
                if c.laddr.port == port and c.status == "LISTEN"
            }
            self.assertEqual(len(owners), 1)
            supervisor = family[owners.pop()]
            workers = supervisor.children()
            self.assertEqual(len(workers), 1)
            preview = self.cli(directory, port, "-dev", "--dry-run")
            self.assertIn(f"reload worker ({workers[0].pid})", preview)
            result = self.cli(directory, port, "-dev", "-k", "-f")
            self.assertIn(f"{port}/TCP: available", result)
            self.assertIsNotNone(server.wait(5))
            self.assertFalse(workers[0].is_running())
        finally:
            if launcher.is_running():
                workers.extend(launcher.children(recursive=True))
                server.terminate()
            for worker in set(workers):
                try:
                    worker.kill()
                except psutil.NoSuchProcess:
                    pass
            psutil.wait_procs(workers, timeout=3)
            server.wait(5)
