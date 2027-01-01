//! Built-in `crackproof` plugin: unpacks the programs of a game that come packed with CrackProof,
//! before other plugins get to change them (`Launch::on_program_early`), and its DLLs
//! (`Launch::set_files`).
//!
//! A game comes with its programs packed: a small loader in place of the program, which unpacks
//! the rest when the program starts, after it has looked for debuggers and for drivers of the
//! cabinet. What is in the file is enough to unpack it, which Senbei does (`third_party/senbei`).
//! `launch` runs the program that this plugin makes of the file, so that none of the loader ever
//! runs, and the file stays as it is.
//!
//! A game made with Unity has its code in DLLs of .NET, which Unity and Mono open as a file and read,
//! as do the loaders of mods, so all of them find it unpacked, where it has always been. Other DLLs
//! they have Windows load. Those that are packed are known by how they start, so this looks for
//! them before the game is there: next to the programs, and where Unity has its two kinds.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use sins_plugin::launch::Launch;
use sins_plugin::{config, Ctx, Plugin, Result};
use winhook::dprintf;

config! {
    #[name(en = "CrackProof", zh = "CrackProof 脱壳", ja = "CrackProof の展開")]
    #[doc(
        en = "Runs the original, packed programs of a game (CrackProof) without unpacking them first. They are unpacked in memory when the game starts; the files are not changed. Packed DLLs are unpacked into temporary files for the game to read, which are deleted when sins exits. Files that are not packed are not affected.",
        zh = "直接运行带壳（CrackProof）的原版程序，无需事先脱壳。游戏启动时在内存中解开，不改动文件。带壳的 DLL 解开后存为临时文件供游戏读取，sins 退出时删除。不带壳的文件不受影响。",
        ja = "パック（CrackProof）されたままのプログラムを、事前に展開せずに実行します。ゲームの起動時にメモリ上で展開し、ファイルは変更しません。パックされた DLL は一時ファイルに展開してゲームに読み込ませ、sins の終了時に削除します。パックされていないファイルには影響しません。",
    )]
    pub struct Settings {
    }
}

/// The packed DLLs of the game in `places`, a folder per line.
fn packed_dlls(places: &str) -> Vec<PathBuf> {
    let in_dir = |dir: &Path| {
        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
        entries.map(|entry| entry.path()).collect::<Vec<_>>()
    };
    let ends_with =
        |path: &Path, end: &str| path.to_string_lossy().to_ascii_lowercase().ends_with(end);
    let here: Vec<PathBuf> = places.lines().flat_map(|place| in_dir(Path::new(place))).collect();
    let data = here.iter().filter(|path| ends_with(path, "_data"));
    let unity = data.flat_map(|data| ["Managed", "Plugins"].map(|dir| in_dir(&data.join(dir))));
    let dlls = here.iter().cloned().chain(unity.flatten());
    dlls.filter(|path| ends_with(path, ".dll") && is_packed(path).unwrap_or(false)).collect()
}

fn is_packed(path: &Path) -> std::io::Result<bool> {
    let mut start = Vec::new();
    File::open(path)?.take(0x2000).read_to_end(&mut start)?;
    Ok(senbei::is_packed(&start))
}

pub struct CrackProof;

impl Plugin for CrackProof {
    const NAME: &'static str = "crackproof";
    const CATEGORY: sins_plugin::Category = sins_sega::category::GAME;
    type Config = Settings;
    type Uses = Launch;

    fn start(_: Ctx, _: Settings, launch: Launch) -> Result<Self> {
        launch.on_program_early(|program| {
            let started = std::time::Instant::now();
            match senbei::unpack(program.file)? {
                Ok(file) => {
                    let (name, took) = (program.name(), started.elapsed().as_millis());
                    dprintf!(
                        "CrackProof: {name} is packed, and runs as what it unpacks to ({took} ms)\n"
                    );
                    Some(file)
                }
                Err(e) => {
                    dprintf!(
                        "CrackProof: {} is packed, and cannot be unpacked: {e}\n",
                        program.name()
                    );
                    None
                }
            }
        })?;
        let places = launch.state("places")?;
        let places = places.value(|v| String::from_utf8_lossy(v.unwrap_or(&[])).into_owned());
        let dlls = packed_dlls(&places);
        if !dlls.is_empty() {
            let dlls: Vec<_> = dlls.iter().map(|path| path.to_string_lossy()).collect();
            launch.set_files(&dlls.iter().map(|path| &**path).collect::<Vec<_>>())?;
        }
        Ok(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How a file starts that is packed: where its header is, and the two words that say so.
    fn packed() -> Vec<u8> {
        let mut file = vec![0u8; 0x1100];
        file[..2].copy_from_slice(b"MZ");
        file[0x3c] = 0x80;
        file[0x80..0x84].copy_from_slice(b"PE\0\0");
        file[0x1000..0x1004].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        file[0x1004..0x1008].copy_from_slice(&(0x1234_5678u32 ^ 0x4e4e_4f4b).to_le_bytes());
        file
    }

    #[test]
    fn packed_dlls_are_found_next_to_programs_and_where_unity_has_them() {
        let root = std::env::temp_dir().join(format!("sins_crackproof_{}", std::process::id()));
        let data = root.join("Package").join("Game_Data");
        let (managed, plugins, other) =
            (data.join("Managed"), data.join("Plugins"), data.join("Resources"));
        let packed_ones = [
            root.join("amdaemon_api.dll"),
            managed.join("Assembly-CSharp.dll"),
            plugins.join("Cake.dll"),
            other.join("elsewhere.dll"),
        ];
        for path in &packed_ones {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, packed()).unwrap();
        }
        std::fs::write(managed.join("System.dll"), [&packed()[..0x1000], &[0; 64]].concat())
            .unwrap();
        std::fs::write(managed.join("short.dll"), "MZ").unwrap();
        std::fs::write(managed.join("notes.txt"), packed()).unwrap();
        let places = format!("{}\n{}", root.display(), root.join("Package").display());
        assert_eq!(packed_dlls(&places), packed_ones[..3]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_program_that_is_not_packed_is_left_alone() {
        let own = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        assert!(senbei::unpack(&own).is_none());
        // Nor is what is no program at all.
        assert!(senbei::unpack(b"MZ").is_none() && senbei::unpack(&[]).is_none());
    }
}
