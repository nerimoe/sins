//! Files that are only there while sins runs, for what a game has to find as a file.

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A folder that goes when this does, or when sins starts the next time if it has crashed.
pub struct Folder {
    dir: PathBuf,
    /// Nobody else can open it while it is open here: so the folder is in use.
    lock: Option<File>,
    count: usize,
}

const LOCK: &str = "in use";

impl Folder {
    /// One in `%LOCALAPPDATA%\sins\files`.
    pub fn new() -> std::io::Result<Self> {
        let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
        Self::new_in(&base.join("sins").join("files"))
    }

    fn new_in(all: &Path) -> std::io::Result<Self> {
        for left in std::fs::read_dir(all).into_iter().flatten().flatten() {
            // One without a lock is being made right now, or has been cleared before.
            if std::fs::remove_file(left.path().join(LOCK)).is_ok() {
                let _ = std::fs::remove_dir_all(left.path());
            }
        }
        let dir = (0..)
            .map(|n| all.join(format!("{}-{n}", std::process::id())))
            .find(|dir| !dir.exists())
            .expect("there is no end of names");
        std::fs::create_dir_all(&dir)?;
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(dir.join(LOCK))?;
        Ok(Self { dir, lock: Some(lock), count: 0 })
    }

    /// A file called `name` with `data` in it.
    pub fn add(&mut self, name: &str, data: &[u8]) -> std::io::Result<PathBuf> {
        // Files of one name come from different folders.
        let dir = self.dir.join(self.count.to_string());
        self.count += 1;
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(name);
        std::fs::write(&path, data).map(|()| path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // A game that has just been ended may hold them for a moment. What stays then goes the
        // next time.
        let files = (0..self.count).map(|n| self.dir.join(n.to_string()));
        for dir in files {
            for _ in 0..20 {
                if std::fs::remove_dir_all(&dir).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        self.lock = None;
        if std::fs::read_dir(&self.dir).is_ok_and(|left| left.count() == 1) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_of_others_is_cleared_and_what_they_use_is_not() {
        let all = std::env::temp_dir().join(format!("sins_files_{}", std::process::id()));
        let mut first = Folder::new_in(&all).unwrap();
        let (a, b) = (first.add("x.dll", b"1").unwrap(), first.add("x.dll", b"2").unwrap());
        assert_eq!(
            (std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()),
            (vec![b'1'], vec![b'2'])
        );
        assert_eq!(a.file_name(), b.file_name());
        // One of a sins that crashed.
        let left = all.join("1-0");
        std::fs::create_dir_all(left.join("0")).unwrap();
        std::fs::write(left.join(LOCK), "").unwrap();
        std::fs::write(left.join("0").join("y.dll"), "").unwrap();

        let second = Folder::new_in(&all).unwrap();
        assert!(a.exists() && b.exists() && !left.exists());
        let (one, two) = (first.dir.clone(), second.dir.clone());
        assert_ne!(one, two);
        drop((first, second));
        assert!(!one.exists() && !two.exists());
        std::fs::remove_dir_all(&all).unwrap();
    }
}
