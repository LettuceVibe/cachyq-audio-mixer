//! The mixer's audio engine.
//!
//! On Linux one thread owns the PipeWire connection, the live graph model and
//! the mixer state; on Windows the native backend's control thread owns the
//! driver's handle and the device and program lists instead. Either way the
//! shell talks to it through the handle `engine::spawn` returns.
//!
//! B1 scaffold: `engine` and `persist` carry the signatures the carried-over
//! tests use, and the other rebuilt modules carry the interfaces the unit
//! tests drive. Their bodies are `todo!` until build step B2. The modules
//! `appname`, `apps` and `app_routes` are carried over unchanged.

pub mod appname;
pub mod app_routes;
pub mod apps;

#[cfg(target_os = "linux")]
pub mod bench;
pub mod devices;
pub mod engine;
pub mod heard;
pub mod keep;
pub mod linking;
pub mod meter;
pub mod mixer;
pub mod modargs;
pub mod names;
pub mod params;
#[cfg(native_backend)]
pub mod native;
pub mod persist;
pub mod placement;
pub mod program;
#[cfg(target_os = "linux")]
pub mod pw;
pub mod rack;
pub mod steps;
