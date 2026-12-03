"""Drive a single CLI invocation in a private, hidden Windows console."""

import ctypes
import json
import msvcrt
import signal
import subprocess
import sys
import time
from ctypes import wintypes


class KeyEvent(ctypes.Structure):
    _fields_ = [
        ("down", wintypes.BOOL),
        ("repeat", wintypes.WORD),
        ("virtual_key", wintypes.WORD),
        ("scan", wintypes.WORD),
        ("char", wintypes.WCHAR),
        ("state", wintypes.DWORD),
    ]


class InputRecord(ctypes.Structure):
    _fields_ = [("type", wintypes.WORD), ("key", KeyEvent)]


def run(answer, command):
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    signal.signal(signal.SIGINT, lambda *_: None)
    with open("CONIN$", "rb", buffering=0) as terminal:
        handle = wintypes.HANDLE(msvcrt.get_osfhandle(terminal.fileno()))
        start = time.perf_counter_ns()
        with subprocess.Popen(
            command, stdin=terminal, stdout=subprocess.PIPE, stderr=subprocess.PIPE
        ) as proc:
            try:
                if answer == "interrupt":
                    assert json.loads(proc.stdout.readline())["Ports"]
                    if not kernel.GenerateConsoleCtrlEvent(0, 0):
                        raise ctypes.WinError(ctypes.get_last_error())
                else:
                    count = wintypes.DWORD()
                    for char in answer + "\r":
                        vk = 13 if char == "\r" else ord(char.upper())
                        for down in (True, False):
                            record = InputRecord(1, KeyEvent(down, 1, vk, 0, char, 0))
                            if not kernel.WriteConsoleInputW(
                                handle, ctypes.byref(record), 1, ctypes.byref(count)
                            ):
                                raise ctypes.WinError(ctypes.get_last_error())
                out, err = proc.communicate(timeout=15)
                elapsed = (time.perf_counter_ns() - start) / 1e6
                expected_code = 130 if answer == "interrupt" else 0
                if proc.returncode != expected_code:
                    raise RuntimeError((proc.returncode, out, err))
                if answer == "n":
                    assert b"Cancelled." in out
                if answer == "y":
                    assert b"/TCP: available" in out
                print(elapsed)
            finally:
                if proc.poll() is None:
                    proc.kill()


if __name__ == "__main__":
    # This driver signals every process attached to its console. Refuse to run
    # in a shared terminal, even if someone invokes this script directly.
    attached = (wintypes.DWORD * 2)()
    if ctypes.windll.kernel32.GetConsoleProcessList(attached, len(attached)) != 1:
        raise SystemExit("Launch through compare.py in a private console.")
    run(sys.argv[1], sys.argv[2:])
