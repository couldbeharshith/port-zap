import sys
import time

from .arguments import arguments


def main(argv=None):
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(errors="backslashreplace")
    options = arguments(sys.argv[1:] if argv is None else argv)
    if sys.platform != "win32":
        raise SystemExit("pz requires Windows.")
    try:
        import psutil
    except ImportError as exc:
        raise SystemExit("Missing psutil. Install with: py -3 -m pip install psutil") from exc
    from .cleanup import cleanup
    from .display import show
    from .ports import free_port, snapshot
    from .windows import Windows

    try:
        if options.free:
            return free_port(options)
        windows = Windows()
        previous = None
        while True:
            rows, infos = snapshot(options)
            if options.kill:
                return cleanup(options, windows, rows, infos)
            previous = show(options, windows, rows, infos, previous)
            if not options.watch:
                return 0
            time.sleep(options.interval)
    except KeyboardInterrupt:
        return 130
    except BrokenPipeError:
        return 0
    except (OSError, ValueError, RuntimeError, psutil.Error) as exc:
        print(f"pz: {exc}", file=sys.stderr)
        return 1
