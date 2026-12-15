//! Long screenshot plugin for Hachimi Edge.

pub mod header;
pub mod session;
pub mod skill_sp;
pub mod stitch;

#[cfg(windows)]
mod capture;
#[cfg(windows)]
pub mod clipboard;
#[cfg(windows)]
mod game;
#[cfg(windows)]
mod plugin;
