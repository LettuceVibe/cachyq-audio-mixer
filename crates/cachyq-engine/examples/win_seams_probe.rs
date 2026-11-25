//! Reads the Windows seams on this machine and prints what they see: the
//! endpoint list (the driver's own marked with their key), the defaults,
//! the sessions and whether the takeover's call is detected. It only reads;
//! it never sets a default or a volume, and it does not open the driver.
//!
//! `cargo run -p cachyq-engine --example win_seams_probe`

#[cfg(windows)]
fn main() {
    use cachyq_engine::native::seams::{Flow, HardwareAudio, PolicyPort, Role, SessionSource};
    use cachyq_engine::native::helper_policy::{HelperPolicy, HELPER_EXE};
    use cachyq_engine::native::win::{devices::WinDevices, policy::windows_build, sessions::WinSessions};

    let mut devices = WinDevices::new();
    let t = std::time::Instant::now();
    let list = devices.endpoints();
    println!("endpoints ({} in {:?}):", list.len(), t.elapsed());
    for e in &list {
        println!("  {:?} active={} key={:?} {:?} {}", e.flow, e.active, e.driver_key, e.name, e.id);
    }
    for role in Role::ALL {
        println!("default render {role:?}: {:?}", devices.default_endpoint(Flow::Render, role));
    }
    println!("default capture Console: {:?}", devices.default_endpoint(Flow::Capture, Role::Console));
    let mut sessions = WinSessions::new();
    let t = std::time::Instant::now();
    let found = sessions.sessions();
    println!("sessions ({} in {:?}):", found.len(), t.elapsed());
    for s in &found {
        println!(
            "  #{} pid {} {:?} {:?} system={} {:?} on {} peaks {:?}",
            s.token,
            s.pid,
            s.exe,
            s.display_name,
            s.system_sounds,
            s.flow,
            s.endpoint,
            sessions.peaks(s.token)
        );
    }
    // The helper sits in target\<profile>; this example in its examples\.
    let exe = std::env::current_exe().expect("own path");
    let helper = exe.parent().and_then(|d| d.parent()).expect("target folder").join(HELPER_EXE);
    let mut policy = HelperPolicy::new(helper, windows_build());
    println!("Windows build {}; takeover call detected: {}", policy.windows_build(), policy.detect());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}
