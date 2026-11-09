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
pub fn db_to_linear(_db: f64) -> f64 {
    todo!("B2: chapter 40 §3.1")
}

/// The inverse of `db_to_linear`.
pub fn linear_to_db(_g: f64) -> f64 {
    todo!("B2: chapter 40 §3.1")
}

/// Linear volume for a fader gain: 0 at or below −71 dB and for −∞.
pub fn volume_gain(_db: f64) -> f32 {
    todo!("B2: chapter 20 §8")
}

pub fn volume_props(_db: f64) -> Props {
    todo!("B2: chapter 20 §8")
}

pub fn mute_props(_mute: bool) -> Props {
    todo!("B2: chapter 20 §8")
}

pub fn control_props(_controls: Vec<Control>) -> Props {
    todo!("B2: chapter 20 §8")
}

/// Encodes a write as a `Props` object pod.
pub fn encode_props(_props: &Props) -> Vec<u8> {
    todo!("B2: chapter 20 §8")
}

/// Reads a `Props` object pod back.
pub fn decode_props(_pod: &[u8]) -> Option<DecodedProps> {
    todo!("B2: chapter 20 §8")
}

/// Every gate key, in one write.
pub fn gate_controls(_gate: &GateParams) -> Vec<Control> {
    todo!("B2: chapter 40 §2.2")
}

/// Every compressor key, in one write.
pub fn comp_controls(_comp: &CompParams) -> Vec<Control> {
    todo!("B2: chapter 40 §2.2")
}

/// Every limiter key, in one write.
pub fn limiter_controls(_limiter: &LimiterParams) -> Vec<Control> {
    todo!("B2: chapter 40 §2.2")
}

/// The enable key and all sixteen slots (chapter 40 §2.2, §4.2).
pub fn eq_controls(_eq: &EqParams) -> Vec<Control> {
    todo!("B2: chapter 40 §2.2, §4.2")
}

/// The plugin's filter-type code for a band kind; `None` (an unused slot) is
/// off.
pub fn filter_type(_kind: Option<BandKind>) -> u32 {
    todo!("B2: chapter 40 §2.2")
}
