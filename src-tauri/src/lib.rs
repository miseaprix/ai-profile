pub mod cli;
pub mod envfile;
pub mod error;
pub mod fetch;
pub mod gateway;
pub mod gui;
pub mod import;
pub mod icon;
pub mod launch;
#[cfg(target_os = "macos")]
pub mod mac;
pub mod manage;
pub mod notify;
pub mod procs;
pub mod profile;
pub mod usage;
#[cfg(windows)]
pub mod win;

/// What differs between systems: launchers, stopping an instance.
#[cfg(target_os = "macos")]
pub use mac as os;
#[cfg(windows)]
pub use win as os;
