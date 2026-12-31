//! Built-in `crackproof` plugin: unpacks the programs of a game that come packed with CrackProof,
//! before other plugins get to change them (`Launch::on_program_early`).
//!
//! A game comes with its programs packed: a small loader in place of the program, which unpacks
//! the rest when the program starts, after it has looked for debuggers and for drivers of the
//! cabinet. What is in the file is enough to unpack it, which Senbei does (`third_party/senbei`).
//! `launch` runs the program that this plugin makes of the file, so that none of the loader ever
//! runs, and the file stays as it is.

use sins_plugin::launch::Launch;
use sins_plugin::{config, Ctx, Plugin, Result};
use winhook::dprintf;

config! {
    #[name(en = "CrackProof", zh = "CrackProof 脱壳", ja = "CrackProof の展開")]
    #[doc(
        en = "Runs the original, packed programs of a game (CrackProof) without unpacking them first. They are unpacked in memory when the game starts; the files are not changed. Programs that are not packed are not affected.",
        zh = "直接运行带壳（CrackProof）的原版程序，无需事先脱壳。游戏启动时在内存中解开，不改动文件。不带壳的程序不受影响。",
        ja = "パック（CrackProof）されたままのプログラムを、事前に展開せずに実行します。ゲームの起動時にメモリ上で展開し、ファイルは変更しません。パックされていないプログラムには影響しません。",
    )]
    pub struct Settings {
    }
}

/// What `file` unpacks to, a whole program as a file of it would be, or `None` if it is not packed.
///
/// An EXE that was packed has its table of base relocations, which says what to change when
/// the program is elsewhere than it asks to be.
fn unpacked(file: &[u8]) -> Option<std::result::Result<Vec<u8>, String>> {
    senbei_engine::windows::detect(file)?;
    let unpacked = senbei_engine::windows::unpack_auto_relocatable(file);
    Some(unpacked.map(|(_, program)| program).map_err(|e| e.to_string()))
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
            match unpacked(program.file)? {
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
        Ok(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_is_not_packed_is_left_alone() {
        let own = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        assert!(unpacked(&own).is_none());
        // Nor is what is no program at all.
        assert!(unpacked(b"MZ").is_none() && unpacked(&[]).is_none());
    }
}
