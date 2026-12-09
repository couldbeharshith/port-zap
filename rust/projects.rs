use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

#[cfg(windows)]
use std::path::{Component, Prefix};

#[cfg(target_os = "macos")]
#[path = "macos/path.rs"]
mod macos;

const MARKERS: &[&str] = &[
    ".git",
    "package.json",
    "pyproject.toml",
    "setup.py",
    "setup.cfg",
    "requirements.txt",
    "manage.py",
    "deno.json",
    "Cargo.toml",
    "go.mod",
];

fn absolute_local_candidate(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    #[cfg(windows)]
    return matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)));
    #[cfg(not(windows))]
    return true;
}

#[cfg(windows)]
pub fn local(path: &Path) -> io::Result<PathBuf> {
    if !absolute_local_candidate(path) {
        return Err(io::Error::other("unverified or non-local path"));
    }
    let real = fs::canonicalize(path)?;
    match real.components().next() {
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::VerbatimDisk(_)) => {
            Ok(PathBuf::from(
                real.to_str()
                    .and_then(|s| s.strip_prefix(r"\\?\"))
                    .ok_or_else(|| io::Error::other("ambiguous project path"))?,
            ))
        }
        _ => Err(io::Error::other("non-local project path")),
    }
}

#[cfg(not(windows))]
pub fn local(path: &Path) -> io::Result<PathBuf> {
    if !absolute_local_candidate(path) || path.to_str().is_none() {
        return Err(io::Error::other("unverified project path"));
    }
    let real = fs::canonicalize(path)?;
    if real.to_str().is_none() {
        return Err(io::Error::other("ambiguous project path"));
    }
    #[cfg(target_os = "macos")]
    macos::require_local_mount(&real)?;
    Ok(real)
}

fn home() -> Option<PathBuf> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    local(Path::new(&env::var_os(key)?)).ok()
}

pub fn project(path: &Path) -> io::Result<PathBuf> {
    let path = local(path)?;
    let home = home();
    for folder in path.ancestors() {
        if folder.parent().is_none() || home.as_deref() == Some(folder) {
            break;
        }
        for marker in MARKERS {
            if folder.join(marker).try_exists()? {
                return Ok(folder.to_owned());
            }
        }
    }
    Ok(path)
}

fn git_root(path: &Path) -> io::Result<Option<&Path>> {
    for folder in path.ancestors() {
        if folder.join(".git").try_exists()? {
            return Ok(Some(folder));
        }
    }
    Ok(None)
}

pub fn in_scope(target: &Path, scope: &Path) -> io::Result<bool> {
    Ok(target == scope || (target.starts_with(scope) && git_root(target)? == Some(scope)))
}

pub fn app_project(cwd: &Path, argv: &[String]) -> io::Result<PathBuf> {
    let root = project(cwd)?;
    if root.parent().is_none() {
        return Err(io::Error::other("shared working directory"));
    }
    #[cfg(windows)]
    for key in [
        "USERPROFILE",
        "SystemRoot",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
        "LOCALAPPDATA",
        "APPDATA",
    ] {
        if let Some(base) = env::var_os(key) {
            let base = local(Path::new(&base))?;
            if root == base || (key != "USERPROFILE" && root.starts_with(base)) {
                return Err(io::Error::other("shared working directory"));
            }
        }
    }
    #[cfg(not(windows))]
    if home().as_ref() == Some(&root)
        || [
            "/System",
            "/Library",
            "/Applications",
            "/usr",
            "/bin",
            "/sbin",
            "/opt/homebrew",
        ]
        .iter()
        .any(|dir| root.starts_with(dir))
    {
        return Err(io::Error::other("shared working directory"));
    }
    let checkout = git_root(&root)?;
    for (index, arg) in argv.iter().enumerate().skip(1) {
        let (option, value) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(k, v)| (k, Some(v)));
        let override_dir = matches!(
            option,
            "--app-dir" | "--directory" | "--root" | "--cwd" | "--chdir" | "--reload-dir"
        );
        let raw = if override_dir {
            value
                .or_else(|| argv.get(index + 1).map(String::as_str))
                .filter(|s| !s.is_empty())
                .ok_or_else(|| io::Error::other("incomplete directory argument"))?
        } else {
            if arg.starts_with('-')
                || (cfg!(windows) && arg.contains(':') && arg.as_bytes().get(1) != Some(&b':'))
            {
                continue;
            }
            arg
        };
        let path = cwd.join(raw);
        if !absolute_local_candidate(&path) {
            return Err(io::Error::other("unverified or non-local path"));
        }
        if !override_dir && !path.try_exists()? {
            continue;
        }
        let real = local(&path)?;
        let directory = if real.is_dir() {
            real.as_path()
        } else {
            real.parent()
                .ok_or_else(|| io::Error::other("missing parent"))?
        };
        if !real.starts_with(&root)
            || git_root(directory)? != checkout
            || (real.is_dir() && project(directory)? != root)
        {
            return Err(io::Error::other(
                "server command references another project",
            ));
        }
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn git_scope_includes_packages_but_excludes_nested_checkouts() {
        let temp = tempfile::tempdir_in(".").unwrap();
        let repo = local(&env::current_dir().unwrap().join(temp.path())).unwrap();
        fs::create_dir(repo.join(".git")).unwrap();
        let package = repo.join("frontend");
        let nested = package.join("nested");
        fs::create_dir_all(&nested).unwrap();
        fs::write(package.join("package.json"), "{}").unwrap();
        fs::write(nested.join(".git"), "").unwrap();
        assert_eq!(project(&package).unwrap(), package);
        assert!(in_scope(&package, &repo).unwrap());
        assert!(!in_scope(&nested, &repo).unwrap());
        assert!(!in_scope(&repo.with_file_name("neighbor"), &repo).unwrap());
    }

    #[test]
    fn rejects_framework_entry_in_nested_checkout() {
        let temp = tempfile::tempdir_in(".").unwrap();
        let repo = local(&env::current_dir().unwrap().join(temp.path())).unwrap();
        fs::create_dir_all(repo.join("nested/.git")).unwrap();
        fs::write(repo.join(".git"), "").unwrap();
        fs::write(repo.join("nested/main.py"), "").unwrap();
        let cmd = ["python", "-m", "fastapi", "dev", "nested/main.py"].map(String::from);
        assert!(
            app_project(&repo, &cmd)
                .unwrap_err()
                .to_string()
                .contains("another project")
        );
    }
}
