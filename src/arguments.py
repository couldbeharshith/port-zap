import argparse
import re


def arguments(argv):
    parser = argparse.ArgumentParser(
        prog="pz",
        allow_abbrev=False,
        formatter_class=argparse.RawDescriptionHelpFormatter,
        description="Inspect Windows ports and stop verified endpoint owners.",
        epilog="""Examples (from a project directory):
  pz -dev -k                   Preview and confirm this project
  pz -dev -a --dry-run          Preview across projects
  pz -dev --all -k -f           Skip the batch prompt
  pz 3000,8000 -d -tree
  pz 8000 -free -tcp

Inspection includes common dev ports, clients and shared services. Dev cleanup
requires a recognizable app server with a TCP listener. Project scope compares
the nearest project marker (e.g. .git, package.json, pyproject.toml) for your
directory and the server's working directory. A selected Git root includes its
packages; nested repositories stay separate. Without a marker, directories
must match exactly. --all spans projects in your interactive Windows session.
Cleanup targets TCP listeners and UDP bindings by default; -e explicitly
selects established TCP owners outside dev cleanup. Supervisors may restart
a stopped process. The tool reports port reuse and never follows replacements.
Dev cleanup includes a verified direct Uvicorn --reload worker in its preview.
-f skips confirmation only. --dry-run applies the kill rules without stopping.
Exit codes: 0 success/no matches/cancelled, 1 error/skipped target/port busy,
2 invalid arguments, 130 interrupted. Install dependency: py -3 -m pip install psutil""",
    )
    parser.add_argument("ports", metavar="PORT", nargs="*", help="local ports, spaces or commas")
    spellings = {"-h", "--help"}

    def add_option(*flags, **kwargs):
        spellings.update(flags)
        return parser.add_argument(*flags, **kwargs)

    add_option("-port", "--port", action="append", default=[], help="additional port or comma list")
    for name, alias, help_text in (
        ("kill", "-k", "stop eligible owners after confirmation"),
        ("force", "-f", "skip confirmation (requires -k)"),
        ("dev", None, "show dev ports/runtimes, or scope cleanup to app servers"),
        ("all", "-a", "with -dev, include all projects during cleanup"),
        ("node", None, "Node.js runtimes"),
        ("py", None, "Python runtimes"),
        ("uvicorn", None, "Uvicorn / FastAPI servers"),
        ("tcp", None, "TCP endpoints"),
        ("udp", None, "UDP endpoints"),
        ("listen", "-l", "listening TCP sockets"),
        ("established", "-e", "established TCP connections"),
        ("detail", "-d", "full endpoint metadata"),
        ("tree", None, "display related processes"),
        ("watch", "-w", "refresh until Ctrl+C"),
        ("free", None, "find the next exclusively bindable port (default start 1024)"),
        ("json", None, "output JSON (one snapshot per line with -w)"),
    ):
        add_option(
            "-" + name,
            "--" + name,
            *([alias] if alias else []),
            action="store_true",
            help=help_text,
        )
    add_option("-help", action="help", help=argparse.SUPPRESS)
    add_option("--dry-run", action="store_true", help="preview eligible kill targets")
    add_option("-p", "-process", "--process", metavar="NAME", help="process name or wildcard")
    add_option("-r", "-range", "--range", metavar="LOW-HIGH", help="inclusive port range")
    add_option(
        "-i", "-interval", "--interval", type=int, default=1, help="watch interval in seconds"
    )
    # argparse accepts abbreviated single-dash long flags even with allow_abbrev=False.
    # Require exact option spellings, particularly for destructive actions.
    argv = [part.lower() if part.startswith("-") else part for part in argv]
    for part in argv:
        if part.startswith("-") and part not in spellings:
            parser.error(f"unknown option {part!r}")
    args = parser.parse_intermixed_args(argv)

    def port_number(value):
        if not re.fullmatch(r"[0-9]{1,5}", value) or not 1 <= int(value) <= 65535:
            parser.error(f"invalid port {value!r} (use 1..65535)")
        return int(value)

    args.ports = {
        port_number(part.strip()) for token in args.ports + args.port for part in token.split(",")
    }
    if args.range is not None:
        match = re.fullmatch(r"\s*(\d+)\s*-\s*(\d+)\s*", args.range)
        if not match:
            parser.error("use -r LOW-HIGH")
        args.range = tuple(map(port_number, match.groups()))
        if args.range[0] > args.range[1]:
            parser.error("range start exceeds end")
    if not 1 <= args.interval <= 3600:
        parser.error("interval must be 1..3600 seconds")
    if args.process is not None and not args.process.strip():
        parser.error("empty process name")
    if args.force and not args.kill:
        parser.error("-f requires -k")
    if args.dry_run:
        args.kill = True
    if args.kill and (args.watch or args.json):
        parser.error("kill/preview cannot be combined with watch or JSON")
    if args.all and not args.dev:
        parser.error("--all requires -dev")
    if args.kill and not any(
        (args.ports, args.range, args.process, args.dev, args.node, args.py, args.uvicorn)
    ):
        parser.error("kill requires a port, range, or process selector")
    if args.udp and not args.tcp and (args.listen or args.established):
        parser.error("TCP states do not apply to UDP")
    if (
        args.kill
        and args.dev
        and ((args.udp and not args.tcp) or (args.established and not args.listen))
    ):
        parser.error("dev cleanup requires TCP listeners")
    if args.free and (
        len(args.ports) > 1
        or any(
            (
                args.kill,
                args.watch,
                args.dev,
                args.node,
                args.py,
                args.uvicorn,
                args.process,
                args.range,
                args.listen,
                args.established,
                args.tree,
                args.detail,
            )
        )
    ):
        parser.error("-free accepts one optional start port, protocol selection and -json")
    return args
