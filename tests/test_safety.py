import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

from port_manager.arguments import arguments
from port_manager.cleanup import Target, recheck
from port_manager.ports import Endpoint
from port_manager.processes import app_kind, spawn_worker
from port_manager.projects import app_project, in_scope, project
from port_manager.safety import eligible


class ArgumentTests(unittest.TestCase):
    def test_destructive_options_require_an_explicit_selector(self):
        for argv in (
            ["-k"],
            ["-f"],
            ["-ki", "3000"],
            ["-dev", "-k", "-w"],
            ["-dev", "-k", "-json"],
            ["-dev", "-udp", "-k"],
            ["-a", "-k", "80"],
        ):
            with self.subTest(argv=argv), contextlib.redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as error:
                    arguments(argv)
                self.assertEqual(error.exception.code, 2)

    def test_aliases_and_multiple_ports(self):
        opts = arguments(["3000,8000", "-DEV", "-A", "-port", "8080", "--dry-run"])
        self.assertTrue(opts.all and opts.dev and opts.kill and opts.dry_run)
        self.assertEqual(opts.ports, {3000, 8000, 8080})


@unittest.skipUnless(sys.platform == "win32", "Windows paths and process policy")
class SafetyTests(unittest.TestCase):
    def test_project_boundaries(self):
        with tempfile.TemporaryDirectory() as folder:
            repo = Path(folder).resolve()
            (repo / ".git").mkdir()
            package = repo / "frontend"
            package.mkdir()
            (package / "package.json").touch()
            nested = package / "submodule"
            nested.mkdir()
            (nested / ".git").touch()
            self.assertEqual(project(package), package)
            self.assertTrue(in_scope(package, repo))
            self.assertFalse(in_scope(nested, repo))
            self.assertFalse(in_scope(repo.with_name(repo.name + "-old"), repo))

    def test_an_arbitrary_command_argument_is_not_a_server_entry_point(self):
        for name, args in [
            ("python", ["worker.py", "uvicorn"]),
            ("node", ["-e", "vite"]),
            ("python", ["-c", 'print("flask run")']),
        ]:
            with self.subTest(name=name, args=args):
                self.assertEqual(app_kind(name, [name, *args], Path.cwd()), "")

    def test_framework_entry_in_nested_checkout_is_rejected(self):
        with tempfile.TemporaryDirectory(dir=Path.cwd()) as folder:
            root = Path(folder).resolve()
            (root / ".git").mkdir()
            nested = root / "nested"
            nested.mkdir()
            (nested / ".git").touch()
            (nested / "main.py").touch()
            info = {
                "cwd": str(root),
                "cmdline": ["python", "-m", "fastapi", "dev", "nested/main.py"],
            }
            with self.assertRaisesRegex(ValueError, "another project"):
                app_project(info)

    def test_reload_worker_must_name_the_exact_parent(self):
        argv = [
            "python",
            "-B",
            "-c",
            (
                "from multiprocessing.spawn import spawn_main; "
                "spawn_main(parent_pid=123, pipe_handle=52)"
            ),
            "--multiprocessing-fork",
        ]
        self.assertTrue(spawn_worker(argv, 123))
        self.assertFalse(spawn_worker(argv, 12))
        self.assertFalse(spawn_worker([*argv, "extra"], 123))

    def test_force_keeps_protections(self):
        opts = arguments(["-dev", "-a", "-k", "-f"])
        windows = Mock()
        windows.session.return_value = 1
        info = {
            "stem": "python",
            "exe": sys.executable,
            "cwd": str(Path.cwd()),
            "username": "me",
            "create_time": 10,
            "cmdline": ["python", "app.py"],
            "app": "Python app",
        }
        for session, user, ancestors, services, meta in (
            (0, "me", set(), set(), info),
            (2, "me", set(), set(), info),
            (1, "other", set(), set(), info),
            (1, "me", {31}, set(), info),
            (1, "me", set(), {31}, info),
            (1, "me", set(), set(), {**info, "exe": None}),
            (1, "me", set(), set(), {**info, "stem": "postgres"}),
        ):
            with self.subTest(session=session, user=user, meta=meta), self.assertRaises(ValueError):
                eligible(opts, windows, 10, 31, meta, (session, user, ancestors, services), None)
        windows.terminate.assert_not_called()

    def test_revalidation_rejects_pid_reuse_and_endpoint_handoff(self):
        root = Path.cwd()
        endpoint = Endpoint(8000, "TCP", 31, "Listen", "127.0.0.1", "", 0)
        target = Target(31, 100, {"create_time": 1}, root, {endpoint})
        opts = arguments(["8000", "-k"])
        windows = Mock()
        with (
            patch("port_manager.cleanup.inspect_process", return_value={"create_time": 2}),
            self.assertRaisesRegex(ValueError, "identity"),
        ):
            recheck(opts, windows, target, None)
        with (
            patch("port_manager.cleanup.inspect_process", return_value=target.info),
            patch("port_manager.cleanup.session_protection"),
            patch("port_manager.cleanup.eligible", return_value=root),
            patch("port_manager.cleanup.endpoints", return_value=[]),
            self.assertRaisesRegex(ValueError, "endpoint"),
        ):
            recheck(opts, windows, target, None)
        windows.terminate.assert_not_called()
