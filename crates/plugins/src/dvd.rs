//! Built-in `dvd` plugin: hides DVD drives from games (`Sins::set_pc`).

use sins_plugin::sins::Pc;
use sins_plugin::{config, Ctx, Plugin, Result, Sins};

config! {
    #[name(en = "DVD drive", zh = "光驱", ja = "DVD ドライブ")]
    #[doc(
        en = "Hides DVD drives from the game so that it does not access them.
              Takes effect when the game starts again.",
        zh = "对游戏隐藏光驱，避免游戏访问它。
              重新启动游戏后生效。",
        ja = "ゲームから DVD ドライブを隠し、ゲームがアクセスしないようにします。
              ゲームの再起動後に反映されます。",
    )]
    pub struct Settings {
    }
}

pub struct Dvd;

impl Plugin for Dvd {
    const NAME: &'static str = "dvd";
    const CATEGORY: sins_plugin::Category = sins_sega::category::CABINET;
    type Config = Settings;
    type Uses = Sins;

    fn start(_ctx: Ctx, _: Settings, sins: Sins) -> Result<Self> {
        sins.set_pc(&Pc { hidden: vec!["CdRom".into()], ..Pc::default() })?;
        Ok(Self)
    }
}
