//! The mixer's audio engine.
//!
//! One thread owns the PipeWire connection, the live graph model and the mixer
//! state; the shell talks to it through the handle `engine::spawn` returns.
//!
//! B1 scaffold: `engine` and `persist` carry the signatures the carried-over
//! tests use, and the other rebuilt modules carry the interfaces the unit
//! tests drive. Their bodies are `todo!` until build step B2. The modules
//! `appname`, `apps` and `app_routes` are carried over unchanged.

pub mod appname;
pub mod app_routes;
pub mod apps;

pub mod bench;
pub mod devices;
pub mod engine;
pub mod keep;
pub mod linking;
pub mod meter;
pub mod mixer;
pub mod modargs;
pub mod names;
pub mod params;
pub mod persist;
pub mod placement;
pub mod program;
pub mod pw;
pub mod rack;
pub mod steps;
