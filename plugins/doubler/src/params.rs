use crate::dsp::{VoiceSet, NV};
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use std::sync::Arc;

pub const W: u32 = 960;
pub const H: u32 = 600;

fn fmt(unit: &'static str, digits: usize, signed: bool) -> Arc<dyn Fn(f32) -> String + Send + Sync> {
    Arc::new(move |v| {
        let v = if v.abs() < 0.5 * 10f32.powi(-(digits as i32)) { 0.0 } else { v };
        if signed {
            format!("{v:+.digits$}{unit}")
        } else {
            format!("{v:.digits$}{unit}")
        }
    })
}
/// typed values: "12.5", "12,5", "-6 dB", "+3dB", "20 ms", "50%", "-12 c"; units in any case
fn parse(units: &'static [&'static str]) -> Arc<dyn Fn(&str) -> Option<f32> + Send + Sync> {
    Arc::new(move |s| {
        let mut t = s.trim().to_lowercase().replace(',', ".");
        for u in units {
            t = t.trim_end_matches(&u.to_lowercase()).trim().to_string();
        }
        t.trim().parse::<f32>().ok().filter(|v| v.is_finite())
    })
}
/// pan: "-20", "+20°", "L20" / "L 20" (left = minus), "R20", "C" / "center"
fn pan_parse() -> Arc<dyn Fn(&str) -> Option<f32> + Send + Sync> {
    let num = parse(&["°", "deg"]);
    Arc::new(move |s| {
        let t = s.trim().to_lowercase();
        if t == "c" || t == "center" || t == "centre" {
            return Some(0.0);
        }
        if let Some(r) = t.strip_prefix('l') {
            return num(r).map(|v| -v.abs());
        }
        if let Some(r) = t.strip_prefix('r') {
            return num(r).map(|v| v.abs());
        }
        num(&t)
    })
}
fn hz_fmt() -> Arc<dyn Fn(f32) -> String + Send + Sync> {
    Arc::new(|v| if v >= 1000.0 { format!("{:.2} kHz", v / 1000.0) } else { format!("{v:.0} Hz") })
}
/// "6300", "6300 Hz", "6.3k", "6,3 kHz", "6k3"
pub fn parse_hz(s: &str) -> Option<f32> {
    let t = s.trim().to_lowercase().replace(',', ".").replace(' ', "");
    let t = t.trim_end_matches("hz");
    let v = if let Some(i) = t.find('k') {
        let (a, b) = t.split_at(i);
        let b = &b[1..];
        let whole: f32 = if a.is_empty() { 0.0 } else { a.parse().ok()? };
        if b.is_empty() {
            whole * 1000.0
        } else {
            (whole + format!("0.{b}").parse::<f32>().ok()?) * 1000.0
        }
    } else {
        t.parse().ok()?
    };
    Some(v).filter(|v: &f32| v.is_finite())
}
fn hz_parse() -> Arc<dyn Fn(&str) -> Option<f32> + Send + Sync> {
    Arc::new(parse_hz)
}

#[derive(Params)]
pub struct VoiceParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "gain"]
    pub gain: FloatParam,
    #[id = "pan"]
    pub pan: FloatParam,
    #[id = "delay"]
    pub delay: FloatParam,
    #[id = "fb"]
    pub feedback: FloatParam,
    #[id = "oct"]
    pub octave: BoolParam,
    #[id = "det"]
    pub detune: FloatParam,
    #[id = "depth"]
    pub depth: FloatParam,
    #[id = "rate"]
    pub rate: FloatParam,
}

impl VoiceParams {
    fn new(i: usize) -> Self {
        let d = VoiceSet::default_for(i);
        let n = |s: &str| format!("Voice {} {}", i + 1, s);
        Self {
            on: BoolParam::new(n("On"), d.on),
            gain: FloatParam::new(n("Gain"), d.gain_db as f32, FloatRange::Linear { min: -48.0, max: 0.0 }).with_step_size(0.1).with_value_to_string(fmt(" dB", 1, false)).with_string_to_value(parse(&["dB"])),
            pan: FloatParam::new(n("Pan"), d.pan_deg as f32, FloatRange::Linear { min: -45.0, max: 45.0 }).with_step_size(0.5).with_value_to_string(fmt("°", 1, true)).with_string_to_value(pan_parse()),
            delay: FloatParam::new(n("Delay"), d.delay_ms as f32, FloatRange::Skewed { min: 0.0, max: 100.0, factor: FloatRange::skew_factor(-1.0) }).with_step_size(0.1).with_value_to_string(fmt(" ms", 1, false)).with_string_to_value(parse(&["ms"])),
            feedback: FloatParam::new(n("Feedback"), 0.0, FloatRange::Linear { min: 0.0, max: 100.0 }).with_step_size(1.0).with_value_to_string(fmt(" %", 0, false)).with_string_to_value(parse(&["%"])),
            octave: BoolParam::new(n("Octave Down"), false),
            detune: FloatParam::new(n("Detune"), d.detune_ct as f32, FloatRange::Linear { min: -100.0, max: 100.0 }).with_step_size(0.1).with_value_to_string(fmt(" c", 1, true)).with_string_to_value(parse(&["cents", "ct", "c"])),
            depth: FloatParam::new(n("Mod Depth"), 0.0, FloatRange::Linear { min: -200.0, max: 200.0 }).with_step_size(0.1).with_value_to_string(fmt(" c", 1, true)).with_string_to_value(parse(&["cents", "ct", "c"])),
            rate: FloatParam::new(n("Mod Rate"), 1.0, FloatRange::Skewed { min: 0.1, max: 200.0, factor: FloatRange::skew_factor(-2.2) }).with_step_size(0.01).with_value_to_string(fmt(" Hz", 2, false)).with_string_to_value(parse(&["Hz"])),
        }
    }
    pub fn set(&self) -> VoiceSet {
        VoiceSet {
            on: self.on.value(),
            gain_db: self.gain.value() as f64,
            pan_deg: self.pan.value() as f64,
            delay_ms: self.delay.value() as f64,
            feedback: self.feedback.value() as f64 / 100.0,
            octave: self.octave.value(),
            detune_ct: self.detune.value() as f64,
            depth_ct: self.depth.value() as f64,
            rate_hz: self.rate.value() as f64,
        }
    }
}

#[derive(Enum, PartialEq, Clone, Copy, Debug)]
pub enum Range {
    #[name = "20 Hz"]
    Low20,
    #[name = "80 Hz"]
    Low80,
}

#[derive(Enum, PartialEq, Clone, Copy, Debug)]
pub enum Input {
    #[name = "L+R"]
    Sum,
    #[name = "L / R"]
    Split,
}

#[derive(Params)]
pub struct DoublerParams {
    #[persist = "editor-state"]
    pub editor_state: Arc<EguiState>,
    #[nested(array, group = "Voice")]
    pub voices: [VoiceParams; NV],
    #[id = "d_on"]
    pub direct_on: BoolParam,
    #[id = "d_gain"]
    pub direct_gain: FloatParam,
    #[id = "d_pan"]
    pub direct_pan: FloatParam,
    #[id = "lo_on"]
    pub lo_on: BoolParam,
    #[id = "lo_gain"]
    pub lo_gain: FloatParam,
    #[id = "lo_freq"]
    pub lo_freq: FloatParam,
    #[id = "hi_on"]
    pub hi_on: BoolParam,
    #[id = "hi_gain"]
    pub hi_gain: FloatParam,
    #[id = "hi_freq"]
    pub hi_freq: FloatParam,
    #[id = "align"]
    pub align: BoolParam,
    #[id = "fb_hpf"]
    pub fb_hpf: FloatParam,
    #[id = "range"]
    pub range: EnumParam<Range>,
    #[id = "input"]
    pub input: EnumParam<Input>,
    #[id = "human"]
    pub humanize: FloatParam,
    #[id = "out"]
    pub output: FloatParam,
    #[id = "bypass"]
    pub bypass: BoolParam,
}

impl Default for DoublerParams {
    fn default() -> Self {
        let shelf = |name: &str, v: f32| FloatParam::new(name, v, FloatRange::Linear { min: -24.0, max: 12.0 }).with_step_size(0.1).with_value_to_string(fmt(" dB", 1, true)).with_string_to_value(parse(&["dB"]));
        let freq = |name: &str, v: f32, lo: f32, hi: f32| FloatParam::new(name, v, FloatRange::Skewed { min: lo, max: hi, factor: FloatRange::skew_factor(-2.0) }).with_step_size(1.0).with_value_to_string(hz_fmt()).with_string_to_value(hz_parse());
        Self {
            editor_state: EguiState::from_size(W, H),
            voices: std::array::from_fn(VoiceParams::new),
            direct_on: BoolParam::new("Direct On", true),
            direct_gain: FloatParam::new("Direct Gain", 0.0, FloatRange::Linear { min: -48.0, max: 0.0 }).with_step_size(0.1).with_value_to_string(fmt(" dB", 1, false)).with_string_to_value(parse(&["dB"])),
            direct_pan: FloatParam::new("Direct Pan", 0.0, FloatRange::Linear { min: -45.0, max: 45.0 }).with_step_size(0.5).with_value_to_string(fmt("°", 1, true)).with_string_to_value(pan_parse()),
            lo_on: BoolParam::new("Low Shelf On", true),
            lo_gain: shelf("Low Shelf Gain", -6.0),
            lo_freq: freq("Low Shelf Freq", 156.0, 16.0, 1600.0),
            hi_on: BoolParam::new("High Shelf On", false),
            hi_gain: shelf("High Shelf Gain", 0.0),
            hi_freq: freq("High Shelf Freq", 5990.0, 1000.0, 21000.0),
            align: BoolParam::new("Align Direct", true),
            fb_hpf: freq("Feedback High-Pass", 16.0, 16.0, 12000.0),
            range: EnumParam::new("Range", Range::Low20),
            input: EnumParam::new("Input", Input::Sum),
            humanize: FloatParam::new("Humanize", 30.0, FloatRange::Linear { min: 0.0, max: 100.0 }).with_step_size(1.0).with_value_to_string(fmt(" %", 0, false)).with_string_to_value(parse(&["%"])),
            output: FloatParam::new("Output", 0.0, FloatRange::Linear { min: -24.0, max: 12.0 }).with_step_size(0.1).with_value_to_string(fmt(" dB", 1, true)).with_string_to_value(parse(&["dB"])),
            bypass: BoolParam::new("Bypass", false).make_bypass(),
        }
    }
}
