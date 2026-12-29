//! Whether the game is that of a built-in plugin of a game, which each tells by itself:
//!
//! - `[srs.platform] game` names a family of games (`platform.game` of `srs`): the plugin of that
//!   family takes part and the others do not, and nobody looks at files.
//! - It names none: the plugin whose game is where `launch` looks for programs (`places` of
//!   `launch`) takes part.
//!
//! While the game is its own, the plugin has the service named as the family open, which is what
//! all else that it does waits for. It tells `srs` its family, the ID and the version of the game
//! and the kind of cabinet (`proposed.*` of `srs`, which count where `[srs.platform]` says
//! nothing), and `launch` what the program of the game is called (`game` of `launch`). When the
//! game is no longer its own, all of that is taken back.
//!
//! Which plugin of a game is used, and which ID the game has, are two things: a plugin does not
//! refuse an ID that it does not know.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use srs_plugin::game::{Game, Seen, Told};
use srs_plugin::{Ctx, Export, Result, Srs, State};

use crate::games::Launch;

/// What `srs` has for the plugin of a game, while it is there.
struct OfSrs {
    /// What `[srs.platform] game` says.
    wanted: State,
    /// What `[srs.platform] game_id` says.
    written_id: State,
    family: State,
    id: State,
    platform: State,
    version: State,
}

/// What `launch` has for it, while it is there.
struct OfLaunch {
    places: Vec<PathBuf>,
    game: State,
}

#[derive(Default)]
struct Taking {
    srs: Option<OfSrs>,
    launch: Option<OfLaunch>,
    /// The service of the game, open while the game is the plugin's own.
    game: Option<Export>,
    /// What it tells of the game, and for which folder and places.
    seen: Option<(Option<PathBuf>, Vec<PathBuf>, Seen)>,
    /// What it has said of the game in the log last.
    logged: Option<Seen>,
}

struct Part {
    ctx: Ctx,
    family: &'static str,
    game: Game,
    taking: Mutex<Taking>,
}

fn text(state: &State) -> String {
    state.value(|v| String::from_utf8_lossy(v.unwrap_or(&[])).trim().to_string())
}

impl Part {
    /// Takes part or not, as `srs` and `launch` have it now, and tells them what follows.
    fn settle(&self) {
        let mut guard = self.taking.lock().unwrap();
        let taking = &mut *guard;
        let places = taking.launch.as_ref().map(|l| l.places.clone()).unwrap_or_default();
        let dir = self.game.find(&places);
        let wanted = taking.srs.as_ref().map(|srs| text(&srs.wanted));
        let wanted = match wanted.as_deref() {
            // Without `srs` there is nobody to ask.
            None => false,
            Some("") => dir.is_some(),
            Some(family) => family == self.family,
        };
        match (wanted, taking.game.take()) {
            // None if another plugin has the game.
            (true, None) => taking.game = self.ctx.provide(self.family).ok(),
            (false, Some(open)) => _ = open.withdraw(),
            (_, game) => taking.game = game,
        }
        let ours = taking.game.is_some();
        if !ours {
            (taking.seen, taking.logged) = (None, None);
        } else if taking.logged.is_none()
            || !taking.seen.as_ref().is_some_and(|(d, p, _)| *d == dir && *p == places)
        {
            let seen = self.game.look(dir.as_deref(), &places);
            // A guess is nothing to say where the ID is written.
            let written = taking.srs.as_ref().is_some_and(|srs| !text(&srs.written_id).is_empty());
            let worth = seen.told != Told::Guess || !written;
            if worth && taking.logged.as_ref() != Some(&seen) {
                let version = seen.version.map(|v| format!(" {v}")).unwrap_or_default();
                self.ctx.log(match seen.told {
                    Told::Files => format!("the game is {}{version}, as its files say", seen.id),
                    Told::Icf => format!("the game is {}{version}, as its ICF says", seen.id),
                    Told::Guess => format!(
                        "the game is taken to be {}{version}, as nothing says which it is: \
                         game_id in [srs.platform] says it",
                        seen.id
                    ),
                });
                taking.logged = Some(seen.clone());
            }
            taking.seen = Some((dir, places, seen));
        }
        let seen = taking.seen.as_ref().map(|(.., seen)| seen);
        if let Some(srs) = &taking.srs {
            let say = |state: &State, value: Option<String>| match value {
                Some(value) => _ = state.set(value.as_bytes()),
                None => state.release(),
            };
            say(&srs.family, ours.then(|| self.family.to_string()));
            say(&srs.id, seen.map(|s| s.id.clone()));
            say(&srs.platform, seen.map(|s| s.platform.clone()));
            say(&srs.version, seen.and_then(|s| Some(s.version?.to_string())));
        }
        if let Some(launch) = &taking.launch {
            match ours {
                true => _ = launch.game.set(self.game.command().as_bytes()),
                false => launch.game.release(),
            }
        }
    }
}

/// Has the service `family` open while the game is `game`, and tells `srs` and `launch` of it.
pub(crate) fn recognize(ctx: Ctx, family: &'static str, game: Game) -> Result<()> {
    let part = Arc::new(Part { ctx, family, game, taking: Mutex::default() });
    // The first one added runs last.
    let last = part.clone();
    ctx.on_stop(move || *last.taking.lock().unwrap() = Taking::default());

    let with = part.clone();
    ctx.when(move |ctx, srs: Srs| {
        let gone = with.clone();
        ctx.on_stop(move || {
            gone.taking.lock().unwrap().srs = None;
            gone.settle();
        });
        let (wanted, written_id) = (srs.state("platform.game")?, srs.state("platform.game_id")?);
        for written in [&wanted, &written_id] {
            let told = with.clone();
            written.subscribe(move |_| told.settle())?;
        }
        with.taking.lock().unwrap().srs = Some(OfSrs {
            wanted,
            written_id,
            family: srs.state("proposed.game")?,
            id: srs.state("proposed.game_id")?,
            platform: srs.state("proposed.platform_id")?,
            version: srs.state("game_version")?,
        });
        with.settle();
        Ok(())
    })?;

    ctx.when(move |ctx, Launch(launch)| {
        let gone = part.clone();
        ctx.on_stop(move || {
            gone.taking.lock().unwrap().launch = None;
            gone.settle();
        });
        let places = text(&launch.state("places")?).lines().map(PathBuf::from).collect();
        let of_launch = OfLaunch { places, game: launch.state("game")? };
        part.taking.lock().unwrap().launch = Some(of_launch);
        part.settle();
        Ok(())
    })?;
    Ok(())
}
