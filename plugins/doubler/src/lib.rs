//! Doubler: turns one vocal take into a double-tracked one. Up to four voices, each delayed,
//! detuned (with an octave-down switch), pitch-modulated, fed back, shelved and panned, plus the
//! direct signal; graphs to drag gain / pan and delay / detune; humanize drift; align.

use nih_plug::prelude::*;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

pub mod dsp;
mod editor;
pub mod params;

use dsp::{Engine, Settings, NV};
use params::{DoublerParams, Input, Range};

pub struct Shared {
    pub peak: [AtomicU32; 2],
    pub voice_pk: [AtomicU32; NV],
    pub cents: [AtomicU32; NV],
    pub clip: AtomicBool,
    pub mod_reset: AtomicBool,
    pub fs: AtomicU32,
    pub latency_ms: AtomicU32,
}

impl Shared {
    fn new() -> Self {
        let z = || AtomicU32::new(0f32.to_bits());
        Self {
            peak: [z(), z()],
            voice_pk: std::array::from_fn(|_| z()),
            cents: std::array::from_fn(|_| z()),
            clip: AtomicBool::new(false),
            mod_reset: AtomicBool::new(false),
            fs: AtomicU32::new(48000f32.to_bits()),
            latency_ms: z(),
        }
    }
    pub fn get(a: &AtomicU32) -> f32 {
        f32::from_bits(a.load(Ordering::Relaxed))
    }
    pub fn put(a: &AtomicU32, v: f32) {
        a.store(v.to_bits(), Ordering::Relaxed);
    }
}

pub fn settings(p: &DoublerParams) -> Settings {
    Settings {
        voices: std::array::from_fn(|i| p.voices[i].set()),
        direct_on: p.direct_on.value(),
        direct_gain_db: p.direct_gain.value() as f64,
        direct_pan_deg: p.direct_pan.value() as f64,
        lo_on: p.lo_on.value(),
        lo_gain_db: p.lo_gain.value() as f64,
        lo_freq: p.lo_freq.value() as f64,
        hi_on: p.hi_on.value(),
        hi_gain_db: p.hi_gain.value() as f64,
        hi_freq: p.hi_freq.value() as f64,
        align: p.align.value(),
        fb_hpf: p.fb_hpf.value() as f64,
        range20: p.range.value() == Range::Low20,
        split: p.input.value() == Input::Split,
        humanize: p.humanize.value() as f64 / 100.0,
        out_db: p.output.value() as f64,
        bypass: p.bypass.value(),
    }
}

pub struct Doubler {
    params: Arc<DoublerParams>,
    shared: Arc<Shared>,
    engine: Option<Engine>,
    latency: u32,
}

impl Default for Doubler {
    fn default() -> Self {
        Self { params: Arc::new(DoublerParams::default()), shared: Arc::new(Shared::new()), engine: None, latency: 0 }
    }
}

impl Plugin for Doubler {
    const NAME: &'static str = "Doubler";
    const VENDOR: &'static str = "Doubler";
    const URL: &'static str = "https://github.com/xslimakx/Doubler";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout { main_input_channels: NonZeroU32::new(2), main_output_channels: NonZeroU32::new(2), ..AudioIOLayout::const_default() },
        // mono in, stereo out: the doubles spread around the mono vocal
        AudioIOLayout { main_input_channels: NonZeroU32::new(1), main_output_channels: NonZeroU32::new(2), ..AudioIOLayout::const_default() },
    ];
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _e: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(self.params.clone(), self.shared.clone())
    }

    fn initialize(&mut self, _layout: &AudioIOLayout, config: &BufferConfig, context: &mut impl InitContext<Self>) -> bool {
        let mut e = Engine::new(config.sample_rate as f64);
        e.set(&settings(&self.params));
        e.reset();
        self.latency = e.latency() as u32;
        context.set_latency_samples(self.latency);
        Shared::put(&self.shared.fs, config.sample_rate);
        self.engine = Some(e);
        true
    }

    fn reset(&mut self) {
        if let Some(e) = self.engine.as_mut() {
            e.reset();
        }
    }

    fn process(&mut self, buffer: &mut Buffer, _aux: &mut AuxiliaryBuffers, context: &mut impl ProcessContext<Self>) -> ProcessStatus {
        nyashk_common::demo::sanitize(buffer);
        #[cfg(feature = "standalone")]
        demo_voice(buffer);
        let Some(e) = self.engine.as_mut() else { return ProcessStatus::Normal };
        e.set(&settings(&self.params));
        if self.shared.mod_reset.swap(false, Ordering::Relaxed) {
            e.mod_reset();
        }
        let out = buffer.as_slice();
        let nch = out.len();
        let n = out.first().map(|c| c.len()).unwrap_or(0);
        for k in 0..n {
            let x = [out[0][k], if nch > 1 { out[1][k] } else { out[0][k] }];
            let y = e.process(x);
            out[0][k] = y[0];
            if nch > 1 {
                out[1][k] = y[1];
            }
        }
        let sh = &self.shared;
        for c in 0..2 {
            Shared::put(&sh.peak[c], Shared::get(&sh.peak[c]).max(e.peak[c]));
            e.peak[c] = 0.0;
        }
        for i in 0..NV {
            Shared::put(&sh.voice_pk[i], Shared::get(&sh.voice_pk[i]).max(e.voice_pk[i]));
            e.voice_pk[i] = 0.0;
            Shared::put(&sh.cents[i], e.cents_now[i] as f32);
        }
        if e.clip {
            sh.clip.store(true, Ordering::Relaxed);
            e.clip = false;
        }
        let lat = e.latency() as u32;
        if lat != self.latency {
            self.latency = lat;
            context.set_latency_samples(lat);
        }
        Shared::put(&sh.latency_ms, lat as f32 / Shared::get(&sh.fs) * 1000.0);
        ProcessStatus::Normal
    }
}

/// Standalone screenshots (`NYASHK_DEMO=1`): a sung-like phrase on the input.
#[cfg(feature = "standalone")]
fn demo_voice(buffer: &mut Buffer) {
    use std::sync::atomic::AtomicU64;
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static N: AtomicU64 = AtomicU64::new(0);
    if !*ON.get_or_init(|| std::env::var("NYASHK_DEMO").is_ok()) {
        return;
    }
    let fs = 48000.0f32;
    let n0 = N.fetch_add(buffer.samples() as u64, Ordering::Relaxed);
    for (i, mut frame) in buffer.iter_samples().enumerate() {
        let t = (n0 + i as u64) as f32 / fs;
        let ph = t % 4.0;
        let w = (ph / 0.5) as u32;
        let wt = ph % 0.5;
        let env = if wt < 0.42 { 0.3 * (wt / 0.03).min(1.0) * ((0.42 - wt) / 0.05).clamp(0.0, 1.0) } else { 0.0 };
        let f0 = 220.0 * 2f32.powf([0.0f32, 2.0, 4.0, 5.0, 7.0, 5.0, 4.0, 2.0][(w % 8) as usize] / 12.0) * (1.0 + 0.006 * (t * 5.5 * std::f32::consts::TAU).sin());
        let mut v = 0.0;
        for h in 1..12 {
            v += (h as f32 * f0 * t * std::f32::consts::TAU).sin() / (1.0 + (h as f32 - 3.0).abs());
        }
        for s in frame.iter_mut() {
            *s = 0.5 * env * v;
        }
    }
}

impl Vst3Plugin for Doubler {
    const VST3_CLASS_ID: [u8; 16] = *b"DoublerVocalFx!!";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::Modulation];
}

nih_export_vst3!(Doubler);
