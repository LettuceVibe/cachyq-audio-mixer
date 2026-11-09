//! Parameter writes: volume, mute and plugin controls, as `Props` pods
//! (chapter 20 §8, chapter 40 §2–§4).

use cachyq_protocol::{BandKind, CompParams, EqParams, GateParams, LimiterParams};

/// One control key and its value at the port.
pub type Control = (String, f32);

/// What one `Props` write carries.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Props {
    pub channel_volumes: Option<Vec<f32>>,
    pub mute: Option<bool>,
    pub params: Option<Vec<Control>>,
}

/// A field of the `params` struct as it appears in the pod.
#[derive(Debug, Clone, PartialEq)]
pub enum ParamField {
    Str(String),
    Float(f32),
}

/// A `Props` pod read back.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DecodedProps {
    /// The object type's name (`Props`).
    pub object_type: String,
    /// The object id's name (`Props`).
    pub object_id: String,
    pub channel_volumes: Option<Vec<f32>>,
    pub mute: Option<bool>,
    pub params: Option<Vec<ParamField>>,
}

/// g = 10^(dB/20), no floor (plugin ports).
pub fn db_to_linear(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// The inverse of `db_to_linear`.
pub fn linear_to_db(g: f64) -> f64 {
    20.0 * g.log10()
}

/// At or below this a fader gain is silence.
pub const SILENCE_DB: f64 = -71.0;

/// Linear volume for a fader gain: 0 at or below −71 dB and for −∞.
pub fn volume_gain(db: f64) -> f32 {
    // `!(db > …)` also catches NaN.
    if !(db > SILENCE_DB) {
        0.0
    } else {
        db_to_linear(db) as f32
    }
}

pub fn volume_props(db: f64) -> Props {
    let g = volume_gain(db);
    Props { channel_volumes: Some(vec![g, g]), ..Props::default() }
}

pub fn mute_props(mute: bool) -> Props {
    Props { mute: Some(mute), ..Props::default() }
}

pub fn control_props(controls: Vec<Control>) -> Props {
    Props { params: Some(controls), ..Props::default() }
}

// ---- the pod format ----------------------------------------------------------
//
// A pod is a 32-bit body size and a 32-bit type, then the body padded to a
// multiple of 8 bytes. Only the shapes a `Props` write needs are produced.

const POD_BOOL: u32 = 2;
const POD_ID: u32 = 3;
const POD_INT: u32 = 4;
const POD_LONG: u32 = 5;
const POD_FLOAT: u32 = 6;
const POD_DOUBLE: u32 = 7;
const POD_STRING: u32 = 8;
const POD_ARRAY: u32 = 13;
const POD_STRUCT: u32 = 14;
const POD_OBJECT: u32 = 15;

/// `SPA_TYPE_OBJECT_Props`.
pub const OBJECT_PROPS: u32 = 0x40002;
/// `SPA_PARAM_Props`.
pub const PARAM_PROPS: u32 = 2;
const PROP_MUTE: u32 = 0x10004;
const PROP_CHANNEL_VOLUMES: u32 = 0x10008;
const PROP_PARAMS: u32 = 0x80001;

fn pad8(v: &mut Vec<u8>) {
    while v.len() % 8 != 0 {
        v.push(0);
    }
}

fn pod(kind: u32, body: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(8 + body.len() + 7);
    v.extend_from_slice(&(body.len() as u32).to_ne_bytes());
    v.extend_from_slice(&kind.to_ne_bytes());
    v.extend_from_slice(body);
    pad8(&mut v);
    v
}

fn pod_float(f: f32) -> Vec<u8> {
    pod(POD_FLOAT, &f.to_ne_bytes())
}

fn pod_string(s: &str) -> Vec<u8> {
    let mut body = s.as_bytes().to_vec();
    body.push(0);
    pod(POD_STRING, &body)
}

/// Encodes a write as a `Props` object pod.
pub fn encode_props(props: &Props) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&OBJECT_PROPS.to_ne_bytes());
    body.extend_from_slice(&PARAM_PROPS.to_ne_bytes());
    let mut prop = |key: u32, value: Vec<u8>| {
        body.extend_from_slice(&key.to_ne_bytes());
        body.extend_from_slice(&0u32.to_ne_bytes());
        body.extend_from_slice(&value);
    };
    if let Some(m) = props.mute {
        prop(PROP_MUTE, pod(POD_BOOL, &(m as i32).to_ne_bytes()));
    }
    if let Some(vols) = &props.channel_volumes {
        let mut a = Vec::new();
        a.extend_from_slice(&4u32.to_ne_bytes()); // child size
        a.extend_from_slice(&POD_FLOAT.to_ne_bytes());
        for v in vols {
            a.extend_from_slice(&v.to_ne_bytes());
        }
        prop(PROP_CHANNEL_VOLUMES, pod(POD_ARRAY, &a));
    }
    if let Some(params) = &props.params {
        let mut st = Vec::new();
        for (k, v) in params {
            st.extend(pod_string(k));
            st.extend(pod_float(*v));
        }
        prop(PROP_PARAMS, pod(POD_STRUCT, &st));
    }
    pod(POD_OBJECT, &body)
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|x| u32::from_ne_bytes([x[0], x[1], x[2], x[3]]))
}

/// One pod at the start of `b`: its type, its body and the padded length.
fn split_pod(b: &[u8]) -> Option<(u32, &[u8], usize)> {
    let size = u32_at(b, 0)? as usize;
    let kind = u32_at(b, 4)?;
    let body = b.get(8..8 + size)?;
    let total = (8 + size + 7) & !7;
    Some((kind, body, total.min(b.len())))
}

/// A number pod as f32, whatever its numeric type.
fn number(kind: u32, body: &[u8]) -> Option<f32> {
    let f4 = |b: &[u8]| b.get(..4).map(|x| [x[0], x[1], x[2], x[3]]);
    let f8 = |b: &[u8]| b.get(..8).map(|x| [x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]]);
    match kind {
        POD_FLOAT => f4(body).map(f32::from_ne_bytes),
        POD_DOUBLE => f8(body).map(|x| f64::from_ne_bytes(x) as f32),
        POD_INT | POD_BOOL | POD_ID => f4(body).map(|x| i32::from_ne_bytes(x) as f32),
        POD_LONG => f8(body).map(|x| i64::from_ne_bytes(x) as f32),
        _ => None,
    }
}

fn type_name(object_type: u32) -> String {
    if object_type == OBJECT_PROPS { "Props".into() } else { format!("{object_type:#x}") }
}

fn id_name(id: u32) -> String {
    if id == PARAM_PROPS { "Props".into() } else { id.to_string() }
}

/// Reads a `Props` object pod back.
pub fn decode_props(pod_bytes: &[u8]) -> Option<DecodedProps> {
    let (kind, body, _) = split_pod(pod_bytes)?;
    if kind != POD_OBJECT {
        return None;
    }
    let mut out = DecodedProps {
        object_type: type_name(u32_at(body, 0)?),
        object_id: id_name(u32_at(body, 4)?),
        ..DecodedProps::default()
    };
    let mut at = 8;
    while at + 16 <= body.len() {
        let key = u32_at(body, at)?;
        let (vkind, vbody, len) = split_pod(&body[at + 8..])?;
        match key {
            PROP_MUTE if vkind == POD_BOOL => out.mute = Some(u32_at(vbody, 0)? != 0),
            PROP_CHANNEL_VOLUMES if vkind == POD_ARRAY => {
                let child_size = u32_at(vbody, 0)? as usize;
                let child_kind = u32_at(vbody, 4)?;
                if child_size > 0 {
                    let vols = vbody[8..].chunks_exact(child_size).filter_map(|c| number(child_kind, c)).collect();
                    out.channel_volumes = Some(vols);
                }
            }
            PROP_PARAMS if vkind == POD_STRUCT => {
                let mut fields = Vec::new();
                let mut i = 0;
                while i + 8 <= vbody.len() {
                    let (fkind, fbody, flen) = split_pod(&vbody[i..])?;
                    if fkind == POD_STRING {
                        let text = fbody.split(|&c| c == 0).next().unwrap_or(&[]);
                        fields.push(ParamField::Str(String::from_utf8_lossy(text).into_owned()));
                    } else if let Some(f) = number(fkind, fbody) {
                        fields.push(ParamField::Float(f));
                    }
                    i += flen.max(8);
                }
                out.params = Some(fields);
            }
            _ => {}
        }
        at += 8 + len.max(8);
    }
    Some(out)
}

/// Every gate key, in one write.
pub fn gate_controls(gate: &GateParams) -> Vec<Control> {
    vec![
        ("gate:enabled".into(), flag(gate.enabled)),
        ("gate:gt".into(), db_to_linear(gate.threshold_db) as f32),
        ("gate:at".into(), gate.attack_ms as f32),
        ("gate:rt".into(), gate.release_ms as f32),
        ("gate:hold".into(), gate.hold_ms as f32),
    ]
}

/// Every compressor key, in one write.
pub fn comp_controls(comp: &CompParams) -> Vec<Control> {
    vec![
        ("comp:enabled".into(), flag(comp.enabled)),
        ("comp:al".into(), db_to_linear(comp.threshold_db) as f32),
        ("comp:cr".into(), comp.ratio as f32),
        ("comp:at".into(), comp.attack_ms as f32),
        ("comp:rt".into(), comp.release_ms as f32),
        ("comp:mk".into(), db_to_linear(comp.makeup_db) as f32),
    ]
}

/// Every limiter key, in one write. Gain boost and automatic level
/// regulation are always switched off, so the threshold is a plain ceiling.
pub fn limiter_controls(limiter: &LimiterParams) -> Vec<Control> {
    vec![
        ("lim:enabled".into(), flag(limiter.enabled)),
        ("lim:th".into(), db_to_linear(limiter.threshold_db) as f32),
        ("lim:rt".into(), limiter.release_ms as f32),
        ("lim:boost".into(), 0.0),
        ("lim:alr".into(), 0.0),
    ]
}

/// The enable key and all sixteen slots (chapter 40 §2.2, §4.2). A slot past
/// the end of the band list is only switched off.
pub fn eq_controls(eq: &EqParams) -> Vec<Control> {
    let mut c: Vec<Control> = vec![("eq:enabled".into(), flag(eq.enabled))];
    for slot in 0..cachyq_protocol::EQ_SLOTS {
        match eq.bands.get(slot) {
            Some(b) => {
                c.push((format!("eq:ft_{slot}"), filter_type(Some(b.kind)) as f32));
                c.push((format!("eq:f_{slot}"), b.freq_hz.clamp(10.0, 24_000.0) as f32));
                c.push((format!("eq:g_{slot}"), db_to_linear(b.gain_db) as f32));
                c.push((format!("eq:q_{slot}"), b.q.clamp(0.0, 100.0) as f32));
            }
            None => c.push((format!("eq:ft_{slot}"), 0.0)),
        }
    }
    c
}

fn flag(on: bool) -> f32 {
    if on { 1.0 } else { 0.0 }
}

/// The plugin's filter-type code for a band kind; `None` (an unused slot) is
/// off.
pub fn filter_type(kind: Option<BandKind>) -> u32 {
    match kind {
        None => 0,
        Some(BandKind::Peak) => 1,
        Some(BandKind::HighShelf) => 3,
        Some(BandKind::LowShelf) => 5,
    }
}
