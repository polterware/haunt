pub mod coreclient;
pub mod db;
pub mod env;

use std::path::{Path, PathBuf};

/// The canonical path of a database: symlinks are followed when the file or its
/// parent directory exists, and the path itself is returned when neither does.
/// The installed `polterware` data directory symlinks to `haunt`, so both names
/// must resolve to one database.
pub fn canonical_db_path(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    if let Some(parent) = path.parent()
        && let Ok(canonical) = std::fs::canonicalize(parent)
        && let Some(name) = path.file_name()
    {
        return canonical.join(name);
    }
    path.to_path_buf()
}

/// Whether `a` and `b` name the same database file.
pub fn same_database(a: impl AsRef<Path>, b: impl AsRef<Path>) -> bool {
    canonical_db_path(a) == canonical_db_path(b)
}

fn canonical_or(path: PathBuf) -> PathBuf {
    std::fs::canonicalize(&path).unwrap_or(path)
}

/// Resolve and migrate the application's user data directory.
pub fn user_data_dir() -> std::path::PathBuf {
    #[cfg(test)]
    {
        return std::env::temp_dir().join("haunt-core-test");
    }
    #[cfg(not(test))]
    {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        user_data_dir_in(&home)
    }
}

/// Resolve and migrate the application data directory beneath `home`.
pub fn user_data_dir_in(home: &std::path::Path) -> std::path::PathBuf {
    #[cfg(target_os = "macos")]
    let parent = home.join("Library/Application Support");
    #[cfg(not(target_os = "macos"))]
    #[cfg(not(test))]
    let parent = std::env::var_os("XDG_DATA_HOME")
        .filter(|p| std::path::Path::new(p).is_absolute())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    #[cfg(all(not(target_os = "macos"), test))]
    let parent = home.join(".local/share");
    let old = parent.join("polterware");
    let new = parent.join("haunt");
    // The catalog name is `haunt` whatever the binary is called, and a
    // symlinked data directory resolves to the one place it points at.
    canonical_or(migrate_data_dir(&old, &new))
}

fn migrate_data_dir(old: &std::path::Path, new: &std::path::Path) -> std::path::PathBuf {
    use std::fs;
    if new.exists() {
        return new.to_path_buf();
    }
    if fs::symlink_metadata(old).is_ok_and(|m| m.file_type().is_symlink()) {
        let _ = fs::create_dir_all(new);
        return new.to_path_buf();
    }
    if old.exists() {
        if let Some(parent) = new.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match fs::rename(old, new) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    let _ = std::os::unix::fs::symlink(new, old);
                }
                return new.to_path_buf();
            }
            Err(error) => {
                if new.exists() {
                    return new.to_path_buf();
                }
                eprintln!(
                    "warning: could not migrate {} to {}: {error}",
                    old.display(),
                    new.display()
                );
                if fs::metadata(old).is_ok_and(|m| m.is_dir()) && !new.exists() {
                    return old.to_path_buf();
                }
                if new.exists() {
                    return new.to_path_buf();
                }
                let _ = fs::create_dir_all(new);
                return new.to_path_buf();
            }
        }
    }
    let _ = fs::create_dir_all(new);
    new.to_path_buf()
}

#[cfg(test)]
mod data_dir_tests {
    use super::{migrate_data_dir, user_data_dir_in};
    use std::fs;

    fn paths() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("polterware");
        let new = root.path().join("haunt");
        (root, old, new)
    }

    #[test]
    fn fresh_install_creates_new_directory() {
        let (_root, old, new) = paths();
        assert_eq!(migrate_data_dir(&old, &new), new);
        assert!(new.is_dir());
    }

    #[test]
    fn user_data_dir_in_migrates_only_under_given_home() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let old = if cfg!(target_os = "macos") {
            home.join("Library/Application Support/polterware")
        } else {
            home.join(".local/share/polterware")
        };
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("marker"), b"safe").unwrap();
        let result = user_data_dir_in(home);
        assert!(result.join("marker").exists());
    }

    #[test]
    fn old_directory_moves_and_leaves_symlink() {
        let (_root, old, new) = paths();
        fs::create_dir(&old).unwrap();
        fs::write(old.join("local.db"), b"data").unwrap();
        assert_eq!(migrate_data_dir(&old, &new), new);
        assert_eq!(fs::read(new.join("local.db")).unwrap(), b"data");
        assert!(fs::symlink_metadata(old).unwrap().file_type().is_symlink());
    }

    #[test]
    fn new_directory_wins_without_touching_old() {
        let (_root, old, new) = paths();
        fs::create_dir(&old).unwrap();
        fs::write(old.join("marker"), b"old").unwrap();
        fs::create_dir(&new).unwrap();
        assert_eq!(migrate_data_dir(&old, &new), new);
        assert_eq!(fs::read(old.join("marker")).unwrap(), b"old");
    }

    #[test]
    fn new_directory_appearing_after_failed_rename_wins() {
        let (_root, old, new) = paths();
        fs::create_dir(&old).unwrap();
        fs::remove_dir(&old).unwrap();
        fs::create_dir(&new).unwrap();
        assert_eq!(migrate_data_dir(&old, &new), new);
        assert!(!old.exists());
    }

    #[cfg(unix)]
    #[test]
    fn old_symlink_to_new_is_a_noop() {
        let (_root, old, new) = paths();
        fs::create_dir(&new).unwrap();
        std::os::unix::fs::symlink(&new, &old).unwrap();
        assert_eq!(migrate_data_dir(&old, &new), new);
    }

    #[cfg(unix)]
    #[test]
    fn user_data_dir_in_resolves_a_symlinked_data_directory() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let parent = if cfg!(target_os = "macos") {
            home.join("Library/Application Support")
        } else {
            home.join(".local/share")
        };
        fs::create_dir_all(&parent).unwrap();
        let target = parent.join("real-haunt");
        fs::create_dir_all(&target).unwrap();
        std::os::unix::fs::symlink(&target, parent.join("haunt")).unwrap();
        assert_eq!(
            user_data_dir_in(home),
            fs::canonicalize(&target).expect("canonical target")
        );
    }
}
pub mod errors;
pub mod events;
pub mod ids;
pub mod json;
pub mod observability;
pub mod resilience;
pub mod runstate;
