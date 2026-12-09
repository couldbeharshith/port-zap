use crate::projects::{local, project};
use std::path::Path;
pub fn python(name: &str) -> bool {
    if name == "py" {
        return true;
    }
    let Some(version) = name.strip_prefix("python") else {
        return false;
    };
    let version = version.strip_suffix('w').unwrap_or(version);
    version.is_empty()
        || version
            .split('.')
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}
pub fn node(name: &str) -> bool {
    matches!(name, "node" | "nodejs")
}
fn py_flag(s: &str) -> bool {
    matches!(s, "-u" | "-B" | "-O" | "-OO" | "-I" | "-E" | "-s")
}
pub fn worker(cmd: &[String], _parent: u32) -> bool {
    let mut args = cmd.iter().skip(1).skip_while(|s| py_flag(s));
    if args.next().map(String::as_str) != Some("-c") {
        return false;
    }
    let Some(code) = args.next() else {
        return false;
    };
    #[cfg(windows)]
    let bootstrap = code
        .strip_prefix(&format!(
            "from multiprocessing.spawn import spawn_main; spawn_main(parent_pid={_parent}, pipe_handle="
        ))
        .and_then(|s| s.strip_suffix(')'))
        .is_some_and(is_fd);
    #[cfg(not(windows))]
    let bootstrap = code
        .strip_prefix("from multiprocessing.spawn import spawn_main; spawn_main(tracker_fd=")
        .and_then(|s| s.strip_suffix(')'))
        .and_then(|s| s.split_once(", pipe_handle="))
        .is_some_and(|(tracker, pipe)| is_fd(tracker) && is_fd(pipe));
    bootstrap
        && args.next().map(String::as_str) == Some("--multiprocessing-fork")
        && args.next().is_none()
}

fn is_fd(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(target_os = "macos")]
pub fn resource_tracker(cmd: &[String]) -> bool {
    let mut args = cmd.iter().skip(1).skip_while(|s| py_flag(s));
    args.next().is_some_and(|arg| arg == "-c")
        && args.next().is_some_and(|code| {
            code.strip_prefix("from multiprocessing.resource_tracker import main;main(")
                .and_then(|s| s.strip_suffix(')'))
                .is_some_and(is_fd)
        })
        && args.next().is_none()
}
pub fn app(name: &str, cmd: &[String], cwd: Option<&Path>) -> Option<&'static str> {
    let cwd = cwd?;
    let mut args = cmd.get(1..)?;
    let mut module = name;
    let mut entry = None;
    if node(name) || python(name) {
        while args.first().is_some_and(|s| {
            if node(name) {
                matches!(
                    s.as_str(),
                    "--enable-source-maps"
                        | "--watch"
                        | "--no-warnings"
                        | "--inspect"
                        | "--inspect-brk"
                )
            } else {
                py_flag(s)
            }
        }) {
            args = &args[1..];
        }
        match args {
            [flag, m, rest @ ..] if python(name) && flag == "-m" => {
                module = m;
                args = rest;
            }
            [script, rest @ ..] if !script.starts_with('-') => {
                entry = Some(script);
                args = rest;
            }
            _ => return None,
        }
    } else if !matches!(
        name,
        "uvicorn" | "fastapi" | "flask" | "django-admin" | "hypercorn" | "gunicorn"
    ) {
        return None;
    }
    let first = args.first().map(String::as_str);
    match module {
        "uvicorn"
            if args.iter().any(|s| {
                s.split_once(':').is_some_and(|(a, b)| {
                    [a, b].iter().all(|s| {
                        !s.is_empty()
                            && s.chars()
                                .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
                    })
                })
            }) =>
        {
            return Some("Uvicorn/FastAPI");
        }
        "fastapi" if matches!(first, Some("dev" | "run")) => return Some("Uvicorn/FastAPI"),
        "flask" if args.iter().any(|s| s == "run") => return Some("Flask"),
        "django" | "django-admin" if first == Some("runserver") => return Some("Django"),
        "http.server" => return Some("Python HTTP server"),
        "hypercorn" | "gunicorn" if args.iter().any(|s| s.contains(':')) => {
            return Some(if module == "hypercorn" {
                "Hypercorn"
            } else {
                "Gunicorn"
            });
        }
        _ => {}
    }
    let entry = local(&cwd.join(entry?)).ok()?;
    let root = project(cwd).ok()?;
    if !entry.is_file() || !entry.starts_with(&root) {
        return None;
    }
    let path = entry.to_str()?;
    #[cfg(windows)]
    let path = path.replace('\\', "/").to_lowercase();
    if node(name) {
        if path.ends_with("/node_modules/vite/bin/vite.js")
            && first.is_none_or(|s| matches!(s, "dev" | "serve" | "preview") || s.starts_with('-'))
        {
            return Some("Vite");
        }
        if path.ends_with("/node_modules/next/dist/server/lib/start-server.js")
            || path.ends_with("/node_modules/next/dist/bin/next")
                && first.is_none_or(|s| matches!(s, "dev" | "start") || s.starts_with('-'))
        {
            return Some("Next.js");
        }
    }
    if path.split('/').any(|s| {
        matches!(
            s,
            "node_modules" | "site-packages" | ".venv" | "venv" | ".vscode" | "extensions"
        )
    }) || project(entry.parent()?).ok()? != root
    {
        return None;
    }
    if !node(name) && path.ends_with("/manage.py") && first == Some("runserver") {
        return Some("Django");
    }
    if !matches!(
        entry.file_stem()?.to_str()?.to_lowercase().as_str(),
        "app" | "main" | "server" | "index"
    ) {
        return None;
    }
    match (
        node(name),
        entry.extension()?.to_str()?.to_lowercase().as_str(),
    ) {
        (true, "js" | "cjs" | "mjs" | "ts") => Some("Node app"),
        (false, "py") => Some("Python app"),
        _ => None,
    }
}
pub fn shared(name: &str) -> Option<&'static str> {
    Some(match name {
        "postgres" | "postmaster" => "PostgreSQL",
        "redis-server" | "redis" | "memurai" => "Redis",
        "mongo" | "mongod" | "mongos" => "MongoDB",
        "mysqld" | "mariadbd" => "MySQL",
        "docker" | "dockerd" | "docker-proxy" | "vpnkit" => "Docker",
        s if s.starts_with("com.docker.") => "Docker",
        "nginx" | "httpd" | "caddy" | "traefik" => "Web server",
        "prometheus" | "grafana-server" | "grafana" | "qdrant" | "influxd" | "mailpit"
        | "minio" => "Dev service",
        _ => return None,
    })
}
pub fn label(name: &str, cmd: &[String]) -> &'static str {
    if let Some(s) = shared(name) {
        return s;
    }
    if node(name) {
        return "Node.js";
    }
    if python(name)
        || matches!(
            name,
            "uv" | "uvx"
                | "uvicorn"
                | "fastapi"
                | "flask"
                | "django-admin"
                | "gunicorn"
                | "hypercorn"
        )
    {
        if matches!(name, "uvicorn" | "fastapi")
            || cmd.iter().skip(1).any(|s| {
                Path::new(s)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| {
                        matches!(
                            n.to_ascii_lowercase().as_str(),
                            "uvicorn" | "fastapi" | "uvicorn.exe" | "fastapi.exe"
                        )
                    })
            })
        {
            return "Uvicorn/FastAPI";
        }
        return if python(name) {
            "Python"
        } else {
            "Python runtime"
        };
    }
    match name {
        "bun" | "deno" => "JS runtime",
        "dotnet" | "iisexpress" | "php" | "ruby" | "cargo" | "go" => "Dev runtime",
        "java" | "javaw"
            if cmd.iter().any(|s| {
                ["kafka", "spring-boot", "gradle", "maven", "elasticsearch"]
                    .iter()
                    .any(|word| s.to_lowercase().contains(word))
            }) =>
        {
            "Java dev service"
        }
        _ => "",
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arbitrary_arguments_are_not_entry_points() {
        let cwd = std::env::current_dir().unwrap();
        for args in [
            ["python", "worker.py", "uvicorn"],
            ["node", "-e", "vite"],
            ["python", "-c", "print('flask run')"],
        ] {
            assert_eq!(app(args[0], &args.map(String::from), Some(&cwd)), None);
        }
    }
    #[test]
    fn exact_reload_parent() {
        #[cfg(windows)]
        let bootstrap = "from multiprocessing.spawn import spawn_main; spawn_main(parent_pid=123, pipe_handle=52)";
        #[cfg(not(windows))]
        let bootstrap = "from multiprocessing.spawn import spawn_main; spawn_main(tracker_fd=3, pipe_handle=52)";
        let mut cmd = ["python", "-B", "-c", bootstrap, "--multiprocessing-fork"]
            .map(String::from)
            .to_vec();
        assert!(worker(&cmd, 123));
        #[cfg(windows)]
        assert!(!worker(&cmd, 12));
        cmd.push("extra".into());
        assert!(!worker(&cmd, 123));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn tracker_requires_exact_python_bootstrap() {
        let args = [
            "python3",
            "-c",
            "from multiprocessing.resource_tracker import main;main(5)",
        ]
        .map(String::from);
        assert!(resource_tracker(&args));
        assert!(!worker(&args, 123));
        assert!(!resource_tracker(&args[..2]));
    }
}
