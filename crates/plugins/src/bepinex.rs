//! Built-in `bepinex`: has BepInEx start in the game if it is in the folder of the game, which is
//! the first one where `launch` looks for programs that has `BepInEx\core` with its preloader.
//!
//! What starts it is a DLL of sins (`crates/bepinex`), which `launch` loads into the game. Doorstop,
//! the `winhttp.dll` that BepInEx comes with, would be loaded as well, and into amdaemon, which that
//! of BepInEx 5.4.22 ends. That of 5.4.23.2 to 5.4.23.6 is only ever at an address that a dumped
//! `amdaemon_api.dll` needs. So it goes into the folder `BepInEx`, from where it can be put back for
//! a game that is started without sins. Any other `winhttp.dll` stays where it is.

use std::path::{Path, PathBuf};

use sins_plugin::launch::Launch;
use sins_plugin::sins::Sins;
use sins_plugin::{config, Ctx, Error, Plugin, Result};

config! {
    #[name(en = "BepInEx", zh = "BepInEx", ja = "BepInEx")]
    #[doc(
        en = "Starts BepInEx when the game folder contains it. Its own loader, winhttp.dll, is not needed: it is moved into the BepInEx folder, as it would interfere with the game. When turned off, put it back to have BepInEx start by itself. Takes effect when the game starts again.",
        zh = "游戏目录中有 BepInEx 时自动加载它，不需要 BepInEx 自带的加载器 winhttp.dll。该文件会干扰游戏运行，因此会被移入 BepInEx 文件夹。关闭后如需由 BepInEx 自行加载，请将它移回原处。重新启动游戏后生效。",
        ja = "ゲームのフォルダーに BepInEx があれば読み込みます。BepInEx 付属のローダー winhttp.dll は不要で、ゲームに干渉するため BepInEx フォルダーへ移動します。オフにして BepInEx 自身に読み込ませる場合は、元の場所に戻してください。ゲームの再起動後に反映されます。",
    )]
    pub struct Settings {
    }
}

const DLL: &[u8] = include_bytes!(env!("SINS_BEPINEX"));
/// Those of BepInEx 5 and 6, in `BepInEx\core`.
const PRELOADERS: [&str; 2] = ["BepInEx.Preloader.dll", "BepInEx.Unity.Mono.Preloader.dll"];
const DOORSTOP: &str = "winhttp.dll";

/// The first of `places` with a BepInEx for games with Mono.
fn find(places: &str) -> Option<PathBuf> {
    let has = |dir: &PathBuf| {
        let core = dir.join("BepInEx").join("core");
        PRELOADERS.iter().any(|name| core.join(name).is_file())
    };
    let home = places.lines().map(PathBuf::from).find(has)?;
    Some(std::path::absolute(&home).unwrap_or(home))
}

/// Whether `dll` is the loader that BepInEx comes with: all versions of it say their name.
fn is_doorstop(dll: &[u8]) -> bool {
    let wide: Vec<u8> = "doorstop".bytes().flat_map(|c| [c, 0]).collect();
    let has = |what: &[u8]| dll.windows(what.len()).any(|at| at.eq_ignore_ascii_case(what));
    has(b"doorstop") || has(&wide)
}

/// Puts the loader of the BepInEx in `home` out of the way, if it is there. Returns whether it was.
fn put_away(home: &Path) -> std::io::Result<bool> {
    let loader = home.join(DOORSTOP);
    match std::fs::read(&loader) {
        Ok(dll) if is_doorstop(&dll) => {
            std::fs::rename(loader, home.join("BepInEx").join(DOORSTOP)).map(|()| true)
        }
        Ok(_) => Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub struct BepInEx;

impl Plugin for BepInEx {
    const NAME: &'static str = "bepinex";
    const CATEGORY: sins_plugin::Category = sins_sega::category::GAME;
    type Config = Settings;
    type Uses = (Sins, Launch);

    fn start(ctx: Ctx, _: Settings, (sins, launch): (Sins, Launch)) -> Result<Self> {
        // The folder is left as it is until a game is played.
        if sins.describing()? || sins.setting_up()? {
            return Ok(Self);
        }
        let places = launch.state("places")?;
        let places = places.value(|v| String::from_utf8_lossy(v.unwrap_or(&[])).into_owned());
        let Some(home) = find(&places) else { return Ok(Self) };
        match put_away(&home) {
            Ok(true) => ctx.log(format!(
                "{DOORSTOP} is in {} now: sins starts BepInEx itself",
                home.join("BepInEx").display()
            )),
            Ok(false) => {}
            // It still works for most.
            Err(e) => ctx.log(format!("{} stays there: {e}", home.join(DOORSTOP).display())),
        }
        let dll = winhook::dll::extract("sins_bepinex", DLL).map_err(Error)?;
        let dlls = launch.state("game_dlls")?;
        dlls.set(dll.to_string_lossy().as_bytes());
        ctx.on_stop(move || drop(dlls));
        Ok(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_loader_is_put_away_and_nothing_else_by_that_name() {
        let home = std::env::temp_dir().join(format!("sins_bepinex_{}", std::process::id()));
        let core = home.join("BepInEx").join("core");
        std::fs::create_dir_all(&core).unwrap();
        let places = format!("{}\n{}", home.join("bin").display(), home.display());
        assert_eq!(find(&places), None);
        std::fs::write(core.join(PRELOADERS[0]), "").unwrap();
        assert_eq!(find(&places), Some(home.clone()));

        let (loader, away) = (home.join(DOORSTOP), home.join("BepInEx").join(DOORSTOP));
        assert!(!put_away(&home).unwrap());
        std::fs::write(&loader, "MZ of some mod").unwrap();
        assert!(!put_away(&home).unwrap() && loader.exists());
        let wide: Vec<u8> = "UnityDoorstop".bytes().flat_map(|c| [c, 0]).collect();
        for dll in [b"MZ DOORSTOP_DISABLE".to_vec(), wide] {
            std::fs::write(&loader, &dll).unwrap();
            assert!(put_away(&home).unwrap() && !loader.exists());
            // One that was put away before gives way to that of a newer BepInEx.
            assert_eq!(std::fs::read(&away).unwrap(), dll);
        }
        std::fs::remove_dir_all(&home).unwrap();
    }
}
