//! `cachyq-audio-mixer-policy`: the takeover's helper process (chapter 70
//! §2.7, §2.8).
//!
//! The engine never loads the undocumented default-endpoint interface
//! itself: a fault behind it cannot be caught and would end the process
//! that made the call. The control thread starts this program for each
//! request instead, waits at most 2 s, and reads only the exit code:
//!
//! - `probe`: detection, the harmless read (exit 0 when it works);
//! - `set <render endpoint id> <role>...`: the default for each role.
//!
//! Exit codes are in `request`. A line on stderr says why, for a person
//! running it by hand. `CACHYQ_POLICY_FAULT=crash` or `=hang` makes the next
//! set crash with an access violation or never end (WIN-13).

mod request;
#[cfg(windows)]
mod win;

use request::{Fault, Request};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let request = match request::parse(&args) {
        Ok(r) => r,
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(request::USAGE);
        }
    };
    if let Request::Set { .. } = request {
        match Fault::from_env(std::env::var(request::FAULT_VAR).ok().as_deref()) {
            Some(Fault::Crash) => crash(),
            Some(Fault::Hang) => loop {
                std::thread::sleep(std::time::Duration::from_secs(3600));
            },
            None => {}
        }
    }
    std::process::exit(run(&request));
}

/// A real access violation, as a fault behind the interface would give.
fn crash() -> ! {
    eprintln!("{}: crashing as asked", request::FAULT_VAR);
    // SAFETY: none: writing through a null pointer is the test fault the
    // switch asks for. It ends this process with an access violation.
    unsafe { std::ptr::write_volatile(std::ptr::null_mut::<u32>(), 1) };
    std::process::abort()
}

#[cfg(windows)]
fn run(request: &Request) -> i32 {
    win::run(request)
}

#[cfg(not(windows))]
fn run(_: &Request) -> i32 {
    eprintln!("the default-endpoint interface exists only on Windows");
    request::UNSUPPORTED
}
