use crate::args::Options;
use serde_json::json;
use socket2::{Domain, Socket, Type};
use std::collections::HashSet;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use windows_sys::Win32::Networking::WinSock::{WSAEACCES, WSAEADDRINUSE, WSAEAFNOSUPPORT};

pub(crate) fn bindable(port: u16, tcp: bool, udp: bool) -> io::Result<bool> {
    // Hold every successful bind until all requested families and protocols pass.
    let mut bound = Vec::with_capacity(4);
    for address in [
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    ] {
        let address = SocketAddr::new(address, port);
        for (enabled, kind) in [(tcp, Type::STREAM), (udp, Type::DGRAM)] {
            if !enabled {
                continue;
            }
            let socket = match Socket::new(Domain::for_address(address), kind, None) {
                Err(err) if address.is_ipv6() && err.raw_os_error() == Some(WSAEAFNOSUPPORT) => {
                    break;
                }
                result => result?,
            };
            if address.is_ipv6() {
                socket.set_only_v6(true)?;
            }
            crate::platform::set_exclusive(&socket)?;
            let probe = socket.bind(&address.into()).and_then(|()| {
                if kind == Type::STREAM {
                    socket.listen(1)
                } else {
                    Ok(())
                }
            });
            if let Err(error) = probe {
                return match error.raw_os_error() {
                    Some(WSAEACCES | WSAEADDRINUSE) => Ok(false),
                    _ => Err(error),
                };
            }
            bound.push(socket);
        }
    }
    Ok(true)
}

pub fn run(options: &Options, mut output: impl Write) -> io::Result<()> {
    let tcp = options.tcp || !options.udp;
    let udp = options.udp || !options.tcp;
    let protocols: &[&str] = match (tcp, udp) {
        (true, true) => &["TCP", "UDP"],
        (true, false) => &["TCP"],
        _ => &["UDP"],
    };
    let start = options.ports.first().copied().unwrap_or(1024);
    let mut occupied = HashSet::new();
    for port in start..=u16::MAX {
        // A snapshot pays off only after a run of failed exclusive probes.
        if port - start == 16 {
            use crate::platform::{SocketTable, visit_sockets};
            for (wanted, table) in [(tcp, SocketTable::Tcp), (udp, SocketTable::Udp)] {
                if wanted {
                    let _ = visit_sockets(table, |row| {
                        if row.pid != 0 && row.port >= port {
                            occupied.insert(row.port);
                        }
                    });
                }
            }
        }
        if occupied.contains(&port) {
            continue;
        }
        if bindable(port, tcp, udp)? {
            if options.json {
                writeln!(
                    output,
                    "{}",
                    json!({"Port":port,"Protocols":protocols,"Available":true})
                )?;
            } else {
                writeln!(output, "Available: {port} ({})", protocols.join("/"))?;
            }
            return Ok(());
        }
    }
    Err(io::Error::other("no bindable port in the requested range"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::UdpSocket;

    #[test]
    fn free_search_probes_udp_even_without_a_snapshot() {
        let occupied = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = occupied.local_addr().unwrap().port();
        let options = Options {
            ports: [port].into(),
            json: true,
            ..Options::default()
        };
        let mut output = Vec::new();
        if port == u16::MAX {
            assert!(run(&options, &mut output).is_err());
            return;
        }
        run(&options, &mut output).unwrap();
        let row: serde_json::Value = serde_json::from_slice(&output).unwrap();
        assert!(row["Port"].as_u64().unwrap() > u64::from(port));
        assert_eq!(row["Protocols"], json!(["TCP", "UDP"]));
        assert_eq!(row["Available"], true);
    }
}
