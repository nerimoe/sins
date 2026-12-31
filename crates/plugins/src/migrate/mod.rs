//! Built-in plugins that take over what the user has set up for another tool (`migrate.*`), when
//! sins comes to a folder that has no `sins.toml` yet: each knows one tool, and says what of it
//! goes into the new file, by the hook `import` of `auto`.

use sins_plugin::Registrar;

mod segatools;

pub const ALL: [fn(&mut Registrar<'_>); 1] = [segatools::register];
