//! Long screenshot plugin for Hachimi Edge.

pub mod session;
pub mod stitch;

#[cfg(windows)]
mod capture;
#[cfg(windows)]
pub mod clipboard;
#[cfg(windows)]
mod plugin;
