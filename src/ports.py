import json
import socket
from contextlib import ExitStack
from dataclasses import dataclass
from fnmatch import fnmatchcase

import psutil

from .processes import NODE, PYTHON, inspect_process

DEV_PORTS = {
    80,
    443,
    1433,
    2375,
    2376,
    3000,
    3001,
    3306,
    4200,
    4317,
    4318,
    4321,
    5000,
    5001,
    5173,
    5174,
    5432,
    5555,
    5601,
    5672,
    5984,
    6333,
    6379,
    8000,
    8001,
    8002,
    8080,
    8081,
    8082,
    8443,
    8888,
    9000,
    9090,
    9092,
    9200,
    9229,
    9411,
    11211,
    15672,
    27017,
}


@dataclass(frozen=True, order=True)
class Endpoint:
    port: int
    proto: str
    pid: int
    state: str
    local: str
    remote: str
    remote_port: int

    def group(self):
        return self.port, self.proto, self.pid, self.state


def endpoints(kind="inet"):
    rows = set()
    for conn in psutil.net_connections(kind=kind):
        if not conn.laddr or not conn.laddr.port:
            continue
        udp = conn.type == socket.SOCK_DGRAM
        state = "Bound" if udp else conn.status.title().replace("_", "")
        rows.add(
            Endpoint(
                conn.laddr.port,
                "UDP" if udp else "TCP",
                conn.pid or 0,
                state,
                conn.laddr.ip,
                conn.raddr.ip if conn.raddr else "",
                conn.raddr.port if conn.raddr else 0,
            )
        )
    return sorted(rows)


def protocols(options):
    wanted = []
    if options.tcp or not options.udp:
        wanted.append("TCP")
    if (options.udp or not options.tcp) and not (options.listen or options.established):
        wanted.append("UDP")
    return wanted


def runtime_matches(options, name, kind):
    if not (options.node or options.py or options.uvicorn):
        return True
    python_labels = {
        "Python runtime",
        "Uvicorn/FastAPI",
        "Flask",
        "Django",
        "Gunicorn",
        "Hypercorn",
    }
    if options.py and (PYTHON.fullmatch(name) or kind in python_labels):
        return True
    return (options.node and name in NODE) or (options.uvicorn and kind == "Uvicorn/FastAPI")


def snapshot(options):
    infos, selected = {}, []
    wanted = protocols(options)
    for endpoint in endpoints(wanted[0].lower() if len(wanted) == 1 else "inet"):
        if endpoint.proto not in wanted or (options.ports and endpoint.port not in options.ports):
            continue
        if options.range and not options.range[0] <= endpoint.port <= options.range[1]:
            continue
        if (options.listen or options.established) and not (
            (options.listen and endpoint.state == "Listen")
            or (options.established and endpoint.state == "Established")
        ):
            continue
        if options.kill and options.dev and endpoint.state != "Listen":
            continue
        if options.kill and not options.established and endpoint.state not in {"Listen", "Bound"}:
            continue
        if endpoint.pid not in infos:
            infos[endpoint.pid] = inspect_process(endpoint.pid)
        info = infos[endpoint.pid]
        name = info.get("stem", "")
        if options.process and not fnmatchcase(
            name, options.process.casefold().removesuffix(".exe")
        ):
            continue
        if not runtime_matches(options, name, info.get("kind", "")):
            continue
        if options.dev and not (
            info.get("kind") or endpoint.port in DEV_PORTS or (options.kill and options.ports)
        ):
            continue
        selected.append(endpoint)
    return selected, infos


def bindable(port, wanted):
    with ExitStack() as stack:
        addresses = [(socket.AF_INET, "0.0.0.0")]
        if socket.has_ipv6:
            addresses.append((socket.AF_INET6, "::"))
        for family, address in addresses:
            for proto in wanted:
                kind = socket.SOCK_STREAM if proto == "TCP" else socket.SOCK_DGRAM
                sock = stack.enter_context(socket.socket(family, kind))
                if family == socket.AF_INET6:
                    sock.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
                sock.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
                try:
                    sock.bind((address, port))
                    if proto == "TCP":
                        sock.listen(1)
                except OSError as exc:
                    if exc.winerror in (10013, 10048):  # reserved or occupied
                        return False
                    raise
        return True


def free_port(options):
    wanted = protocols(options)
    busy = {endpoint.port for endpoint in endpoints() if endpoint.pid and endpoint.proto in wanted}
    for number in range(next(iter(options.ports), 1024), 65536):
        if number not in busy and bindable(number, wanted):
            if options.json:
                print(json.dumps({"Port": number, "Protocols": wanted, "Available": True}))
            else:
                print(f"Available: {number} ({'/'.join(wanted)})")
            return 0
    raise ValueError("no bindable port in the requested range")
