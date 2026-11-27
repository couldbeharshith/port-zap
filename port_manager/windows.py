import ctypes
import sys
from contextlib import contextmanager
from ctypes import wintypes as wt


def api(dll, name, result, *params):
    fn = getattr(dll, name)
    fn.argtypes, fn.restype = params, result
    return fn


class Windows:
    """Pin the process object from preview to termination. Never kill by a bare PID."""

    def __init__(self):
        k = ctypes.WinDLL("kernel32", use_last_error=True)
        d, h, p = wt.DWORD, wt.HANDLE, ctypes.POINTER
        self.open = api(k, "OpenProcess", h, d, wt.BOOL, d)
        self.close = api(k, "CloseHandle", wt.BOOL, h)
        self.critical = api(k, "IsProcessCritical", wt.BOOL, h, p(wt.BOOL))
        self.session_id = api(k, "ProcessIdToSessionId", wt.BOOL, d, p(d))
        self.wait = api(k, "WaitForSingleObject", d, h, d)
        self.console_mode = api(k, "GetConsoleMode", wt.BOOL, h, p(d))
        self.terminate = api(k, "TerminateProcess", wt.BOOL, h, wt.UINT)
        sc = ctypes.WinDLL("advapi32", use_last_error=True)
        self.open_scm = api(sc, "OpenSCManagerW", h, wt.LPCWSTR, wt.LPCWSTR, d)
        self.close_scm = api(sc, "CloseServiceHandle", wt.BOOL, h)
        self.enum = api(
            sc,
            "EnumServicesStatusExW",
            wt.BOOL,
            h,
            d,
            d,
            d,
            wt.LPVOID,
            d,
            p(d),
            p(d),
            p(d),
            wt.LPCWSTR,
        )

    @staticmethod
    def check(ok):
        if not ok:
            raise ctypes.WinError(ctypes.get_last_error())
        return ok

    @contextmanager
    def pinned(self, pid):
        # PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE | PROCESS_TERMINATE
        handle = self.check(self.open(0x1000 | 0x100000 | 0x0001, False, pid))
        try:
            yield handle
        finally:
            self.close(handle)

    def session(self, pid):
        value = wt.DWORD()
        self.check(self.session_id(pid, ctypes.byref(value)))
        return value.value

    def check_live(self, handle):
        if self.wait(handle, 0) != 258:  # WAIT_TIMEOUT indicates a running process
            raise ValueError("process exited or handle could not be verified")
        critical = wt.BOOL()
        self.check(self.critical(handle, ctypes.byref(critical)))
        if critical.value:
            raise ValueError("critical Windows process")

    def interactive_input(self):
        import msvcrt

        if not sys.stdin or not sys.stdin.isatty():
            return False
        mode = wt.DWORD()
        return bool(self.console_mode(msvcrt.get_osfhandle(sys.stdin.fileno()), ctypes.byref(mode)))

    def services(self):
        class Entry(ctypes.Structure):
            # ENUM_SERVICE_STATUS_PROCESSW contains two pointers followed by
            # SERVICE_STATUS_PROCESS (nine DWORDs; dwProcessId is the eighth).
            _fields_ = [("name", wt.LPWSTR), ("display", wt.LPWSTR), ("status", wt.DWORD * 9)]

        scm = self.check(self.open_scm(None, None, 4))  # SC_MANAGER_ENUMERATE_SERVICE
        buf = ctypes.create_string_buffer(256 * 1024)
        size, count, resume = wt.DWORD(), wt.DWORD(), wt.DWORD()
        pids = set()
        try:
            while True:
                ok = self.enum(
                    scm,
                    0,
                    0x30,
                    1,
                    buf,
                    len(buf),
                    ctypes.byref(size),
                    ctypes.byref(count),
                    ctypes.byref(resume),
                    None,
                )
                if not ok and ctypes.get_last_error() != 234:  # ERROR_MORE_DATA
                    self.check(ok)
                entries = ctypes.cast(buf, ctypes.POINTER(Entry))
                pids.update(entries[i].status[7] for i in range(count.value))
                if ok:
                    return pids
                if not count.value:
                    raise ValueError("could not enumerate active services")
        finally:
            self.close_scm(scm)
