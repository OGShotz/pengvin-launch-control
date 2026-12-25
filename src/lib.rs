//! Launch control with an rpm lock. `launch.luau` decides, [`engine`] does it.
pub mod engine;
pub mod hook;
#[cfg(target_os = "linux")]
mod pengvin;
#[cfg(feature = "runner")]
pub mod script;
#[cfg(windows)]
mod vise;
