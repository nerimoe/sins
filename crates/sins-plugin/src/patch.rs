//! The service `patch`, for plugins that need patches of the game to be on or off, such as one for a
//! server that does without TLS. Which patches there are is up to the patch files of the user.

use crate::settings::{Raw, Value};
use crate::{err, service, Result};

service! {
    /// The patches of the game. See [`Patch::set`].
    pub struct Patch("patch");
}

impl Patch {
    /// How this plugin needs patches to be: each is its key as `[patch.set]` of the config has it,
    /// such as `chusanapp_no_tls`, and `true` or `false`, or its number. What the user says counts
    /// before this, and this before what a patch file says by itself. One that is not there, or
    /// that does not fit the game, is only mentioned in the log. They replace what this plugin has
    /// set before, and are gone when it stops. Say so as the plugin starts: a program gets its
    /// patches as it starts.
    pub fn set<T: Value>(&self, patches: &[(&str, T)]) -> Result<()> {
        let mut lines = Vec::new();
        for (key, to) in patches {
            lines.push(match to.to_raw() {
                Raw::Bool(on) => format!("{key} = {on}"),
                Raw::Int(n) => format!("{key} = {n}"),
                _ => return err(format!("patch {key}: it is on or off, or a number")),
            });
        }
        self.state("set")?.set(lines.join("\n").as_bytes());
        Ok(())
    }
}
