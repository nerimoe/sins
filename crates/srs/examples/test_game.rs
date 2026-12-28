//! A plugin for a game that srs knows nothing of, for the integration tests.

use srs_plugin::game::{Game, Place};
use srs_plugin::{export, Ctx, MergeMode, Plugin, Result};

struct TestGame;
export!(TestGame);

impl Plugin for TestGame {
    const NAME: &'static str = "test_game";
    // Next to the service of the game itself (`new_game`), which comes with `GAME`.
    const PROVIDES: &'static [&'static str] = &["new_game.pad"];
    const GAME: Option<Game> = Some(Game {
        family: "new_game",
        ids: &["SDXX", "SDXY"],
        exe: "New Game.exe",
        args: "-new",
        platform: "ACA2",
        id: &[Place::Conf { file: "data/game.conf", keys: &["main.id"] }],
        version: &[Place::Xml { file: "data/version.xml", keys: &["game/version"] }],
    });
    type Config = ();
    type Uses = ();

    fn start(ctx: Ctx, (): (), (): ()) -> Result<Self> {
        let svc = ctx.provide("new_game.pad")?;
        svc.state("here", MergeMode::Highest)?.set(b"yes");
        Ok(Self)
    }
}
