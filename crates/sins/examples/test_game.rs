//! A plugin for a game that sins knows nothing of, for the integration tests. "Games" in
//! `docs/plugins.md` has the same.

use std::path::PathBuf;
use std::sync::Mutex;

use sins_plugin::game::{Game, Place};
use sins_plugin::{export, service, Ctx, MergeMode, Plugin, Result, Sins};

const GAME: Game = Game {
    ids: &["SDXX", "SDXY"],
    exe: "New Game.exe",
    args: "-new",
    platform: "ACA2",
    id: &[Place::Conf { file: "data/game.conf", keys: &["main.id"] }],
    version: &[Place::Xml { file: "data/version.xml", keys: &["game/version"] }],
};

service! {
    struct Launch("launch");
    /// There while the game is this one.
    struct NewGame("new_game");
}

impl Launch {
    /// Where it looks for programs.
    fn places(&self) -> Result<Vec<PathBuf>> {
        let places = self.state("places")?;
        Ok(places.value(|text| {
            let text = String::from_utf8_lossy(text.unwrap_or_default());
            text.lines().map(PathBuf::from).collect()
        }))
    }
}

struct TestGame;
export!(TestGame);

impl Plugin for TestGame {
    const NAME: &'static str = "test_game";
    const PROVIDES: &'static [&'static str] = &["new_game", "new_game/*"];
    type Config = ();
    type Uses = ();

    fn start(ctx: Ctx, (): (), (): ()) -> Result<Self> {
        // Has the service of the game open while the game is this one.
        ctx.when(|ctx, (sins, launch): (Sins, Launch)| {
            let here = GAME.find(&launch.places()?).is_some();
            let open = Mutex::new(None);
            sins.state("platform.game")?.subscribe(move |written| {
                let ours = match String::from_utf8_lossy(written.value.unwrap_or_default()).trim() {
                    "" => here,
                    family => family == "new_game",
                };
                let mut open = open.lock().unwrap();
                match (ours, open.take()) {
                    (true, None) => *open = ctx.provide("new_game").ok(),
                    (false, Some(service)) => _ = service.withdraw(),
                    (_, as_it_is) => *open = as_it_is,
                }
            })?;
            Ok(())
        })?;
        // All else is done while that service is there, and undone when it goes.
        ctx.when(|_, (_, sins, launch): (NewGame, Sins, Launch)| {
            let places = launch.places()?;
            let seen = GAME.look(GAME.find(&places).as_deref(), &places);
            sins.state("proposed.game")?.set(b"new_game");
            sins.state("proposed.game_id")?.set(seen.id.as_bytes());
            sins.state("proposed.platform_id")?.set(seen.platform.as_bytes());
            if let Some(version) = seen.version {
                sins.state("game_version")?.set(version.to_string().as_bytes());
            }
            launch.state("game")?.set(GAME.command().as_bytes());
            Ok(())
        })?;
        ctx.when(|ctx, _: NewGame| {
            let svc = ctx.provide("new_game/pad")?;
            svc.state("here", MergeMode::Highest)?.set(b"yes");
            Ok(())
        })?;
        Ok(Self)
    }
}
