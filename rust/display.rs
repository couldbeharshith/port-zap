use crate::{
    args::Options,
    inspect::{Endpoint, Info, Snapshot},
};
use chrono::{DateTime, Local};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io::{self, IsTerminal, Write},
};

type Key = (u16, &'static str, u32, String);
pub type Groups = BTreeMap<Key, Value>;
#[derive(serde::Serialize)]
#[serde(rename_all = "PascalCase")]
struct Frame<'a> {
    timestamp: String,
    ports: &'a [&'a Value],
    #[serde(skip_serializing_if = "Option::is_none")]
    opened: Option<&'a [&'a Value]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    closed: Option<&'a [&'a Value]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trees: Option<&'a [Value]>,
}

pub(crate) fn safe(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\'' | '"' | '\\' => output.push(c),
            _ => output.extend(c.escape_debug()),
        }
    }
    output
}
#[cfg(windows)]
fn command(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            let quote = arg.is_empty() || arg.contains([' ', '\t']);
            let mut s = String::new();
            if quote {
                s.push('"');
            }
            let mut slash = 0;
            for c in arg.chars() {
                if c == '\\' {
                    slash += 1;
                    continue;
                }
                s.extend(std::iter::repeat_n(
                    '\\',
                    if c == '"' { 2 * slash + 1 } else { slash },
                ));
                slash = 0;
                s.push(c);
            }
            s.extend(std::iter::repeat_n(
                '\\',
                if quote { 2 * slash } else { slash },
            ));
            if quote {
                s.push('"');
            }
            s
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(unix)]
fn command(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if !arg.is_empty()
                && arg
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"/._-:=+,@%".contains(&c))
            {
                arg.clone()
            } else {
                format!("'{}'", arg.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
fn tree(pid: u32, infos: &BTreeMap<u32, Info>, children: &BTreeMap<u32, Vec<u32>>) -> Value {
    let mut seen = BTreeSet::from([pid]);
    let mut related = Vec::new();
    let mut ancestor = pid;
    for depth in 1..=32 {
        let Some((parent, info)) = infos
            .get(&ancestor)
            .and_then(|i| i.parent)
            .and_then(|p| Some((p, infos.get(&p)?)))
        else {
            break;
        };
        if !seen.insert(parent) {
            break;
        }
        related.push(json!({"Relation":"Parent","Depth":depth,"PID":parent,"Process":info.name,"CommandLine":command(&info.cmd)}));
        ancestor = parent;
    }
    let mut queue = VecDeque::from([(pid, 1)]);
    while let Some((parent, depth)) = queue.pop_front() {
        if depth > 32 {
            continue;
        }
        for &child in children.get(&parent).into_iter().flatten() {
            if seen.insert(child) {
                let info = &infos[&child];
                related.push(json!({"Relation":"Child","Depth":depth,"PID":child,"Process":info.name,"CommandLine":command(&info.cmd)}));
                queue.push_back((child, depth + 1));
            }
        }
    }
    json!({"PID":pid,"Process":infos.get(&pid).map(|p|&p.name),"Related":related})
}
fn summary(e: &Endpoint, info: &Info) -> Value {
    let name = if !info.stem.is_empty() {
        info.stem.as_str()
    } else if e.pid == 0 {
        "-"
    } else {
        "<unknown>"
    };
    json!({"Port":e.port,"Protocol":e.proto,"PID":e.pid,"Process":name,"State":e.state,"Kind":info.kind})
}
pub fn show(
    opts: &Options,
    (rows, infos): &Snapshot,
    previous: Option<&Groups>,
    out: &mut impl Write,
) -> io::Result<Groups> {
    let unknown = Info::default();
    let mut groups = Groups::new();
    let mut details = Vec::new();
    let mut owners = BTreeSet::new();
    let mut ports = BTreeSet::new();
    for e in rows {
        ports.insert(e.port);
        if e.pid != 0 {
            owners.insert(e.pid);
        }
        let info = infos.get(&e.pid).unwrap_or(&unknown);
        let row = groups
            .entry((e.port, e.proto, e.pid, e.state.clone()))
            .or_insert_with(|| summary(e, info));
        if opts.detail {
            let mut row = row.clone();
            let created = info
                .birth
                .and_then(crate::platform::started_micros)
                .and_then(DateTime::from_timestamp_micros)
                .or_else(|| {
                    (info.created != 0)
                        .then(|| DateTime::from_timestamp(info.created as i64, 0))
                        .flatten()
                })
                .map(|t| t.with_timezone(&Local).to_rfc3339());
            let fields = row.as_object_mut().unwrap();
            fields.insert("LocalAddress".into(), json!(e.local));
            fields.insert("RemoteAddress".into(), json!(e.remote));
            fields.insert(
                "RemotePort".into(),
                json!((e.proto == "TCP").then_some(e.remote_port)),
            );
            fields.insert(
                "Path".into(),
                json!(info.exe.as_deref().map(|path| path.to_string_lossy())),
            );
            fields.insert(
                "WorkingDirectory".into(),
                json!(info.cwd.as_deref().map(|path| path.to_string_lossy())),
            );
            fields.insert("SessionId".into(), json!(info.session));
            fields.insert("ParentPID".into(), json!(info.parent));
            fields.insert("Created".into(), json!(created));
            fields.insert(
                "CommandLine".into(),
                json!((!info.cmd.is_empty()).then(|| command(&info.cmd))),
            );
            details.push(row);
        }
    }
    let mut opened = Vec::new();
    let mut closed = Vec::new();
    if let Some(prev) = previous {
        opened.extend(
            groups
                .iter()
                .filter_map(|(k, v)| (prev.get(k) != Some(v)).then_some(v)),
        );
        closed.extend(
            prev.iter()
                .filter_map(|(k, v)| (groups.get(k) != Some(v)).then_some(v)),
        );
    }
    let trees = if opts.tree {
        let mut children = BTreeMap::<_, Vec<_>>::new();
        for (&pid, info) in infos {
            if let Some(parent) = info.parent {
                children.entry(parent).or_default().push(pid);
            }
        }
        owners.iter().map(|p| tree(*p, infos, &children)).collect()
    } else {
        Vec::new()
    };
    let timestamp = || Local::now().to_rfc3339();
    if opts.json {
        let ports: Vec<_> = if opts.detail {
            details.iter().collect()
        } else {
            groups.values().collect()
        };
        if opts.watch || opts.tree {
            let frame = Frame {
                timestamp: timestamp(),
                ports: &ports,
                opened: opts.watch.then_some(&opened),
                closed: opts.watch.then_some(&closed),
                trees: opts.tree.then_some(&trees),
            };
            serde_json::to_writer(&mut *out, &frame)?;
        } else {
            serde_json::to_writer(&mut *out, &ports)?;
        }
        writeln!(out)?;
    } else {
        if opts.watch {
            if io::stdout().is_terminal() {
                write!(out, "\x1b[2J\x1b[H")?;
            }
            writeln!(
                out,
                "{} | refresh {}s | Ctrl+C to stop",
                timestamp(),
                opts.interval
            )?;
        }
        if groups.is_empty() {
            writeln!(out, "No matching endpoints.")?;
        } else {
            writeln!(
                out,
                " PORT  PROTO      PID  PROCESS                   STATE          TYPE"
            )?;
        }
        for row in groups.values() {
            writeln!(
                out,
                "{:>5}  {:5}  {:>7}  {:24.24}  {:13}  {}",
                row["Port"],
                row["Protocol"].as_str().unwrap(),
                row["PID"],
                safe(row["Process"].as_str().unwrap()),
                row["State"].as_str().unwrap(),
                row["Kind"].as_str().unwrap()
            )?;
        }
        for (label, changes) in [("Opened", opened), ("Closed", closed)] {
            for row in changes {
                writeln!(
                    out,
                    "{label} {}/{} PID {} ({}) [{}]",
                    row["Port"],
                    row["Protocol"].as_str().unwrap(),
                    row["PID"],
                    safe(row["Process"].as_str().unwrap()),
                    row["State"].as_str().unwrap()
                )?;
            }
        }
        writeln!(
            out,
            "{} ports | {} endpoint groups | {} processes",
            ports.len(),
            groups.len(),
            owners.len()
        )?;
        for row in details {
            writeln!(out)?;
            for (k, v) in row.as_object().unwrap() {
                writeln!(
                    out,
                    "{k}: {}",
                    safe(
                        v.as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| v.to_string())
                            .as_str()
                    )
                )?;
            }
        }
        for tree in trees {
            writeln!(
                out,
                "Tree for {} ({})",
                safe(tree["Process"].as_str().unwrap_or("<unknown>")),
                tree["PID"]
            )?;
            for related in tree["Related"].as_array().unwrap() {
                writeln!(
                    out,
                    "{}{}: {} ({})",
                    "  ".repeat(related["Depth"].as_u64().unwrap() as usize),
                    related["Relation"].as_str().unwrap(),
                    safe(related["Process"].as_str().unwrap()),
                    related["PID"]
                )?;
            }
        }
    }
    out.flush()?;
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> Snapshot {
        let row = Endpoint {
            port: 8000,
            proto: "TCP",
            pid: 32,
            state: "Listen".into(),
            local: "127.0.0.1".into(),
            remote: String::new(),
            remote_port: 0,
            #[cfg(unix)]
            socket: 1,
        };
        let infos = BTreeMap::from([
            (
                31,
                Info {
                    name: "shell\rname".into(),
                    ..Info::default()
                },
            ),
            (
                row.pid,
                Info {
                    parent: Some(31),
                    name: "worker\x1b[2J".into(),
                    stem: "worker\x1b[2J".into(),
                    cmd: vec!["python".into(), "app\nnext.py".into()],
                    ..Info::default()
                },
            ),
        ]);
        (vec![row], infos)
    }

    #[test]
    fn text_output_escapes_process_names_and_commands_in_all_views() {
        let opts = Options {
            detail: true,
            tree: true,
            ..Options::default()
        };
        let mut out = Vec::new();
        show(&opts, &snapshot(), None, &mut out).unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(!out.contains(['\x1b', '\r']));
        assert!(out.contains(r"worker\u{1b}[2J"));
        assert!(out.contains(r"shell\rname"));
        assert!(
            out.lines()
                .any(|line| line.starts_with("CommandLine: ") && line.contains(r"app\nnext.py"))
        );
        assert!(!out.contains("app\nnext.py"));
    }

    #[test]
    fn json_tree_wraps_the_same_port_rows_and_keeps_metadata_lossless() {
        let mut opts = Options {
            json: true,
            ..Options::default()
        };
        let snapshot = snapshot();
        let mut out = Vec::new();
        show(&opts, &snapshot, None, &mut out).unwrap();
        let rows: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!(rows[0]["Process"], "worker\x1b[2J");

        opts.tree = true;
        out.clear();
        show(&opts, &snapshot, None, &mut out).unwrap();
        let tree: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(tree["Ports"], rows);
        assert_eq!(tree["Trees"][0]["PID"], 32);
        assert_eq!(tree["Trees"][0]["Related"][0]["Relation"], "Parent");
        assert_eq!(tree["Trees"][0]["Related"][0]["Process"], "shell\rname");
        assert!(tree.get("Opened").is_none());
        assert!(tree.get("Closed").is_none());
    }
}
