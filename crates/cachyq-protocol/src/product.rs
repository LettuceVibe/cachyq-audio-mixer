//! Names that depend on the product name, in one place, so a rename is one
//! edit here (plus the carried-over files, which spell them out themselves).

/// Product name as people and other programs read it.
pub const APP_NAME: &str = "CachyQ Virtual Audio Mixer";
/// Technical name: binary, desktop file name, test marker.
pub const APP: &str = "cachyq-audio-mixer";
/// Reverse-DNS application id (also the Flatpak id).
pub const APP_ID: &str = "io.github.LettuceVibe.CachyQ";
/// Prefix of every PipeWire node the engine creates.
pub const NODE_PREFIX: &str = "cachyq.";
/// Put in front of the description of every device other programs see:
/// a strip "System" appears as "CachyQ System".
pub const DEVICE_PREFIX: &str = "CachyQ ";
/// Upper-case prefix of the test guard variable.
pub const ENV_PREFIX: &str = "CACHYQ";
/// The guard variable the private-daemon harness sets to `1`.
pub const TEST_DAEMON_VAR: &str = "CACHYQ_TEST_DAEMON";
/// Marker the harness puts in its throwaway directory's name.
pub const TEST_DIR_MARKER: &str = "cachyq-audio-mixer-test.";
