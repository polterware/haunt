//! The database file the CLI uses, and its path helpers.
//! needs: the default database and absolute, cleaned paths.

use std::env;
use std::io;
use std::path::Path;

/// The database shared with the Desktop: `<user data dir>/haunt/local.db`
/// (canonicalized, so the `polterware` data directory alias names the same
/// file), or the `POLTERWARE_DB` override.
pub fn default_db() -> String {
    resolve_db_path(
        crate::platform::env::var_os("POLTERWARE_DB").filter(|p| !p.is_empty()),
        crate::platform::user_data_dir,
    )
}

fn resolve_db_path(
    path: Option<std::ffi::OsString>,
    data_dir: impl FnOnce() -> std::path::PathBuf,
) -> String {
    let path = path
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| data_dir().join("local.db"));
    crate::platform::canonical_db_path(path)
        .to_string_lossy()
        .into_owned()
}

/// Go's `os.UserConfigDir`.
pub fn user_config_dir() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        // macOS keeps app data in Application Support and ignores XDG.
        let home = home_dir()?;
        Some(path_join(&home, "Library/Application Support"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        if let Some(xdg) = env::var_os("XDG_CONFIG_HOME") {
            let xdg = xdg.to_string_lossy().into_owned();
            if xdg.starts_with('/') {
                return Some(clean(&xdg));
            }
        }
        let home = home_dir()?;
        Some(path_join(&home, ".config"))
    }
}

/// Go's `os.UserHomeDir`.
pub fn home_dir() -> Option<String> {
    env::var_os("HOME")
        .map(|home| home.to_string_lossy().into_owned())
        .filter(|home| !home.is_empty())
}

/// Go's `filepath.Abs`: an absolute path cleaned, or the working directory
/// joined with `path` and cleaned. It never resolves symlinks.
pub fn abs(path: &str) -> io::Result<String> {
    if Path::new(path).is_absolute() {
        return Ok(clean(path));
    }
    let cwd = env::current_dir()?;
    Ok(clean(&format!("{}/{}", cwd.to_string_lossy(), path)))
}

/// Go's `filepath.Join` for the two-segment joins this package makes.
pub fn path_join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        return clean(name);
    }
    clean(&format!("{dir}/{name}"))
}

/// Go's `filepath.Clean`: lexical only, so `a/../b` becomes `b` without
/// touching the disk.
pub fn clean(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => continue,
            ".." => {
                if matches!(parts.last(), Some(last) if *last != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            part => parts.push(part),
        }
    }
    let joined = parts.join("/");
    match (absolute, joined.is_empty()) {
        (true, true) => "/".to_string(),
        (true, false) => format!("/{joined}"),
        (false, true) => ".".to_string(),
        (false, false) => joined,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn database_override_skips_user_data_resolution() {
        let db = resolve_db_path(Some("/tmp/custom.db".into()), || {
            panic!("must not migrate default data")
        });
        assert_eq!(
            db,
            crate::platform::canonical_db_path("/tmp/custom.db")
                .to_string_lossy()
                .into_owned()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_data_directory_resolves_to_its_target() {
        let root = tempfile::tempdir().expect("temp dir");
        let real = root.path().join("haunt");
        let alias = root.path().join("polterware");
        std::fs::create_dir_all(&real).expect("real dir");
        std::os::unix::fs::symlink(&real, &alias).expect("symlink");
        let db = resolve_db_path(None, || alias.clone());
        let expected = crate::platform::canonical_db_path(real.join("local.db"))
            .to_string_lossy()
            .into_owned();
        assert_eq!(db, expected);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_uses_application_support() {
        let dir = user_config_dir().expect("config dir");
        assert!(dir.ends_with("Library/Application Support"), "{dir}");
    }

    #[test]
    fn paths_are_cleaned_like_go() {
        assert_eq!(clean(""), ".");
        assert_eq!(clean("."), ".");
        assert_eq!(clean("/"), "/");
        assert_eq!(clean("/tmp//a/./b/../c"), "/tmp/a/c");
        assert_eq!(clean("../a"), "../a");
        assert_eq!(clean("a/../../b"), "../b");
        assert_eq!(path_join("", ".config"), ".config");
        assert_eq!(path_join("/tmp", "local.db"), "/tmp/local.db");
        assert_eq!(path_join("", "local.db"), "local.db");
    }

    #[test]
    fn absolute_paths_are_resolved_against_the_working_directory() {
        assert_eq!(abs("/tmp/./x.db").expect("abs"), "/tmp/x.db");
        let cwd = env::current_dir().expect("cwd");
        assert_eq!(
            abs("data/local.db").expect("abs"),
            clean(&format!("{}/data/local.db", cwd.to_string_lossy()))
        );
    }
}
