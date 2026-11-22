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
  hello                 send Hello with the epoch 100 ms from now
  create r|c KEY NAME   create an endpoint, print its number
  map N | remove N | status N | remove-all
  engine N r|c MS [AT LEN]  stand in for the engine on mapped endpoint N for MS ms,
                        standing still for LEN ms after AT ms if given
  cycle KEY NAME N GAP  create and remove one render endpoint N times, GAP ms apart
  list                  every audio endpoint Windows knows, in every state
  wait-active NAME MS   wait until an endpoint whose id is NAME or whose name contains it is active
  wait-inactive NAME MS wait until none is
  play NAME MS          play a 1 kHz sine at 0.5 into it, shared mode
  rec NAME MS           record from it and measure what arrives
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
        let mut blocks = std::collections::HashMap::<u32, usize>::new();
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
                "list" => match cachyq_vadctl::audio::list() {
                    Ok(endpoints) => {
                        for e in endpoints {
                            println!("{} {:<10} {} | {}", if e.render { "render " } else { "capture" }, e.state, e.id, e.name);
                        }
                    }
                    Err(e) => println!("list failed: {e}"),
                },
                "wait-active" | "wait-inactive" if rest.len() >= 2 => {
                    let limit = Duration::from_millis(number(&rest[1]) as u64);
                    let took = if args[i] == "wait-active" {
                        cachyq_vadctl::audio::wait_active(&rest[0], limit)
                    } else {
                        cachyq_vadctl::audio::wait_inactive(&rest[0], limit)
                    };
                    report.check(&format!("{} {} within {} ms ({took:?})", args[i], rest[0], rest[1]), took.is_some(), took);
                    used = 2;
                }
                "play" | "rec" if rest.len() >= 2 => {
                    let run = Duration::from_millis(number(&rest[1]) as u64);
                    match cachyq_vadctl::audio::find_active(&rest[0]) {
                        Ok(Some((info, device))) => {
                            let result = if args[i] == "play" {
                                cachyq_vadctl::audio::play(&device, run, 0.5)
                            } else {
                                cachyq_vadctl::audio::record(&device, run)
                            };
                            println!("{} {} [{}]: {result:x?}", args[i], info.name, info.id);
                        }
                        other => println!("{}: no active endpoint like {} ({other:?})", args[i], rest[0]),
                    }
                    used = 2;
                }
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
                        ("hello", _) => println!("hello: {:?}", c.hello(contract::CONTRACT_VERSION, qpc() + qpc_frequency() / 10)),
                        ("create", [kind, key, name, ..]) => {
                            let kind = if kind == "c" { EndpointKind::Capture } else { EndpointKind::Render };
                            let t0 = qpc();
                            let made = checks::create_when_free(c, &create_in(kind, key, name), Duration::from_secs(3));
                            println!("create {key}: {made:?} in {:.1} ms", ms_between(t0, qpc()));
                            used = 3;
                        }
                        ("map", [n, ..]) => {
                            let mapped = c.map(number(n));
                            println!("map {n}: {mapped:?}");
                            if let Ok(m) = mapped {
                                blocks.insert(number(n), m.address as usize);
                            }
                            used = 1;
                        }
                        // The engine's stand-in on a mapped endpoint: engine N r|c RUN_MS [STALL_AT_MS STALL_MS]
                        ("engine", [n, kind, run_ms, tail @ ..]) => {
                            let Some(&block) = blocks.get(&number(n)) else {
                                println!("engine: map endpoint {n} first");
                                return 2;
                            };
                            let kind = if kind == "c" { EndpointKind::Capture } else { EndpointKind::Render };
                            let stall = match tail {
                                [at, len, ..] if at.parse::<u64>().is_ok() && len.parse::<u64>().is_ok() => {
                                    used = 2;
                                    Some(cachyq_vadctl::engine::Stall { at_ms: at.parse().unwrap(), for_ms: len.parse().unwrap() })
                                }
                                _ => None,
                            };
                            let before = c.status(number(n));
                            let outcome = unsafe { cachyq_vadctl::engine::run(block, kind, run_ms.parse().unwrap_or(0), stall) };
                            let after = c.status(number(n));
                            println!(
                                "engine {n}: {} blocks, {} late, {} stalls of its own, render peak {:.4}",
                                outcome.blocks, outcome.late_blocks, outcome.own_stalls, outcome.render_peak
                            );
                            if let (Ok(b), Ok(a)) = (before, after) {
                                println!(
                                    "engine {n}: free runs +{}, missed periods +{}, running {}",
                                    a.counters.free_runs - b.counters.free_runs,
                                    a.counters.missed_periods - b.counters.missed_periods,
                                    a.running
                                );
                            }
                            used += 3;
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
                        // WIN-08: one endpoint removed and added again, GAP ms apart.
                        ("cycle", [key, name, count, gap, ..]) => {
                            let input = create_in(EndpointKind::Render, key, name);
                            let (mut made, mut slowest) = (0u32, 0f64);
                            let started = std::time::Instant::now();
                            for _ in 0..number(count) {
                                let t0 = qpc();
                                match checks::create_when_free(c, &input, Duration::from_secs(5)) {
                                    Ok(n) => {
                                        made += 1;
                                        slowest = slowest.max(ms_between(t0, qpc()));
                                        std::thread::sleep(Duration::from_millis(number(gap) as u64));
                                        if let Err(e) = c.remove(n) {
                                            println!("cycle: remove failed with error {e}");
                                            report.check("every removal of the cycle is accepted", false, e);
                                            break;
                                        }
                                    }
                                    Err(e) => {
                                        report.check("every creation of the cycle succeeds", false, e);
                                        break;
                                    }
                                }
                            }
                            report.check(&format!("{made} of {count} cycles ran ({:.0} s; slowest create {slowest:.0} ms)", started.elapsed().as_secs_f64()), made == number(count), made);
                            used = 4;
                        }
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
