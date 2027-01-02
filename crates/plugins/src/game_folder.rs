//! Built-in `game_folder`: the DLLs (`.dll` and `.asi`) in the folder `game`, next to that of the
//! plugins, go into the game, by name. They are what segatools users inject with the game, such as
//! mods: no plugins of sins, which knows nothing of them. What becomes of each is up to `launch`,
//! as with those of any other plugin.

use std::path::{Path, PathBuf};

use sins_plugin::launch::Launch;
use sins_plugin::sins::Sins;
use sins_plugin::{config, Ctx, Plugin, Result};

config! {
    #[name(en = "Mods for the game", zh = "游戏 Mod", ja = "ゲームの Mod")]
    #[doc(
        en = "Loads the DLLs (.dll and .asi) in the folder sins\\game into the game, in order of their names. Those that do not match the game's architecture (x64 or x86) are skipped. Takes effect when the game starts again.",
        zh = "把 sins\\game 文件夹中的 DLL（.dll 与 .asi）按文件名顺序加载进游戏。与游戏位数（x64 或 x86）不一致的会被跳过。重新启动游戏后生效。",
        ja = "sins\\game フォルダーの DLL（.dll と .asi）をファイル名順にゲームへ読み込みます。ゲームとアーキテクチャ（x64 または x86）が異なるものは読み込みません。ゲームの再起動後に反映されます。",
    )]
    pub struct Settings {
    }
}

const FOLDER: &str = "game";

/// The DLLs right in `folder`, by name.
fn dlls_in(folder: &Path) -> Vec<PathBuf> {
    let is_dll = |path: &PathBuf| {
        let is = |kind| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(kind));
        (is("dll") || is("asi")) && path.is_file()
    };
    let inside = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let mut dlls: Vec<PathBuf> = inside.filter(is_dll).collect();
    dlls.sort_by_key(|path| path.to_string_lossy().to_lowercase());
    dlls
}

pub struct GameFolder;

impl Plugin for GameFolder {
    const NAME: &'static str = "game_folder";
    const CATEGORY: sins_plugin::Category = sins_sega::category::GAME;
    type Config = Settings;
    type Uses = (Sins, Launch);

    fn start(ctx: Ctx, _: Settings, (sins, launch): (Sins, Launch)) -> Result<Self> {
        if sins.describing()? {
            return Ok(Self);
        }
        let plugins = PathBuf::from(sins.plugins()?);
        let plugins = std::path::absolute(&plugins).unwrap_or(plugins);
        let folder = plugins.with_file_name(FOLDER);
        // There for whoever looks for where to put a DLL.
        if let Err(e) = std::fs::create_dir_all(&folder) {
            ctx.log(format!("cannot create {}: {e}", folder.display()));
        }
        launch.set_game_dlls(&dlls_in(&folder))?;
        Ok(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dlls_of_the_folder_are_those_right_in_it_by_name() {
        let dir = std::env::temp_dir().join(format!("sins_game_folder_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(dlls_in(&dir).is_empty());
        std::fs::create_dir_all(dir.join("folder.dll")).unwrap();
        for name in ["b.dll", "C.ASI", "A.DLL", "a.dll.bak", "read me.txt"] {
            std::fs::write(dir.join(name), b"").unwrap();
        }
        assert_eq!(dlls_in(&dir), ["A.DLL", "b.dll", "C.ASI"].map(|name| dir.join(name)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
