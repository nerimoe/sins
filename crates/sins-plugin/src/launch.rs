//! The service `launch`, for plugins that say what runs in place of the file of a program of a
//! game. The files of the game stay as they are.
//!
//! Its hook `program` is run with a [`Program`] right before the program starts, and when sins is
//! being set up, so that a plugin can say what it has for it. Each plugin gets the program as the
//! one before has left it, and what the last one leaves is what runs. So it is with other files that
//! the game reads, such as DLLs of a game made with Unity, once a plugin has named them in the
//! state `files`, one path per line ([`Launch::set_files`]). One that others build on,
//! as it says what the file really is, attaches early ([`Launch::on_program_early`]).
//!
//! What has to run in the game itself is a DLL of its kind, x86 or x64, which `launch` loads into the
//! game before that runs: a file that is there, or one that a plugin has in itself ([`extract`]). The
//! plugin names it with [`Launch::set_game_dlls`].
//!
//! State `look` (an event): somebody has something else for the programs now, and `launch` runs
//! the hook again.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use crate::{service, Error, Flow, HookCtx, Result};

service! {
    /// Starts the game. See [`Launch::on_program`].
    pub struct Launch("launch");
}

/// A program of the game, or another file that a plugin has named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Program<'a> {
    /// Its file, as an absolute path.
    pub path: &'a str,
    /// All of it, as its file has it, or would have it.
    pub file: &'a [u8],
}

impl<'a> Program<'a> {
    /// From the path, a line feed and the file.
    pub fn decode(data: &'a [u8]) -> Option<Self> {
        let end = data.iter().position(|byte| *byte == b'\n')?;
        Some(Self { path: std::str::from_utf8(&data[..end]).ok()?, file: &data[end + 1..] })
    }

    pub fn encode(&self) -> Vec<u8> {
        [self.path.as_bytes(), b"\n", self.file].concat()
    }

    /// The name of its file, such as `chusanApp.exe`.
    pub fn name(&self) -> &'a str {
        self.path.rsplit(['\\', '/']).next().unwrap_or(self.path)
    }
}

impl Launch {
    /// `f` changes a program, and says what it is then, as a whole file, or `None` if it leaves it
    /// as it is.
    pub fn on_program<F>(&self, f: F) -> Result<()>
    where
        F: Fn(&Program) -> Option<Vec<u8>> + Send + Sync + 'static,
    {
        self.hook("program")?.attach(change(f))?;
        // It may be that `launch` knows its programs already.
        self.look_again()
    }

    /// Same, but before all that is attached with [`Self::on_program`], by whichever plugin: for
    /// what the file really is, such as a program that comes packed or encrypted. The others
    /// then get that.
    pub fn on_program_early<F>(&self, f: F) -> Result<()>
    where
        F: Fn(&Program) -> Option<Vec<u8>> + Send + Sync + 'static,
    {
        self.hook("program")?.attach_early(change(f))?;
        self.look_again()
    }

    /// Has the game find what plugins make of these `files`, by [`Self::on_program`] and the like,
    /// when it opens them, or has Windows load them as a DLL (`LoadLibrary`). A DLL that a program
    /// cannot start without is loaded by Windows before sins is there, and stays as it is. They
    /// replace what this plugin has named before.
    pub fn set_files(&self, files: &[&str]) -> Result<()> {
        self.state("files")?.set(files.join("\n").as_bytes());
        self.look_again()
    }

    /// Has `launch` load these DLLs into the game when it starts, before anything of the game has
    /// run. Only those of the kind of the game are, x86 or x64. They replace what this plugin has
    /// named before, and go with it. See [`extract`] for one that the plugin has in itself.
    pub fn set_game_dlls(&self, dlls: &[impl AsRef<Path>]) -> Result<()> {
        let paths: Vec<_> = dlls.iter().map(|dll| dll.as_ref().to_string_lossy()).collect();
        self.state("game_dlls")?.set(paths.join("\n").as_bytes());
        Ok(())
    }

    /// Has the hook run again, now that this plugin has something else for the programs. Nothing
    /// happens to a program that runs.
    pub fn look_again(&self) -> Result<()> {
        self.state("look")?.set(&[]);
        Ok(())
    }
}

/// A file with `dll` in it, as Windows loads code from nowhere else:
/// `%LOCALAPPDATA%\sins\<name>-<what it is>.dll`. `name` is the plugin's own, such as what it is
/// called. Files of that name with other DLLs, such as that of an earlier version, are removed.
pub fn extract(name: &str, dll: &[u8]) -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    extract_to(&base.join("sins"), name, dll)
}

fn extract_to(dir: &Path, name: &str, dll: &[u8]) -> Result<PathBuf> {
    let mut hasher = DefaultHasher::new();
    dll.hash(&mut hasher);
    let path = dir.join(format!("{name}-{:016x}.dll", hasher.finish()));

    // Never trust a file that merely has the right name.
    if std::fs::read(&path).ok().as_deref() != Some(dll) {
        // Renamed into place, as another sins.exe may be doing the same right now.
        let temp = dir.join(format!("{name}-{}.tmp", std::process::id()));
        std::fs::create_dir_all(dir)
            .and_then(|()| std::fs::write(&temp, dll))
            .and_then(|()| std::fs::rename(&temp, &path))
            .or_else(|e| match std::fs::read(&path) {
                Ok(bytes) if bytes == dll => Ok(()),
                _ => Err(Error(format!("cannot write {}: {e}", path.display()))),
            })?;
    }
    let of_this_name = |file: &str| {
        let what = file.strip_prefix(name).and_then(|rest| rest.strip_prefix('-'));
        let what = what.and_then(|rest| rest.strip_suffix(".dll"));
        what.is_some_and(|what| what.len() == 16 && what.bytes().all(|c| c.is_ascii_hexdigit()))
    };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if of_this_name(&entry.file_name().to_string_lossy()) && entry.path() != path {
            // Fails if a game is still using it.
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(path)
}

fn change<F>(f: F) -> impl Fn(&mut HookCtx<'_>) -> Flow + Send + Sync + 'static
where
    F: Fn(&Program) -> Option<Vec<u8>> + Send + Sync + 'static,
{
    move |ctx| {
        if let Some(program) = Program::decode(ctx.data()) {
            if let Some(file) = f(&program) {
                ctx.set(&Program { file: &file, ..program }.encode());
            }
        }
        Flow::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dll_is_in_a_file_of_its_own_and_the_one_before_is_gone() {
        let dir = std::env::temp_dir().join(format!("sins_extract_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let other = extract_to(&dir, "mine-too", b"of another").unwrap();
        let old = extract_to(&dir, "mine", b"old").unwrap();
        assert_eq!(extract_to(&dir, "mine", b"old").unwrap(), old);
        // Somebody has put something else there.
        std::fs::write(&old, b"else").unwrap();
        assert_eq!(std::fs::read(extract_to(&dir, "mine", b"old").unwrap()).unwrap(), b"old");
        let new = extract_to(&dir, "mine", b"new").unwrap();
        assert_eq!(std::fs::read(&new).unwrap(), b"new");
        assert!(!old.exists() && other.exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_program_is_its_path_and_its_file() {
        let program = Program { path: r"D:\my game\bin\chusanApp.exe", file: b"MZ\n\0\n" };
        assert_eq!(Program::decode(&program.encode()), Some(program));
        assert_eq!(program.name(), "chusanApp.exe");
        assert_eq!(Program::decode(b"no file"), None);
    }
}
