//! Plugins: how they are loaded, and the built-in plugins. They all use the same plugin interface
//! as any other plugin.

mod allnet;
mod amdaemon;
mod amvideo;
mod auto;
mod bepinex;
mod clock;
mod config;
pub mod core;
mod crackproof;
mod data;
mod devices;
mod display;
mod dns;
mod dvd;
mod emulate;
mod exports;
mod folder;
mod frame;
#[cfg(test)]
mod functions;
mod game_folder;
mod games;
mod host;
mod http;
mod instances;
mod keyboard;
mod keychip;
mod keys;
mod launch;
mod legacy;
mod loader;
mod manage;
mod manifest;
mod migrate;
mod mux;
mod netenv;
mod panels;
mod patch;
mod pcbid;
mod real;
mod recognize;
mod relay;
#[cfg(test)]
mod samples;
mod system;
mod system_info;
mod temporary;
mod update;
mod vfs;
mod webui;
mod windows;

pub use core::Core;
pub use host::test::TestBus;
pub use loader::Host;
pub use update::{describe_plugin, CHECK_PLUGIN_ARG};
