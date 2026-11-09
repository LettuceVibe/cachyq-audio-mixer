//! Records and scratch directories shared by the engine's unit-test files
//! (tier U: no PipeWire). Each test file uses a different part.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use cachyq_protocol::product::NODE_PREFIX;
use cachyq_protocol::*;

/// A fresh, empty directory for one test, under Cargo's per-target scratch
/// area (never the real configuration directory).
pub fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("engine-unit").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// `{{NODE_PREFIX}}<rest>`.
pub fn node(rest: &str) -> String {
    format!("{NODE_PREFIX}{rest}")
}

pub fn band(kind: BandKind, freq_hz: f64, gain_db: f64, q: f64) -> EqBand {
    EqBand { kind, freq_hz, gain_db, q }
}

pub fn gate() -> GateParams {
    GateParams { enabled: false, threshold_db: -40.0, attack_ms: 20.0, release_ms: 100.0, hold_ms: 50.0 }
}

pub fn comp() -> CompParams {
    CompParams { enabled: false, threshold_db: -18.0, ratio: 4.0, attack_ms: 20.0, release_ms: 100.0, makeup_db: 0.0 }
}

pub fn limiter() -> LimiterParams {
    LimiterParams { enabled: true, threshold_db: -1.0, release_ms: 20.0 }
}

/// The eight default bands of chapter 30 §2.4, written out.
pub fn default_bands() -> Vec<EqBand> {
    vec![
        band(BandKind::LowShelf, 100.0, 0.0, 0.7),
        band(BandKind::Peak, 400.0, 0.0, 1.0),
        band(BandKind::Peak, 2500.0, 0.0, 1.0),
        band(BandKind::HighShelf, 8000.0, 0.0, 0.7),
        band(BandKind::LowShelf, 300.0, 0.0, 0.7),
        band(BandKind::Peak, 400.0, 0.0, 0.8),
        band(BandKind::Peak, 3000.0, 0.0, 0.8),
        band(BandKind::HighShelf, 3500.0, 0.0, 0.7),
    ]
}

pub fn eq_off() -> EqParams {
    EqParams { enabled: false, bands: default_bands() }
}

pub fn strip(id: u32, kind: StripKind, label: &str) -> StripState {
    StripState {
        id,
        kind,
        label: label.into(),
        hw_key: None,
        online: true,
        gain_db: 0.0,
        mute: false,
        solo: false,
        routes: BTreeMap::new(),
        gate: gate(),
        comp: comp(),
        eq: eq_off(),
        mini: false,
        app_gains: BTreeMap::new(),
    }
}

pub fn virtual_strip(id: u32, label: &str) -> StripState {
    strip(id, StripKind::Virtual, label)
}

pub fn hardware_strip(id: u32, label: &str, device: Option<&str>) -> StripState {
    StripState { hw_key: device.map(str::to_string), ..strip(id, StripKind::Hardware, label) }
}

pub fn bus(id: BusId, label: &str, target: Option<&str>) -> BusState {
    BusState {
        id,
        label: label.into(),
        target_hw_key: target.map(str::to_string),
        waits_for_default: false,
        online: true,
        gain_db: 0.0,
        mute: false,
        limiter: limiter(),
    }
}

pub fn routes(list: &[(BusId, bool)]) -> BTreeMap<BusId, bool> {
    list.iter().copied().collect()
}

pub fn approx(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[track_caller]
pub fn assert_close(actual: f64, expected: f64, tol: f64, what: &str) {
    assert!(approx(actual, expected, tol), "{what}: {actual} is not within {tol} of {expected}");
}

// ---- SPA-JSON, as the filter-chain module reads its arguments ---------------

/// Parses SPA-JSON (relaxed JSON: bare words, `=` or `:` between key and
/// value, optional commas, `#` comments) into a JSON value. Every scalar comes
/// back as a string, so `true`, `0` and `Audio/Sink` compare as text.
pub fn spa_json(text: &str) -> serde_json::Value {
    let mut p = SpaParser { s: text.as_bytes(), i: 0 };
    p.skip();
    let v = if p.peek() == Some(b'{') || p.peek() == Some(b'[') {
        p.value()
    } else {
        // A top level without braces is an object's body.
        p.object_body(None)
    };
    p.skip();
    assert!(p.i >= p.s.len(), "trailing text in SPA-JSON at byte {}: {:?}", p.i, &text[p.i..]);
    v
}

struct SpaParser<'a> {
    s: &'a [u8],
    i: usize,
}

impl SpaParser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    fn skip(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_ascii_whitespace() || c == b',' {
                self.i += 1;
            } else if c == b'#' {
                while let Some(c) = self.peek() {
                    self.i += 1;
                    if c == b'\n' {
                        break;
                    }
                }
            } else {
                break;
            }
        }
    }
    fn value(&mut self) -> serde_json::Value {
        self.skip();
        match self.peek() {
            Some(b'{') => {
                self.i += 1;
                self.object_body(Some(b'}'))
            }
            Some(b'[') => {
                self.i += 1;
                let mut out = Vec::new();
                loop {
                    self.skip();
                    match self.peek() {
                        Some(b']') => {
                            self.i += 1;
                            break;
                        }
                        None => panic!("unterminated array"),
                        _ => out.push(self.value()),
                    }
                }
                serde_json::Value::Array(out)
            }
            Some(b'"') => serde_json::Value::String(self.string()),
            Some(_) => serde_json::Value::String(self.word()),
            None => panic!("value expected at end of SPA-JSON"),
        }
    }
    fn object_body(&mut self, close: Option<u8>) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        loop {
            self.skip();
            match (self.peek(), close) {
                (Some(c), Some(end)) if c == end => {
                    self.i += 1;
                    break;
                }
                (None, None) => break,
                (None, Some(_)) => panic!("unterminated object"),
                _ => {}
            }
            let key = if self.peek() == Some(b'"') { self.string() } else { self.word() };
            self.skip();
            if matches!(self.peek(), Some(b'=') | Some(b':')) {
                self.i += 1;
            }
            let v = self.value();
            map.insert(key, v);
        }
        serde_json::Value::Object(map)
    }
    fn string(&mut self) -> String {
        self.i += 1; // opening quote
        let mut out = Vec::new();
        while let Some(c) = self.peek() {
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).expect("UTF-8"),
                b'\\' => {
                    let e = self.peek().expect("escape");
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        other => out.push(other),
                    }
                }
                other => out.push(other),
            }
        }
        panic!("unterminated string")
    }
    fn word(&mut self) -> String {
        let start = self.i;
        while let Some(c) = self.peek() {
            if c.is_ascii_whitespace() || b"{}[]=:,\"#".contains(&c) {
                break;
            }
            self.i += 1;
        }
        assert!(self.i > start, "unexpected {:?} in SPA-JSON at byte {}", self.peek().map(char::from), start);
        String::from_utf8(self.s[start..self.i].to_vec()).expect("UTF-8")
    }
}

/// A channel list written either as `[FL, FR]` or as `"FL,FR"`.
pub fn positions(v: &serde_json::Value) -> Vec<String> {
    match v {
        serde_json::Value::Array(a) => a.iter().map(|x| x.as_str().unwrap().to_string()).collect(),
        serde_json::Value::String(s) => s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
        other => panic!("not a position list: {other}"),
    }
}
