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
  check-hello-race      a Hello in flight while the handle closes leaves nothing behind
  open | close          open or close the control handle (kept until exit)
  hello                 send Hello with the epoch 100 ms from now
  create r|c KEY NAME   create an endpoint, print its number
  map N | remove N | status N | remove-all
  clock N               compare the driver's clock with this process's, on mapped endpoint N
  engine N r|c MS [AT LEN]  stand in for the engine on mapped endpoint N for MS ms,
                        standing still for LEN ms after AT ms if given
  cycle KEY NAME N GAP  create and remove one render endpoint N times, GAP ms apart
  list                  every audio endpoint Windows knows, in every state
  wait-active NAME MS   wait until an endpoint whose id is NAME or whose name contains it is active
  wait-inactive NAME MS wait until none is
  volume NAME           the endpoint's own volume and mute switch
  effects NAME          the effects Windows lists for a shared stream on it
  pin-names             ask every filter of the driver for its pin names, also into bad buffers
  play3 NAME MS         play with the smallest shared period the endpoint offers
  playx NAME MS         try to open it in exclusive mode
  play NAME MS          play a 1 kHz sine at 0.5 into it, shared mode
  play-hz NAME MS HZ    play a sine of HZ at 0.5 into it, shared mode
  rec NAME MS           record from it and measure what arrives
  rec-after NAME MS SKIP  record like rec, measuring only what arrives after SKIP ms
  places OUT IN GAP [MS]  one player puts a single-sample impulse at 0.5 every GAP ms (exact
                        stream frames) into OUT; a default-mode then a raw-mode recorder on
                        IN, MS each (3000), find where in the period each arrives (WIN-32)
  latency OUT IN N GAP [FRAMES]  play N impulses (FRAMES long, 48 = 1 ms by default, at 0.5),
                        GAP ms apart, into render endpoint OUT; time each one's arrival
                        on capture endpoint IN (WIN-09)
  stall-probe MS LATE   for MS ms, print each time a thread kept on one processor (and one free thread),
                        all under Pro Audio, is woken LATE ms or more after the time it asked for
  wait MS               sleep
  hang                  sleep for ever (to be killed)
With CACHYQ_VADCTL_EVENTS=<path> the players and recorders add every glitch and every fault of
their own to that file as it happens (a report lists only the first 50); one file per process.";

    fn print_latency(r: &cachyq_vadctl::audio::LatencyReport, frames: usize, mode: &str) {
        println!("latency{mode}: {} ({} Hz, buffer {} frames) to {} ({} Hz)", r.out_name, r.out_rate, r.out_buffer_frames, r.in_name, r.in_rate);
        for (k, a) in r.arrivals.iter().enumerate() {
            println!(
                "latency {}: {:.2} ms from the write, {:.2} ms from the estimated play-out ({} frames queued ahead), level {:.4}",
                k + 1,
                a.from_write_ms(),
                a.from_play_out_ms(),
                a.sent.queued_ahead,
                a.level
            );
        }
        match cachyq_vadctl::latency::summarise(&r.arrivals) {
            Some(s) => println!(
                "latency{mode}: {} of {} arrived; from the write average {:.2} ms, largest {:.2} ms; from the play-out average {:.2} ms, largest {:.2} ms; {:.0} frames queued ahead on average",
                s.count, r.sent, s.from_write_avg, s.from_write_max, s.from_play_out_avg, s.from_play_out_max, s.queued_avg
            ),
            None => println!("latency{mode}: none of {} arrived", r.sent),
        }
        println!(
            "latency{mode}: impulses of {frames} frame(s); {} lost, {} stray loud moments, loudest sample recorded {:.4}, ended with {:x?}",
            r.lost, r.strays, r.in_peak, r.ended_with
        );
        if r.strays > 0 {
            println!("latency{mode}: {} is not quiet: something else reaches it, so arrivals may be paired with the wrong sound; mute or unroute everything else on that path", r.in_name);
        }
    }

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
        // Windows carries no audio for a program started outside a desktop
        // session (over SSH, say) unless a user is logged on at the desktop:
        // streams run, and only silence passes.
        if args.iter().any(|a| matches!(a.as_str(), "play" | "play-hz" | "rec" | "rec-after" | "engine" | "latency" | "places")) && !cachyq_vadctl::audio::someone_is_logged_on() {
            println!("WARNING: nobody is logged on at the desktop; Windows will pass only silence");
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
                "check-hello-race" => checks::hello_against_close(&mut report),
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
                "volume" if !rest.is_empty() => {
                    match cachyq_vadctl::audio::find_active(&rest[0]) {
                        Ok(Some((info, device))) => println!("volume {}: {:?}", info.name, cachyq_vadctl::audio::volume(&device)),
                        other => println!("volume: no active endpoint like {} ({other:?})", rest[0]),
                    }
                    used = 1;
                }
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
                // The review's probe: can the pin-name answer be made to write where it must not?
                "pin-names" => {
                    let probes = cachyq_vadctl::ks::probe_pin_names();
                    report.check("the driver's audio filters are found", !probes.is_empty(), probes.len());
                    for p in probes {
                        println!("pin {} of {}: name {:?}", p.pin, p.filter, p.name);
                        report.check(&format!("pin {}: an answer buffer with no access is refused, not written", p.pin), p.into_no_access.is_err(), p.into_no_access);
                        report.check(&format!("pin {}: a read-only answer buffer is refused, not written", p.pin), p.into_read_only.is_err(), p.into_read_only);
                    }
                }
                "play3" | "playx" if rest.len() >= 2 => {
                    let run = Duration::from_millis(number(&rest[1]) as u64);
                    match cachyq_vadctl::audio::find_active(&rest[0]) {
                        Ok(Some((info, device))) => {
                            if args[i] == "play3" {
                                println!("{}: shared periods (default, fundamental, least, most) {:?}", info.name, cachyq_vadctl::audio::shared_periods(&device));
                                println!("play3 {}: {:x?}", info.name, cachyq_vadctl::audio::play_small_period(&device, run, 0.5));
                            } else {
                                println!("playx {}: exclusive open {:?}", info.name, cachyq_vadctl::audio::try_exclusive(&device));
                            }
                        }
                        other => println!("{}: no active endpoint like {} ({other:?})", args[i], rest[0]),
                    }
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
                "effects" if !rest.is_empty() => {
                    match cachyq_vadctl::audio::find_active(&rest[0]) {
                        Ok(Some((info, device))) => match cachyq_vadctl::audio::effects(&device) {
                            Ok(list) if list.is_empty() => println!("effects {}: none listed", info.name),
                            Ok(list) => {
                                for (name, on, settable) in list {
                                    println!("effects {}: {name}: {}{}", info.name, if on { "on" } else { "off" }, if settable { ", a program can switch it" } else { "" });
                                }
                            }
                            Err(e) => println!("effects {}: {e}", info.name),
                        },
                        other => println!("effects: no active endpoint like {} ({other:?})", rest[0]),
                    }
                    used = 1;
                }
                "rec-after" if rest.len() >= 3 => {
                    let run = Duration::from_millis(number(&rest[1]) as u64);
                    let skip = Duration::from_millis(number(&rest[2]) as u64);
                    match cachyq_vadctl::audio::find_active(&rest[0]) {
                        Ok(Some((info, device))) => {
                            println!("rec-after {} [{}], the first {} ms not measured: {:x?}", info.name, info.id, rest[2], cachyq_vadctl::audio::record_after(&device, run, skip));
                        }
                        other => println!("rec-after: no active endpoint like {} ({other:?})", rest[0]),
                    }
                    used = 3;
                }
                "play-hz" if rest.len() >= 3 => {
                    let run = Duration::from_millis(number(&rest[1]) as u64);
                    let hz = rest[2].parse::<f64>().unwrap_or(1000.0);
                    match cachyq_vadctl::audio::find_active(&rest[0]) {
                        Ok(Some((info, device))) => {
                            println!("play-hz {} [{}] {hz} Hz: {:x?}", info.name, info.id, cachyq_vadctl::audio::play_hz(&device, run, 0.5, hz));
                        }
                        other => println!("play-hz: no active endpoint like {} ({other:?})", rest[0]),
                    }
                    used = 3;
                }
                "places" if rest.len() >= 3 => {
                    use cachyq_vadctl::latency::{circular_apart, decibels, spread};
                    let gap = Duration::from_millis(number(&rest[2]) as u64);
                    let each = Duration::from_millis(number(&rest.get(3).cloned().unwrap_or_else(|| "3000".into())) as u64);
                    if rest.len() >= 4 {
                        used = 1;
                    }
                    match cachyq_vadctl::audio::impulse_places(&rest[0], &rest[1], gap, each) {
                        Ok(runs) => {
                            let period = gap.as_secs_f64() * 1000.0;
                            for (raw, places, levels) in &runs {
                                let mode = if *raw { "raw" } else { "default" };
                                let (lo, hi) = levels.iter().map(|l| decibels(*l, 0.5)).fold((f64::MAX, f64::MIN), |(lo, hi), d| (lo.min(d), hi.max(d)));
                                println!(
                                    "places, {mode} mode: {} impulses, at {:?} ms in the {period:.0} ms period (spread {:.2} ms), {lo:+.3} to {hi:+.3} dB of 0.5",
                                    places.len(),
                                    places.iter().map(|p| (p * 100.0).round() / 100.0).collect::<Vec<_>>(),
                                    spread(places, period)
                                );
                                report.check(&format!("{mode} mode: at least 5 impulses arrived"), places.len() >= 5, places.len());
                                report.check(&format!("{mode} mode: every impulse within 0.1 dB of 0.5"), !levels.is_empty() && lo >= -0.1 && hi <= 0.1, (lo, hi));
                            }
                            if let [(_, default, _), (_, raw, _)] = &runs[..] {
                                match circular_apart(default, raw, period) {
                                    Some(apart) => {
                                        println!("places: default mode {apart:+.3} ms from raw mode ({:+.1} frames)", apart * 48.0);
                                        report.check("default-mode impulses at the same place as raw-mode ones, within 48 frames", apart.abs() * 48.0 <= 48.0, apart);
                                    }
                                    None => report.check("impulses in both modes", false, (default.len(), raw.len())),
                                }
                            }
                        }
                        Err(e) => {
                            println!("places: {e}");
                            report.check("the streams opened", false, e);
                        }
                    }
                    used += 3;
                }
                "latency" if rest.len() >= 4 => {
                    let (count, gap) = (number(&rest[2]), Duration::from_millis(number(&rest[3]) as u64));
                    // An optional fifth argument: the impulse's length in frames.
                    let frames = match rest.get(4).and_then(|f| f.parse::<usize>().ok()) {
                        Some(f) => {
                            used = 1;
                            f
                        }
                        None => cachyq_vadctl::latency::IMPULSE_FRAMES,
                    };
                    match cachyq_vadctl::audio::latency(&rest[0], &rest[1], count, gap, frames, None) {
                        Ok(r) => {
                            print_latency(&r, frames, "");
                            report.check(&format!("every one of the {count} impulses arrived"), r.sent == count && r.lost == 0 && r.arrivals.len() as u32 == count, r.lost);
                            report.check("nothing else was loud on the capture side", r.strays == 0, r.strays);
                        }
                        Err(e) => {
                            println!("latency: {e}");
                            report.check("the latency streams opened", false, e);
                        }
                    }
                    used += 4;
                }
                "stall-probe" if rest.len() >= 2 => {
                    let run = Duration::from_millis(number(&rest[0]) as u64);
                    let threshold = Duration::from_millis(number(&rest[1]).max(1) as u64);
                    println!("stall-probe, lines from {} ms: {:?}", rest[1], cachyq_vadctl::stall::probe(run, Duration::from_millis(2), threshold));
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
                        // Compares the driver's clock with this process's: clock N
                        ("clock", [n, ..]) => {
                            let Some(&block) = blocks.get(&number(n)) else {
                                println!("clock: map endpoint {n} first");
                                return 2;
                            };
                            let control = unsafe { &*(block as *const contract::EndpointControl) };
                            use std::sync::atomic::Ordering::Relaxed;
                            let (epoch, frequency) = (control.epoch_qpc.load(Relaxed), control.qpc_frequency.load(Relaxed));
                            for _ in 0..3 {
                                // Catch the driver's frame count just as it changes.
                                let before = control.driver_frames.load(Relaxed);
                                let mut seen = before;
                                while seen == before {
                                    seen = control.driver_frames.load(Relaxed);
                                    std::hint::spin_loop();
                                }
                                let mine = contract::stream_position(qpc() - epoch, frequency);
                                println!(
                                    "clock {n}: the driver is at frame {seen}, this process at frame {mine}: {:+} frames apart",
                                    mine as i64 - seen as i64
                                );
                                std::thread::sleep(Duration::from_millis(333));
                            }
                            let frames = control.buffer_frames.load(Relaxed).max(1);
                            let position = contract::stream_position(qpc() - control.stream_run_qpc.load(Relaxed), frequency);
                            let (mut loud, mut peak, mut first_loud) = (0u32, 0i64, None);
                            for i in 0..contract::BUFFER_FRAMES {
                                let at = block + contract::EndpointLayout::frame(i as u64, contract::BUFFER_FRAMES);
                                let sample = unsafe { std::ptr::read_volatile(at as *const i32) } as i64;
                                if sample != 0 {
                                    loud += 1;
                                    first_loud.get_or_insert(i);
                                }
                                peak = peak.max(sample.abs());
                            }
                            println!(
                                "clock {n}: buffer of {frames} frames, {loud} not silent (first at {first_loud:?}), peak {:.4}, position slot {}",
                                peak as f64 / 2_147_483_648.0,
                                position % frames as u64
                            );
                            println!(
                                "clock {n}: stream running {}, started {:.1} ms ago by this process's counter",
                                control.running.load(Relaxed),
                                ms_between(control.stream_run_qpc.load(Relaxed), qpc())
                            );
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
