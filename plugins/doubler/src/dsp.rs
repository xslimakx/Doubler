//! The doubling engine: up to four voices, each a copy of the input that is delayed, detuned
//! (with an optional octave down), pitch-modulated, fed back, shelved and panned; plus the direct
//! signal. A small detune decorrelates a voice from the original, so it sounds like a second take
//! sung along, not like a chorus or a flanger.
//!
//! Per voice:
//!   in (mono sum, or L / R for odd / even voices) + feedback (high-passed)
//!     -> delay line -> pitch shifter: one read tap gliding through the line at the detuned
//!        speed; when it reaches the end of its span it jumps back, the jump fine-tuned (by
//!        correlation) so the old and new tap are in phase, crossfaded over a few ms
//!        (one tap at a time: no comb filtering, unlike a two-tap rotating shifter)
//!     -> low / high shelf -> gain -> pan (-45..+45 degrees, equal power)
//! Detune in cents = DETUNE + DEPTH x LFO(RATE) (+ HUMANIZE: a slow random drift of pitch and
//! time); OCTAVE halves the ratio. RANGE sets the splice search: 20 Hz (longer span and
//! crossfade, smoothest for low voices) or 80 Hz (tighter, less delay). The middle of the span
//! is the voices' inherent delay, which ALIGN adds to the direct signal (and reports as
//! latency) so DELAY 0 really is in time with it.

use std::f64::consts::PI;

pub const NV: usize = 4;
pub const MAX_DELAY_MS: f64 = 100.0;

#[derive(Clone, Copy, Debug)]
pub struct VoiceSet {
    pub on: bool,
    pub gain_db: f64,
    pub pan_deg: f64,
    pub delay_ms: f64,
    pub feedback: f64,
    pub octave: bool,
    pub detune_ct: f64,
    pub depth_ct: f64,
    pub rate_hz: f64,
}

impl VoiceSet {
    pub const fn default_for(i: usize) -> Self {
        let pan = [22.5, -22.5, 45.0, -45.0][i];
        let delay = [11.0, 17.0, 25.0, 31.0][i];
        let det = [-6.0, 7.0, -11.0, 12.0][i];
        Self { on: i < 2, gain_db: -12.0, pan_deg: pan, delay_ms: delay, feedback: 0.0, octave: false, detune_ct: det, depth_ct: 0.0, rate_hz: 1.0 }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub voices: [VoiceSet; NV],
    pub direct_on: bool,
    pub direct_gain_db: f64,
    pub direct_pan_deg: f64,
    pub lo_on: bool,
    pub lo_gain_db: f64,
    pub lo_freq: f64,
    pub hi_on: bool,
    pub hi_gain_db: f64,
    pub hi_freq: f64,
    pub align: bool,
    pub fb_hpf: f64,
    /// shifter range: true = 20 Hz (smoothest), false = 80 Hz (tighter)
    pub range20: bool,
    /// stereo input: true = voices 1 / 3 take L, 2 / 4 take R
    pub split: bool,
    /// 0..1: random drift of each voice's pitch (up to +-8 c) and time (up to +-6 ms)
    pub humanize: f64,
    pub out_db: f64,
    pub bypass: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            voices: [VoiceSet::default_for(0), VoiceSet::default_for(1), VoiceSet::default_for(2), VoiceSet::default_for(3)],
            direct_on: true,
            direct_gain_db: 0.0,
            direct_pan_deg: 0.0,
            lo_on: true,
            lo_gain_db: -6.0,
            lo_freq: 156.0,
            hi_on: false,
            hi_gain_db: 0.0,
            hi_freq: 5990.0,
            align: true,
            fb_hpf: 16.0,
            range20: true,
            split: false,
            humanize: 0.3,
            out_db: 0.0,
            bypass: false,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    /// 0 = high-pass, 1 = low shelf, 2 = high shelf (RBJ)
    fn set(&mut self, kind: u8, f: f64, gain_db: f64, fs: f64) {
        let w = 2.0 * PI * (f / fs).clamp(1e-5, 0.49);
        let (s, c) = w.sin_cos();
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let al = s / (2.0 * q);
        let a = 10f64.powf(gain_db / 40.0);
        let sq = 2.0 * a.sqrt() * al;
        let (b0, b1, b2, a0, a1, a2) = match kind {
            0 => ((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al),
            1 => (a * ((a + 1.0) - (a - 1.0) * c + sq), 2.0 * a * ((a - 1.0) - (a + 1.0) * c), a * ((a + 1.0) - (a - 1.0) * c - sq), (a + 1.0) + (a - 1.0) * c + sq, -2.0 * ((a - 1.0) + (a + 1.0) * c), (a + 1.0) + (a - 1.0) * c - sq),
            _ => (a * ((a + 1.0) + (a - 1.0) * c + sq), -2.0 * a * ((a - 1.0) + (a + 1.0) * c), a * ((a + 1.0) + (a - 1.0) * c - sq), (a + 1.0) - (a - 1.0) * c + sq, 2.0 * ((a - 1.0) - (a + 1.0) * c), (a + 1.0) - (a - 1.0) * c - sq),
        };
        self.b = [b0 / a0, b1 / a0, b2 / a0];
        self.a = [a1 / a0, a2 / a0];
    }
    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

fn coef(tau_s: f64, fs: f64) -> f64 {
    1.0 - (-1.0 / (tau_s.max(1e-5) * fs)).exp()
}

/// one smoothly moving value
#[derive(Clone, Copy, Default)]
struct Sm {
    v: f64,
}
impl Sm {
    #[inline]
    fn go(&mut self, to: f64, k: f64) -> f64 {
        self.v += (to - self.v) * k;
        self.v
    }
}

struct Voice {
    buf: Vec<f32>,
    w: usize,
    /// the read tap: delay (samples) inside the span, and during a splice the old tap
    d: f64,
    od: f64,
    xf: f64,
    lfo: f64,
    fb_y: f64,
    fb_hp: Biquad,
    lo: Biquad,
    hi: Biquad,
    gain: Sm,
    pan: Sm,
    delay: Sm,
    cents: Sm,
    fbk: Sm,
    onv: Sm,
    // humanize: smoothed random walks
    drift_p: f64,
    drift_t: f64,
    rnd: u32,
}

impl Voice {
    fn new(len: usize, seed: u32) -> Self {
        Self {
            buf: vec![0.0; len],
            w: 0,
            d: 0.0,
            od: 0.0,
            xf: 1.0,
            lfo: 0.0,
            fb_y: 0.0,
            fb_hp: Biquad::default(),
            lo: Biquad::default(),
            hi: Biquad::default(),
            gain: Sm::default(),
            pan: Sm::default(),
            delay: Sm::default(),
            cents: Sm::default(),
            fbk: Sm::default(),
            onv: Sm::default(),
            drift_p: 0.0,
            drift_t: 0.0,
            rnd: seed,
        }
    }
    #[inline]
    fn noise(&mut self) -> f64 {
        self.rnd ^= self.rnd << 13;
        self.rnd ^= self.rnd >> 17;
        self.rnd ^= self.rnd << 5;
        self.rnd as f64 / u32::MAX as f64 * 2.0 - 1.0
    }
    /// Where to jump: the delay near `want` whose next `len` samples best match what the tap at
    /// `cur` is about to read (normalized correlation, coarse every 4 samples then fine), so the
    /// crossfade joins two copies in phase.
    fn splice(&self, cur: f64, want: f64, search: f64, len: f64) -> f64 {
        let n = self.buf.len() as i64;
        let len = len as i64;
        let at = |d: i64, j: i64| self.buf[((self.w as i64 - d + j).rem_euclid(n)) as usize] as f64;
        let c0 = cur.round() as i64;
        let score = |cand: i64, stride: i64| {
            let (mut xy, mut xx, mut yy) = (0.0, 1e-12, 1e-12);
            let mut j = 0;
            while j < len {
                let (a, b) = (at(c0, j), at(cand, j));
                xy += a * b;
                xx += a * a;
                yy += b * b;
                j += stride;
            }
            xy / (xx * yy).sqrt()
        };
        let (lo, hi) = ((want - search).round() as i64, (want + search).round() as i64);
        let mut best = (want.round() as i64, f64::MIN);
        let mut c = lo;
        while c <= hi {
            let sc = score(c, 4);
            if sc > best.1 {
                best = (c, sc);
            }
            c += 4;
        }
        let mid = best.0;
        for c in (mid - 4)..=(mid + 4) {
            let sc = score(c, 1);
            if sc > best.1 || c == mid - 4 {
                if sc > best.1 {
                    best = (c, sc);
                }
            }
        }
        // keep the fractional part of the current tap, so the pitch glide stays continuous
        best.0 as f64 + (cur - c0 as f64)
    }

    /// read `d` samples back (fractional, cubic)
    #[inline]
    fn read(&self, d: f64) -> f64 {
        let n = self.buf.len();
        let pos = self.w as f64 - d;
        let i = pos.floor();
        let f = pos - i;
        let i = i as i64;
        let at = |k: i64| self.buf[(k.rem_euclid(n as i64)) as usize] as f64;
        let (y0, y1, y2, y3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * f + c2) * f + c1) * f + y1
    }
}

pub struct Engine {
    fs: f64,
    s: Settings,
    v: Vec<Voice>,
    dir_buf: Vec<[f32; 2]>,
    dir_w: usize,
    dgain: Sm,
    dpan: Sm,
    don: Sm,
    out: Sm,
    /// span the tap glides through, splice crossfade length, splice search (samples)
    span: f64,
    xlen: f64,
    search: f64,
    /// range / align asked for; switched behind a short fade so the jump in timing never clicks
    want: (bool, bool),
    fade: f64,
    /// meters for the editor
    pub peak: [f32; 2],
    pub clip: bool,
    pub voice_pk: [f32; NV],
    pub cents_now: [f64; NV],
}

impl Engine {
    pub fn new(fs: f64) -> Self {
        let max_win = 0.09 * fs;
        let len = ((MAX_DELAY_MS / 1000.0 + 0.03) * fs + max_win * 2.0 + 64.0) as usize;
        let mut e = Self {
            fs,
            s: Settings::default(),
            v: (0..NV).map(|i| Voice::new(len, 0x9e37_79b9 ^ (i as u32 * 7919 + 1))).collect(),
            dir_buf: vec![[0.0; 2]; (max_win as usize) + 8],
            dir_w: 0,
            dgain: Sm::default(),
            dpan: Sm::default(),
            don: Sm::default(),
            out: Sm::default(),
            span: 0.04 * fs,
            xlen: 0.012 * fs,
            search: 0.0125 * fs,
            want: (true, true),
            fade: 1.0,
            peak: [0.0; 2],
            clip: false,
            voice_pk: [0.0; NV],
            cents_now: [0.0; NV],
        };
        e.set(&Settings::default());
        e.reset();
        e
    }

    /// the voices' inherent delay (the middle of the tap's span), in samples
    pub fn inherent(&self) -> usize {
        (self.margin() + 0.5 * self.span).round() as usize
    }
    /// the tap never reads closer than this: a splice looks ahead by the crossfade length
    fn margin(&self) -> f64 {
        self.xlen + self.search + 4.0
    }

    pub fn reset(&mut self) {
        // a reset (start of playback, new settings loaded) takes range / align at once
        self.s.range20 = self.want.0;
        self.s.align = self.want.1;
        self.apply_range(self.want.0);
        self.fade = 1.0;
        let s = self.s;
        for (i, v) in self.v.iter_mut().enumerate() {
            v.buf.iter_mut().for_each(|x| *x = 0.0);
            v.xf = 1.0;
            v.d = 0.5 * self.span;
            v.lfo = i as f64 * 0.25;
            v.fb_y = 0.0;
            for b in [&mut v.fb_hp, &mut v.lo, &mut v.hi] {
                b.z = [0.0; 2];
            }
            let vs = s.voices[i];
            v.gain.v = 10f64.powf(vs.gain_db / 20.0);
            v.pan.v = vs.pan_deg;
            v.delay.v = vs.delay_ms;
            v.cents.v = vs.detune_ct;
            v.fbk.v = vs.feedback;
            v.onv.v = if vs.on { 1.0 } else { 0.0 };
            v.drift_p = 0.0;
            v.drift_t = 0.0;
        }
        self.dir_buf.iter_mut().for_each(|x| *x = [0.0; 2]);
        self.dgain.v = 10f64.powf(s.direct_gain_db / 20.0);
        self.dpan.v = s.direct_pan_deg;
        self.don.v = if s.direct_on { 1.0 } else { 0.0 };
        self.out.v = 10f64.powf(s.out_db / 20.0);
    }

    /// resync the modulators (MOD RESET)
    pub fn mod_reset(&mut self) {
        for (i, v) in self.v.iter_mut().enumerate() {
            v.lfo = i as f64 * 0.25;
        }
    }

    fn apply_range(&mut self, range20: bool) {
        let fs = self.fs;
        let (span, xlen, search) = if range20 { (0.04, 0.012, 0.0125) } else { (0.016, 0.005, 0.0063) };
        if (self.span - span * fs).abs() > 0.5 {
            for v in self.v.iter_mut() {
                v.d = 0.5 * span * fs;
                v.xf = 1.0;
            }
        }
        self.span = span * fs;
        self.xlen = xlen * fs;
        self.search = search * fs;
    }

    pub fn set(&mut self, s: &Settings) {
        let (cur_r, cur_a) = (self.s.range20, self.s.align);
        self.s = *s;
        self.want = (s.range20, s.align);
        // keep the running range / align until the fade-out has finished
        self.s.range20 = cur_r;
        self.s.align = cur_a;
        let fs = self.fs;
        for (i, v) in self.v.iter_mut().enumerate() {
            v.fb_hp.set(0, s.fb_hpf.max(16.0), 0.0, fs);
            v.lo.set(1, s.lo_freq, if s.lo_on { s.lo_gain_db } else { 0.0 }, fs);
            v.hi.set(2, s.hi_freq, if s.hi_on { s.hi_gain_db } else { 0.0 }, fs);
            let _ = i;
        }
    }

    #[inline]
    fn pan_gains(deg: f64) -> (f64, f64) {
        // -45 = left, 0 = centre, +45 = right, equal power
        let th = (deg.clamp(-45.0, 45.0) + 45.0) / 90.0 * 0.5 * PI;
        (th.cos(), th.sin())
    }

    #[inline]
    pub fn process(&mut self, x: [f32; 2]) -> [f32; 2] {
        let fs = self.fs;
        let s = self.s;
        if s.bypass {
            return x;
        }
        let k = coef(0.02, fs);
        let kp = coef(0.05, fs);
        let mono = 0.5 * (x[0] as f64 + x[1] as f64);
        let (span, xlen, search, margin) = (self.span, self.xlen, self.search, self.margin());
        let mut out = [0.0f64; 2];
        for (i, v) in self.v.iter_mut().enumerate() {
            let vs = s.voices[i];
            let on = v.onv.go(if vs.on { 1.0 } else { 0.0 }, k);
            if on < 1e-4 && !vs.on {
                // keep the line filled with the input so switching on fades in, not jumps in
                v.buf[v.w] = (if s.split { x[i % 2] as f64 } else { mono }) as f32;
                v.w = (v.w + 1) % v.buf.len();
                self.voice_pk[i] = 0.0;
                continue;
            }
            let src = if s.split { x[i % 2] as f64 } else { mono };
            // humanize: slow random walks (about 0.3 Hz) of pitch and time
            if s.humanize > 0.0 {
                let kd = coef(1.5, fs);
                let (np, nt) = (v.noise(), v.noise());
                v.drift_p += (np * 3.0 - v.drift_p) * kd;
                v.drift_t += (nt * 3.0 - v.drift_t) * kd;
            }
            let hum = s.humanize.clamp(0.0, 1.0);
            // write: input + feedback (high-passed, never above 0.98, softly limited)
            let fb = v.fbk.go(vs.feedback.clamp(0.0, 1.0) * 0.98, k);
            let fbs = v.fb_hp.tick(v.fb_y) * fb;
            let wv = src + fbs.tanh();
            v.buf[v.w] = wv as f32;
            // pitch: cents -> ratio; the read taps sweep the window at (1 - ratio)
            v.lfo = (v.lfo + vs.rate_hz.clamp(0.01, 200.0) / fs).fract();
            let cents_target = vs.detune_ct + vs.depth_ct * (2.0 * PI * v.lfo).sin() + hum * 8.0 * v.drift_p.clamp(-1.0, 1.0);
            let cents = v.cents.go(cents_target, coef(0.004, fs));
            let ratio = 2f64.powf(cents / 1200.0) * if vs.octave { 0.5 } else { 1.0 };
            let base = v.delay.go(vs.delay_ms.clamp(0.0, MAX_DELAY_MS) + hum * 6.0 * v.drift_t.clamp(-1.0, 1.0).max(-vs.delay_ms / 6.0), kp) / 1000.0 * fs + margin;
            // glide; at the end of the span start a splice back towards the other end
            let step = 1.0 - ratio;
            v.d += step;
            if v.xf < 1.0 {
                v.od += step;
                v.xf = (v.xf + 1.0 / xlen).min(1.0);
            } else if v.d > span || v.d < 0.0 {
                let to = if v.d > span { v.d - 0.75 * span } else { v.d + 0.75 * span };
                v.od = v.d;
                v.d = v.splice(base + v.d, base + to, search, xlen) - base;
                v.xf = 0.0;
            }
            let y = if v.xf < 1.0 {
                // equal-gain crossfade: the splice is in phase
                let a = 0.5 - 0.5 * (PI * v.xf).cos();
                (1.0 - a) * v.read(base + v.od) + a * v.read(base + v.d)
            } else {
                v.read(base + v.d)
            };
            v.w = (v.w + 1) % v.buf.len();
            v.fb_y = y;
            let y = v.hi.tick(v.lo.tick(y));
            let g = v.gain.go(10f64.powf(vs.gain_db / 20.0), k) * on;
            let (gl, gr) = Self::pan_gains(v.pan.go(vs.pan_deg, k));
            out[0] += y * g * gl;
            out[1] += y * g * gr;
            self.voice_pk[i] = self.voice_pk[i].max((y * g).abs() as f32);
            self.cents_now[i] = cents + if vs.octave { -1200.0 } else { 0.0 };
        }
        // direct: balance pan (keeps a stereo source stereo), aligned to the voices if asked
        let n = self.dir_buf.len();
        self.dir_buf[self.dir_w] = x;
        let d = if s.align { self.inherent().min(n - 1) } else { 0 };
        let r = self.dir_buf[(self.dir_w + n - d) % n];
        self.dir_w = (self.dir_w + 1) % n;
        let dg = self.dgain.go(10f64.powf(s.direct_gain_db / 20.0), k) * self.don.go(if s.direct_on { 1.0 } else { 0.0 }, k);
        let p = self.dpan.go(s.direct_pan_deg, k).clamp(-45.0, 45.0) / 45.0;
        let (bl, br) = ((1.0 - p).min(1.0), (1.0 + p).min(1.0));
        out[0] += r[0] as f64 * dg * bl;
        out[1] += r[1] as f64 * dg * br;
        // range / align change: fade out, switch, fade back in (5 ms each way)
        let fstep = 1.0 / (0.005 * fs);
        if self.want != (s.range20, s.align) {
            self.fade -= fstep;
            if self.fade <= 0.0 {
                self.fade = 0.0;
                self.s.range20 = self.want.0;
                self.s.align = self.want.1;
                self.apply_range(self.want.0);
            }
        } else {
            self.fade = (self.fade + fstep).min(1.0);
        }
        let og = self.out.go(10f64.powf(s.out_db / 20.0), k) * (0.5 - 0.5 * (PI * self.fade).cos());
        let y = [(out[0] * og) as f32, (out[1] * og) as f32];
        for c in 0..2 {
            let a = y[c].abs();
            self.peak[c] = self.peak[c].max(a);
            if a > 1.0 {
                self.clip = true;
            }
        }
        if !y[0].is_finite() || !y[1].is_finite() {
            self.reset();
            return [0.0; 2];
        }
        y
    }

    /// latency reported to the host: with ALIGN the direct signal waits for the voices, so the
    /// host is told and moves the whole track earlier (it stays in time with the others)
    pub fn latency(&self) -> usize {
        if self.s.align && !self.s.bypass {
            self.inherent()
        } else {
            0
        }
    }
}
