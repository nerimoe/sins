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
//! State `look` (an event): somebody has something else for the programs now, and `launch` runs
//! the hook again.

use crate::{service, Flow, HookCtx, Result};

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

    /// Has the hook run again, now that this plugin has something else for the programs. Nothing
    /// happens to a program that runs.
    pub fn look_again(&self) -> Result<()> {
        self.state("look")?.set(&[]);
        Ok(())
    }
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
    fn a_program_is_its_path_and_its_file() {
        let program = Program { path: r"D:\my game\bin\chusanApp.exe", file: b"MZ\n\0\n" };
        assert_eq!(Program::decode(&program.encode()), Some(program));
        assert_eq!(program.name(), "chusanApp.exe");
        assert_eq!(Program::decode(b"no file"), None);
    }
}
