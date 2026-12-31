//! The service `launch`, for plugins that have to do with the programs of a game: what a program
//! is that comes packed, and what of it is to be another when it runs. The files of the game stay
//! as they are.
//!
//! Its two hooks are run with a [`Program`], first when `launch` knows what it is going to start,
//! so that a plugin can say what it has for it, and again right before the program starts. What
//! they make of it then is what runs.
//! - `unpack`: what a program is that is packed. Whoever knows says so, and nobody else is asked:
//!   plugins of others come before those of sins.
//! - `program`: the program itself, unpacked. Each plugin gets it as the one before has left it.
//!
//! State `look` (an event): somebody has something else for the programs now, and `launch` runs
//! both hooks again.

use crate::{service, Flow, Result};

service! {
    /// Starts the game. See [`Launch::on_program`].
    pub struct Launch("launch");
}

/// A program of the game.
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
    /// `f` says what a program is that is packed, as a whole file, or `None` if it does not know
    /// the program, or the program is not packed.
    pub fn on_unpack<F>(&self, f: F) -> Result<()>
    where
        F: Fn(&Program) -> Option<Vec<u8>> + Send + Sync + 'static,
    {
        self.on("unpack", Flow::Stop, f)
    }

    /// `f` changes a program, and says what it is then, as a whole file that is as large in
    /// memory as it was, or `None` if it leaves it as it is.
    pub fn on_program<F>(&self, f: F) -> Result<()>
    where
        F: Fn(&Program) -> Option<Vec<u8>> + Send + Sync + 'static,
    {
        self.on("program", Flow::Continue, f)
    }

    fn on<F>(&self, hook: &str, then: Flow, f: F) -> Result<()>
    where
        F: Fn(&Program) -> Option<Vec<u8>> + Send + Sync + 'static,
    {
        self.hook(hook)?.attach(move |ctx| {
            let Some(program) = Program::decode(ctx.data()) else { return Flow::Continue };
            let Some(file) = f(&program) else { return Flow::Continue };
            ctx.set(&Program { file: &file, ..program }.encode());
            then
        })?;
        // It may be that `launch` knows its programs already.
        self.look_again()
    }

    /// Has the hooks run again, now that this plugin has something else for the programs. Nothing
    /// happens to a program that runs.
    pub fn look_again(&self) -> Result<()> {
        self.state("look")?.set(&[]);
        Ok(())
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
