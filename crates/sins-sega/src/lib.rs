//! Typed SEGA arcade device and game service wrappers built on [`sins_plugin`].

pub mod category;
pub mod devices;
pub mod games;
pub mod relay;

pub use devices::{
    Adc, Button, Card, CardEvent, Hwmon, Io4, Io4Frame, Led15070, Led15093, Nfc, Nusec, Slider,
    Vfd, VfdState, CARD_TYPE_FELICA, CARD_TYPE_MIFARE, SLIDER_CELLS,
};
pub use games::{
    Buttons, Cabinet, Chuni, ChuniSlider, ChusanLed, Lever, Mai2, Mai2Led, Mu3, Mu3Led,
};
pub use relay::{Exchange, Relay};
