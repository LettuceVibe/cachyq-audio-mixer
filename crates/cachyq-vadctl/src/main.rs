//! `cachyq-vadctl`: the virtual audio driver's test tool. Windows only.

#[cfg(not(windows))]
fn main() {
    eprintln!("cachyq-vadctl talks to cachyqvad.sys and runs on Windows only");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    std::process::exit(windows_main::run());
}

#[cfg(windows)]
mod windows_main {
    use cachyq_vad_contract::{self as contract, EndpointKind};
    use cachyq_vadctl::checks::{self, Report};
    use cachyq_vadctl::control::*;
    use std::time::Duration;

    const USAGE: &str = "usage: cachyq-vadctl <step>...   steps run in order, in one process:
  check                 the control-interface checks of WIN-03
  check-limit           32 endpoints are accepted, the 33rd is refused
  open | close          open or close the control handle (kept until exit)
  hello                 send Hello with the epoch one second from now
  create r|c KEY NAME   create an endpoint, print its number
  map N | remove N | status N | remove-all
  wait MS               sleep
  hang                  sleep for ever (to be killed)";

    pub fn run() -> i32 {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.is_empty() {
            eprintln!("{USAGE}");
            return 2;
        }
        if let Err(e) = cachyq_vadctl::require_test_machine() {
            eprintln!("{e}");
            return 2;
        }
        let mut report = Report::new();
        let mut control: Option<Control> = None;
        let mut i = 0;
        let number = |s: &String| s.parse::<u32>().unwrap_or(0);
        while i < args.len() {
            let rest = &args[i + 1..];
            let mut used = 0;
            match args[i].as_str() {
                "check" => checks::control_interface(&mut report),
                "check-limit" => checks::endpoint_limit(&mut report),
                "open" => match Control::open() {
                    Ok(c) => {
                        println!("opened {}", contract::CONTROL_DEVICE_PATH);
                        control = Some(c);
                    }
                    Err(e) => println!("open failed: error {e}"),
                },
                "close" => control = None,
                "wait" if !rest.is_empty() => {
                    std::thread::sleep(Duration::from_millis(number(&rest[0]) as u64));
                    used = 1;
                }
                "hang" => {
                    println!("hanging, pid {}", std::process::id());
                    loop {
                        std::thread::sleep(Duration::from_secs(3600));
                    }
                }
                step => {
                    let Some(c) = control.as_ref() else {
                        println!("{step}: open the control handle first");
                        return 2;
                    };
                    match (step, rest) {
                        ("hello", _) => println!("hello: {:?}", c.hello(contract::CONTRACT_VERSION, qpc() + qpc_frequency())),
                        ("create", [kind, key, name, ..]) => {
                            let kind = if kind == "c" { EndpointKind::Capture } else { EndpointKind::Render };
                            let t0 = qpc();
                            let made = checks::create_when_free(c, &create_in(kind, key, name), Duration::from_secs(3));
                            println!("create {key}: {made:?} in {:.1} ms", ms_between(t0, qpc()));
                            used = 3;
                        }
                        ("map", [n, ..]) => {
                            println!("map {n}: {:?}", c.map(number(n)));
                            used = 1;
                        }
                        ("remove", [n, ..]) => {
                            println!("remove {n}: {:?}", c.remove(number(n)));
                            used = 1;
                        }
                        ("status", [n, ..]) => {
                            println!("status {n}: {:?}", c.status(number(n)));
                            used = 1;
                        }
                        ("remove-all", _) => println!("remove-all: {:?}", c.remove_all()),
                        _ => {
                            eprintln!("unknown step {step}\n{USAGE}");
                            return 2;
                        }
                    }
                }
            }
            i += 1 + used;
        }
        if report.passed + report.failed > 0 {
            println!("{} checks passed, {} failed", report.passed, report.failed);
        }
        i32::from(report.failed > 0)
    }
}
