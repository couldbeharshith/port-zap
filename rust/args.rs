use std::collections::BTreeSet;

pub const HELP: &str = "\
Inspect Windows ports and stop verified endpoint owners.

Usage: pz [OPTIONS] [PORT ...]

  -port, --port PORT       Additional port or comma-separated list
  -r, --range LOW-HIGH     Inclusive port range
  -p, --process NAME      Process name or glob
  -dev                    Inspect dev ports and runtimes
  -node, -py, -uvicorn     Match any of the selected runtimes
  -tcp, -udp              Select protocols
  -l, --listen            Listening TCP sockets
  -e, --established       Established TCP connections
  -d, --detail            Full endpoint metadata
  -tree                   Show related processes
  -w, --watch             Refresh until Ctrl+C
  -i, --interval SECONDS  Refresh interval (default 1)
  -free                   Find an exclusively bindable port (default start 1024)
  -json                   Output JSON, one object per line in watch mode
  -k, --kill              Review and stop verified owners
  -f, --force             Skip confirmation (requires -k)
  -a, --all               Include all projects in dev cleanup
  --dry-run               Preview eligible owners
  -h, --help              Show help

Examples:
  pz 3000,8000 -d -tree
  pz 8000 -free -tcp
  pz -dev --dry-run
  pz -dev -k
";

#[derive(Debug)]
pub struct Options {
    pub ports: BTreeSet<u16>,
    pub range: Option<(u16, u16)>,
    pub process: Option<String>,
    pub interval: u64,
    pub kill: bool,
    pub force: bool,
    pub dev: bool,
    pub all: bool,
    pub node: bool,
    pub py: bool,
    pub uvicorn: bool,
    pub tcp: bool,
    pub udp: bool,
    pub listen: bool,
    pub established: bool,
    pub detail: bool,
    pub tree: bool,
    pub watch: bool,
    pub free: bool,
    pub json: bool,
    pub dry_run: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ports: BTreeSet::new(),
            range: None,
            process: None,
            interval: 1,
            kill: false,
            force: false,
            dev: false,
            all: false,
            node: false,
            py: false,
            uvicorn: false,
            tcp: false,
            udp: false,
            listen: false,
            established: false,
            detail: false,
            tree: false,
            watch: false,
            free: false,
            json: false,
            dry_run: false,
        }
    }
}

fn port_number(value: &str) -> Result<u16, String> {
    if value.len() <= 5
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && let Ok(port @ 1..) = value.parse()
    {
        return Ok(port);
    }
    Err(format!("invalid port {value:?} (use 1..65535)"))
}

fn port_range(value: &str) -> Result<(u16, u16), String> {
    let (low, high) = value.split_once('-').ok_or("use -r LOW-HIGH")?;
    let (low, high) = (port_number(low.trim())?, port_number(high.trim())?);
    if low > high {
        return Err("range start exceeds end".into());
    }
    Ok((low, high))
}

impl Options {
    fn add_ports(&mut self, value: &str) -> Result<(), String> {
        for part in value.split(',') {
            self.ports.insert(port_number(part.trim())?);
        }
        Ok(())
    }

    fn validate(&mut self) -> Result<(), String> {
        let error = if !(1..=3600).contains(&self.interval) {
            "interval must be 1..3600 seconds"
        } else if self.process.as_deref().is_some_and(|s| s.trim().is_empty()) {
            "empty process name"
        } else if self.force && !self.kill {
            "-f requires -k"
        } else {
            self.kill |= self.dry_run;
            if self.kill && (self.watch || self.json) {
                "kill/preview cannot be combined with watch or JSON"
            } else if self.all && !self.dev {
                "--all requires -dev"
            } else if self.kill
                && self.ports.is_empty()
                && self.range.is_none()
                && self.process.is_none()
                && !(self.dev || self.node || self.py || self.uvicorn)
            {
                "kill requires a port, range, or process selector"
            } else if self.udp && !self.tcp && (self.listen || self.established) {
                "TCP states do not apply to UDP"
            } else if self.kill
                && self.dev
                && (self.udp && !self.tcp || self.established && !self.listen)
            {
                "dev cleanup requires TCP listeners"
            } else if self.free
                && (self.ports.len() > 1
                    || self.range.is_some()
                    || self.process.is_some()
                    || self.kill
                    || self.watch
                    || self.dev
                    || self.node
                    || self.py
                    || self.uvicorn
                    || self.listen
                    || self.established
                    || self.tree
                    || self.detail)
            {
                "-free accepts one optional start port, protocol selection and -json"
            } else {
                return Ok(());
            }
        };
        Err(error.into())
    }
}

pub fn parse(argv: impl IntoIterator<Item = String>) -> Result<Option<Options>, String> {
    let mut argv = argv.into_iter();
    let mut options = Options::default();
    while let Some(arg) = argv.next() {
        let flag = arg.to_ascii_lowercase();
        let mut value = || {
            argv.next()
                .filter(|value| !value.starts_with('-'))
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        match flag.as_str() {
            "-h" | "-help" | "--help" => return Ok(None),
            "-port" | "--port" => options.add_ports(&value()?)?,
            "-r" | "-range" | "--range" => options.range = Some(port_range(&value()?)?),
            "-p" | "-process" | "--process" => options.process = Some(value()?),
            "-i" | "-interval" | "--interval" => {
                options.interval = value()?.trim().parse().map_err(|_| "invalid interval")?;
            }
            "-k" | "-kill" | "--kill" => options.kill = true,
            "-f" | "-force" | "--force" => options.force = true,
            "-dev" | "--dev" => options.dev = true,
            "-a" | "-all" | "--all" => options.all = true,
            "-node" | "--node" => options.node = true,
            "-py" | "--py" => options.py = true,
            "-uvicorn" | "--uvicorn" => options.uvicorn = true,
            "-tcp" | "--tcp" => options.tcp = true,
            "-udp" | "--udp" => options.udp = true,
            "-l" | "-listen" | "--listen" => options.listen = true,
            "-e" | "-established" | "--established" => options.established = true,
            "-d" | "-detail" | "--detail" => options.detail = true,
            "-tree" | "--tree" => options.tree = true,
            "-w" | "-watch" | "--watch" => options.watch = true,
            "-free" | "--free" => options.free = true,
            "-json" | "--json" => options.json = true,
            "--dry-run" => options.dry_run = true,
            _ if arg.starts_with('-') => return Err(format!("unknown option {flag:?}")),
            _ => options.add_ports(&arg)?,
        }
    }
    options.validate()?;
    Ok(Some(options))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_intermixed_ports_and_case_insensitive_aliases() {
        let args = [
            "8000,8001",
            "-DEV",
            "-A",
            "--dry-run",
            "-port",
            "8002",
            "8080",
        ];
        let options = parse(args.map(String::from)).unwrap().unwrap();
        assert_eq!(options.ports, [8000, 8001, 8002, 8080].into());
        assert!(options.dev && options.all && options.kill && options.dry_run);
    }

    #[test]
    fn rejects_incompatible_modes_and_partial_flags() {
        for args in [
            &["-k"][..],
            &["-f"],
            &["-dev", "-k", "-w"],
            &["-dev", "-udp", "-k"],
            &["-f", "--dry-run", "8000"],
            &["-ki", "8000"],
            &["-dev", "-k", "-e"],
            &["-dev", "-k", "-json"],
            &["-free", "8000,8001"],
            &["-a", "-k", "8000"],
            &["-r", "8001-8000"],
        ] {
            assert!(
                parse(args.iter().map(|arg| (*arg).into())).is_err(),
                "{args:?}"
            );
        }
    }
}
