//! The doubling engine: every voice is exactly as detuned / delayed / panned as set, the octave
//! is an octave, the direct path is clean and aligned, feedback stays stable, modulation and
//! humanize never blow up, bypass passes the input untouched.
use doubler::dsp::{Engine, Settings, VoiceSet, NV};
use std::f64::consts::PI;

const FS: f64 = 48000.0;

fn only_voice(i: usize, f: impl Fn(&mut VoiceSet)) -> Settings {
    let mut s = Settings { direct_on: false, humanize: 0.0, lo_on: false, hi_on: false, ..Default::default() };
    for (k, v) in s.voices.iter_mut().enumerate() {
        v.on = k == i;
        v.depth_ct = 0.0;
        v.gain_db = 0.0;
    }
    f(&mut s.voices[i]);
    s
}

fn run(s: &Settings, x: &dyn Fn(usize) -> f32, n: usize) -> Vec<[f32; 2]> {
    let mut e = Engine::new(FS);
    e.set(s);
    e.reset();
    (0..n).map(|i| e.process([x(i), x(i)])).collect()
}

/// frequency of the strongest component near `around` (a fine DFT scan, Hann window): the
/// spectral line, which is what is heard as the pitch
fn line_near(y: &[f32], around: f64) -> f64 {
    let n = y.len();
    let w: Vec<f64> = (0..n).map(|k| y[k] as f64 * (0.5 - 0.5 * (2.0 * PI * k as f64 / n as f64).cos())).collect();
    let mut best = (0.0, 0.0);
    let mut f = around * 0.985;
    while f < around * 1.015 {
        let (mut re, mut im) = (0.0, 0.0);
        let dw = 2.0 * PI * f / FS;
        for (k, v) in w.iter().enumerate() {
            let a = dw * k as f64;
            re += v * a.cos();
            im += v * a.sin();
        }
        let m = re * re + im * im;
        if m > best.1 {
            best = (f, m);
        }
        f += 0.02;
    }
    best.0
}

/// frequency of the strongest component (zero-crossing count with interpolation, over a span)
fn freq_of(y: &[f32]) -> f64 {
    let mut cross = Vec::new();
    for k in 1..y.len() {
        if y[k - 1] <= 0.0 && y[k] > 0.0 {
            cross.push(k as f64 - 1.0 + (-y[k - 1] / (y[k] - y[k - 1])) as f64);
        }
    }
    (cross.len() - 1) as f64 / ((cross[cross.len() - 1] - cross[0]) / FS)
}

#[test]
fn detune_is_exact_in_both_ranges() {
    for range20 in [true, false] {
        for cents in [-50.0, -9.0, 0.0, 7.0, 35.0, 100.0] {
            let mut s = only_voice(0, |v| v.detune_ct = cents);
            s.range20 = range20;
            // (measured over whole crossfade cycles of the shifter, or its tap changes bias it)
            let ratio = 2f64.powf(cents / 1200.0);
            let cyc = if cents == 0.0 { FS } else { (if range20 { 0.05 } else { 0.0125 } * FS / (1.0 - ratio).abs()).min(FS * 4.0) };
            let start = (FS * 0.3) as usize;
            let len = (FS * 2.0) as usize;
            let _ = cyc;
            let y = run(&s, &|i| (2.0 * PI * 330.0 * i as f64 / FS).sin() as f32 * 0.5, start + len);
            let l: Vec<f32> = y[start..].iter().map(|v| v[0] + v[1]).collect();
            let want = 330.0 * 2f64.powf(cents / 1200.0);
            let f = line_near(&l, want);
            let err_c = 1200.0 * (f / want).log2();
            println!("range {} {cents:+} c: {f:.3} Hz (want {want:.3}), {err_c:+.2} c", if range20 { "20 Hz" } else { "80 Hz" });
            assert!(err_c.abs() < 1.0);
        }
    }
}

#[test]
fn octave_down_is_an_octave() {
    let s = only_voice(1, |v| {
        v.octave = true;
        v.detune_ct = 0.0;
    });
    let y = run(&s, &|i| (2.0 * PI * 440.0 * i as f64 / FS).sin() as f32 * 0.5, (FS * 2.0) as usize);
    let l: Vec<f32> = y[(FS * 0.5) as usize..].iter().map(|v| v[0] + v[1]).collect();
    let f = freq_of(&l);
    println!("octave: {f:.2} Hz");
    assert!((f - 220.0).abs() < 0.5);
}

#[test]
fn delay_and_alignment_are_exact() {
    // a click: with ALIGN the direct copy and a voice at DELAY 0 arrive together; DELAY adds
    for (delay, align) in [(0.0, true), (20.0, true), (20.0, false)] {
        let mut s = only_voice(0, |v| {
            v.delay_ms = delay;
            v.detune_ct = 0.0;
        });
        s.align = align;
        let click = |s: &Settings| -> (Vec<[f32; 2]>, usize, usize) {
            let mut e = Engine::new(FS);
            e.set(s);
            e.reset();
            let y = (0..(FS * 0.3) as usize).map(|i| e.process(if i == 100 { [1.0, 1.0] } else { [0.0, 0.0] })).collect();
            (y, e.inherent(), e.latency())
        };
        // the direct copy alone
        let mut sd = s;
        sd.direct_on = true;
        sd.voices[0].on = false;
        let (yd, inh, lat) = click(&sd);
        let direct_at = if align { 100 + inh } else { 100 };
        assert!((yd[direct_at][0] - 1.0).abs() < 1e-6, "direct copy not at {direct_at}");
        // the voice alone: its energy centre
        let (y, _, _) = click(&s);
        let voice: Vec<f64> = y.iter().map(|v| (v[0] as f64 + v[1] as f64).abs()).collect();
        let tot: f64 = voice.iter().sum();
        let centre = voice.iter().enumerate().map(|(k, v)| k as f64 * v).sum::<f64>() / tot;
        let want = 100.0 + inh as f64 + delay / 1000.0 * FS;
        println!("delay {delay} ms align {align}: voice centre {centre:.1}, want {want:.1}; direct at {direct_at}; latency {lat}");
        assert!((centre - want).abs() < 2.0, "voice centre {centre} vs {want}");
        assert_eq!(lat, if align { inh } else { 0 });

    }
}

#[test]
fn pan_and_gain_are_as_set() {
    for (pan, gl_want, gr_want) in [(-45.0, 1.0, 0.0), (0.0, 0.7071, 0.7071), (45.0, 0.0, 1.0)] {
        let s = only_voice(2, |v| {
            v.pan_deg = pan;
            v.gain_db = -6.0;
            v.detune_ct = 0.0;
        });
        let y = run(&s, &|i| (2.0 * PI * 500.0 * i as f64 / FS).sin() as f32 * 0.5, (FS * 1.0) as usize);
        let rms = |c: usize| (y[(FS * 0.5) as usize..].iter().map(|v| (v[c] as f64).powi(2)).sum::<f64>() / (FS * 0.5)).sqrt();
        let g = 10f64.powf(-6.0 / 20.0) * 0.5 / 2f64.sqrt();
        println!("pan {pan}: L {:.3} R {:.3}", rms(0) / g, rms(1) / g);
        assert!((rms(0) / g - gl_want).abs() < 0.02 && (rms(1) / g - gr_want).abs() < 0.02);
    }
}

#[test]
fn direct_alone_is_clean() {
    let s = Settings { voices: std::array::from_fn(|i| VoiceSet { on: false, ..VoiceSet::default_for(i) }), align: false, ..Default::default() };
    let x = |i: usize| ((i as f64 * 0.013).sin() * 0.7) as f32;
    let y = run(&s, &x, 20000);
    for (i, v) in y.iter().enumerate().skip(4000) {
        assert!((v[0] - x(i)).abs() < 1e-6 && (v[1] - x(i)).abs() < 1e-6);
    }
}

#[test]
fn feedback_and_heavy_modulation_stay_stable() {
    let mut s = Settings::default();
    for v in s.voices.iter_mut() {
        v.on = true;
        v.feedback = 1.0;
        v.depth_ct = 200.0;
        v.rate_hz = 200.0;
        v.delay_ms = 0.0;
    }
    s.humanize = 1.0;
    s.fb_hpf = 16.0;
    let mut e = Engine::new(FS);
    e.set(&s);
    e.reset();
    let mut pk = 0.0f32;
    for i in 0..(FS as usize * 10) {
        let x = if i < FS as usize { ((i as f64 * 0.05).sin() * 0.8) as f32 } else { 0.0 };
        let o = e.process([x, x]);
        assert!(o[0].is_finite() && o[1].is_finite());
        pk = pk.max(o[0].abs()).max(o[1].abs());
    }
    println!("peak with 100 % feedback on 4 voices, 200 c at 200 Hz: {pk:.2}");
    assert!(pk < 20.0);
}

#[test]
fn bypass_is_untouched() {
    let s = Settings { bypass: true, ..Default::default() };
    let x = |i: usize| ((i as f64 * 0.21).sin() * 0.3) as f32;
    let y = run(&s, &x, 5000);
    for (i, v) in y.iter().enumerate() {
        assert_eq!(v[0], x(i));
        assert_eq!(v[1], x(i));
    }
}

#[test]
fn voices_count() {
    assert_eq!(NV, 4);
}

#[test]
fn splices_do_not_pump_or_comb() {
    // a steady tone through one voice at +7 c and at +60 c: the level of the voice stays even
    // (a two-tap shifter dips by 10 dB and more where its taps cancel)
    for cents in [7.0, 60.0] {
        let s = only_voice(0, |v| v.detune_ct = cents);
        let y = run(&s, &|i| (2.0 * PI * 330.0 * i as f64 / FS).sin() as f32 * 0.5, (FS * 6.0) as usize);
        let win = 480;
        let lv: Vec<f64> = y[(FS * 0.5) as usize..].chunks(win).filter(|c| c.len() == win).map(|c| 10.0 * (c.iter().map(|v| ((v[0] + v[1]) as f64).powi(2)).sum::<f64>() / win as f64).log10()).collect();
        let (lo, hi) = (lv.iter().cloned().fold(f64::MAX, f64::min), lv.iter().cloned().fold(f64::MIN, f64::max));
        println!("+{cents} c: level range over 5.5 s {:.2} dB", hi - lo);
        assert!(hi - lo < 1.5);
    }
}

#[test]
fn runs_in_real_time_with_room_to_spare() {
    let mut s = Settings::default();
    for v in s.voices.iter_mut() {
        v.on = true;
        v.depth_ct = 15.0;
        v.rate_hz = 3.0;
    }
    let mut e = Engine::new(FS);
    e.set(&s);
    e.reset();
    let t = std::time::Instant::now();
    let n = FS as usize * 5;
    for i in 0..n {
        let x = ((i as f64 * 0.031).sin() * 0.3) as f32;
        std::hint::black_box(e.process([x, x]));
    }
    let used = t.elapsed().as_secs_f64() / 5.0;
    println!("4 voices with modulation: {:.1} % of one core", used * 100.0);
    assert!(used < 0.25);
}
