//! The Doubler window, laid out like a classic four-voice doubler: the GAIN / PAN and
//! DELAY / DETUNE graphs on top (drag the voice dots), a control strip per voice and one for the
//! direct signal below, the EQ (voices only) and the master section on the right. A flat,
//! modern face in the same design language as VoxRider.

use crate::dsp::NV;
use crate::params::{DoublerParams, Input, Range, H, W};
use crate::Shared;
use nih_plug::prelude::*;
use nih_plug_egui::create_egui_editor;
use nih_plug_egui::egui::{self, epaint::PathStroke, Align2, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

const BG: Color32 = Color32::from_rgb(13, 15, 18);
const PANEL: Color32 = Color32::from_rgb(22, 25, 30);
const PANEL_HI: Color32 = Color32::from_rgb(30, 34, 41);
const EDGE: Color32 = Color32::from_rgb(40, 45, 54);
const TRACK: Color32 = Color32::from_rgb(9, 10, 13);
const TXT: Color32 = Color32::from_rgb(232, 236, 241);
const DIM: Color32 = Color32::from_rgb(128, 136, 150);
const FAINT: Color32 = Color32::from_rgb(70, 76, 88);
const GRID: Color32 = Color32::from_rgb(28, 31, 37);
const RED: Color32 = Color32::from_rgb(240, 84, 84);
/// voice colours (1..4) and the direct signal
const VC: [Color32; NV] = [Color32::from_rgb(96, 178, 255), Color32::from_rgb(255, 120, 168), Color32::from_rgb(110, 224, 160), Color32::from_rgb(250, 190, 90)];
const DC: Color32 = Color32::from_rgb(232, 236, 241);

struct Gui {
    peak: [f32; 2],
    hold: [f32; 2],
    vpk: [f32; NV],
    clip_t: f64,
    drag: Option<(u8, usize)>,
}

fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}

fn theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("inter".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/Inter-Medium.ttf"))));
    fonts.font_data.insert("semi".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/Inter-SemiBold.ttf"))));
    for fam in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.entry(fam).or_default().insert(0, "inter".into());
    }
    fonts.families.insert(FontFamily::Name("semi".into()), vec!["semi".into()]);
    ctx.set_fonts(fonts);
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.override_text_color = Some(TXT);
    v.selection.bg_fill = Color32::from_white_alpha(30);
    ctx.set_visuals(v);
}

fn panel(ui: &Ui, r: Rect) {
    ui.painter().rect_filled(r, CornerRadius::same(12), PANEL);
    ui.painter().rect_stroke(r, CornerRadius::same(12), Stroke::new(1.0, EDGE), StrokeKind::Inside);
}

fn caption(ui: &Ui, pos: Pos2, text: &str, align: Align2) {
    ui.painter().text(pos, align, text, bold(10.5), DIM);
}

fn toggle(setter: &ParamSetter, p: &BoolParam) {
    setter.begin_set_parameter(p);
    setter.set_parameter(p, !p.value());
    setter.end_set_parameter(p);
}

/// a value cell: drag up / down (Shift fine), wheel, double-click resets,
/// right-click or Ctrl/Cmd-click types a value (Enter sets it, Esc cancels)
fn cell(ui: &mut Ui, setter: &ParamSetter, p: &FloatParam, r: Rect, id: impl std::hash::Hash, col: Color32, enabled: bool) {
    let id = egui::Id::new(id);
    let eid = id.with("edit");
    // typing: (text, the last try was not a value)
    if let Some((mut text, bad)) = ui.data(|d| d.get_temp::<(String, bool)>(eid)) {
        let pa = ui.painter().clone();
        pa.rect_filled(r, CornerRadius::same(6), PANEL_HI);
        pa.rect_stroke(r, CornerRadius::same(6), Stroke::new(1.0, if bad { RED } else { col }), StrokeKind::Inside);
        let te = ui.put(r.shrink2(Vec2::new(4.0, 3.0)), egui::TextEdit::singleline(&mut text).font(font(11.5)).horizontal_align(egui::Align::Center).frame(false).id(eid.with("te")));
        let first = !ui.data(|d| d.get_temp::<bool>(eid.with("focused")).unwrap_or(false));
        if first {
            te.request_focus();
            // select everything, so typing replaces the old value
            if let Some(mut s) = egui::TextEdit::load_state(ui.ctx(), eid.with("te")) {
                s.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
                s.store(ui.ctx(), eid.with("te"));
            }
            ui.data_mut(|d| d.insert_temp(eid.with("focused"), true));
        }
        let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        let done = |ui: &mut Ui| {
            ui.data_mut(|d| {
                d.remove::<(String, bool)>(eid);
                d.remove::<bool>(eid.with("focused"));
            })
        };
        if esc || (te.lost_focus() && !enter) {
            done(ui);
        } else if enter {
            match p.string_to_normalized_value(&text) {
                Some(v) => {
                    setter.begin_set_parameter(p);
                    setter.set_parameter_normalized(p, v);
                    setter.end_set_parameter(p);
                    done(ui);
                }
                None => {
                    // not a value: keep the field open, red, until fixed or Esc
                    ui.data_mut(|d| {
                        d.insert_temp(eid, (text, true));
                        d.insert_temp(eid.with("focused"), false);
                    });
                }
            }
        } else {
            ui.data_mut(|d| d.insert_temp(eid, (text, bad)));
        }
        return;
    }
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let cmd = ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
    if resp.secondary_clicked() || (resp.clicked() && cmd) {
        // start typing with the current value, without its unit
        let cur = p.normalized_value_to_string(p.unmodulated_normalized_value(), false);
        ui.data_mut(|d| d.insert_temp(eid, (cur, false)));
    }
    if resp.drag_started() {
        setter.begin_set_parameter(p);
    }
    if resp.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) { 0.15 } else { 1.0 };
        let d = -resp.drag_delta().y / 260.0 * fine;
        setter.set_parameter_normalized(p, (p.unmodulated_normalized_value() + d).clamp(0.0, 1.0));
    }
    if resp.drag_stopped() {
        setter.end_set_parameter(p);
    }
    if resp.double_clicked() {
        setter.begin_set_parameter(p);
        setter.set_parameter_normalized(p, p.default_normalized_value());
        setter.end_set_parameter(p);
    }
    if resp.hovered() {
        let sc = ui.input(|i| i.smooth_scroll_delta.y);
        if sc != 0.0 {
            setter.begin_set_parameter(p);
            setter.set_parameter_normalized(p, (p.unmodulated_normalized_value() + sc / 1500.0).clamp(0.0, 1.0));
            setter.end_set_parameter(p);
        }
    }
    let pa = ui.painter();
    let hot = resp.hovered() || resp.dragged();
    pa.rect_filled(r, CornerRadius::same(6), if hot { PANEL_HI } else { TRACK });
    // value bar along the bottom
    let n = p.unmodulated_normalized_value();
    let bar = Rect::from_min_max(Pos2::new(r.left() + 4.0, r.bottom() - 4.0), Pos2::new(r.left() + 4.0 + (r.width() - 8.0) * n, r.bottom() - 2.0));
    pa.rect_filled(bar, CornerRadius::same(1), col.gamma_multiply(if enabled { 0.8 } else { 0.25 }));
    pa.text(r.center() - Vec2::new(0.0, 1.0), Align2::CENTER_CENTER, p.to_string(), font(11.5), if enabled { TXT } else { FAINT });
    resp.on_hover_text(format!("{}: drag or scroll · Shift = fine · double-click = default · right-click or Ctrl-click = type a value", p.name()));
}

fn switch(ui: &mut Ui, setter: &ParamSetter, p: &BoolParam, r: Rect, text: &str, id: impl std::hash::Hash, col: Color32) {
    let resp = ui.interact(r, egui::Id::new(id), Sense::click()).on_hover_text(p.name());
    if resp.clicked() {
        toggle(setter, p);
    }
    let on = p.value();
    let pa = ui.painter();
    pa.rect_filled(r, CornerRadius::same(6), if on { PANEL_HI } else if resp.hovered() { Color32::from_white_alpha(10) } else { TRACK });
    pa.rect_stroke(r, CornerRadius::same(6), Stroke::new(1.0, if on { col.gamma_multiply(0.75) } else { EDGE }), StrokeKind::Inside);
    pa.text(r.center(), Align2::CENTER_CENTER, text, bold(10.5), if on { col } else { DIM });
}

fn glow_dot(ui: &Ui, c: Pos2, col: Color32, amount: f32) {
    let pa = ui.painter();
    let a = amount.clamp(0.0, 1.0);
    if a > 0.02 {
        pa.circle_filled(c, 8.0, col.gamma_multiply(0.2 * a));
    }
    pa.circle_filled(c, 4.0, col.gamma_multiply(0.15 + 0.85 * a));
}

pub fn create(params: Arc<DoublerParams>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    create_egui_editor(
        params.editor_state.clone(),
        Gui { peak: [-90.0; 2], hold: [-90.0; 2], vpk: [-90.0; NV], clip_t: -10.0, drag: None },
        |ctx, _| theme(ctx),
        move |ctx, setter, st| {
            ctx.request_repaint_after(Duration::from_millis(16));
            let p = &*params;
            let sh = &*shared;
            let now = ctx.input(|i| i.time);
            let take = |a: &std::sync::atomic::AtomicU32| {
                let v = Shared::get(a);
                Shared::put(a, 0.0);
                20.0 * (v + 1e-9).log10()
            };
            for c in 0..2 {
                let v = take(&sh.peak[c]);
                st.peak[c] = if v > st.peak[c] { v } else { (st.peak[c] - 0.6).max(-90.0) };
                st.hold[c] = st.hold[c].max(v);
            }
            for i in 0..NV {
                let v = take(&sh.voice_pk[i]);
                st.vpk[i] = if v > st.vpk[i] { v } else { (st.vpk[i] - 0.8).max(-90.0) };
            }
            if sh.clip.swap(false, Ordering::Relaxed) {
                st.clip_t = now;
            }
            egui::CentralPanel::default().frame(egui::Frame::NONE.fill(BG)).show(ctx, |ui| {
                let o = ui.max_rect().min;
                let at = |x: f32, y: f32| Pos2::new(o.x + x, o.y + y);
                let rect = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(at(x, y), Vec2::new(w, h));
                let pa = ui.painter().clone();
                let pointer = ui.input(|i| i.pointer.interact_pos());
                if !ui.input(|i| i.pointer.primary_down()) {
                    if let Some((g, v)) = st.drag.take() {
                        if v < NV {
                            let vp = &p.voices[v];
                            if g == 0 {
                                setter.end_set_parameter(&vp.pan);
                                setter.end_set_parameter(&vp.gain);
                            } else {
                                setter.end_set_parameter(&vp.delay);
                                setter.end_set_parameter(&vp.detune);
                            }
                        } else {
                            setter.end_set_parameter(&p.direct_pan);
                            setter.end_set_parameter(&p.direct_gain);
                        }
                    }
                }

                // ================================================= header
                pa.text(at(24.0, 28.0), Align2::LEFT_CENTER, "Doubler", bold(22.0), TXT);
                pa.text(at(116.0, 30.0), Align2::LEFT_CENTER, "double-tracking, four voices", font(11.0), DIM);
                let lat = Shared::get(&sh.latency_ms);
                pa.text(at(842.0, 28.0), Align2::RIGHT_CENTER, if lat > 0.05 { format!("latency {lat:.1} ms") } else { "no latency".into() }, font(10.5), FAINT);
                let byp = p.bypass.value();
                let pr = rect(856.0, 14.0, 80.0, 28.0);
                let presp = ui.interact(pr, egui::Id::new("byp"), Sense::click()).on_hover_text(if byp { "Bypassed - click to switch on" } else { "On - click to bypass" });
                if presp.clicked() {
                    toggle(setter, &p.bypass);
                }
                pa.rect_filled(pr, CornerRadius::same(8), if !byp { PANEL_HI } else { TRACK });
                pa.rect_stroke(pr, CornerRadius::same(8), Stroke::new(1.0, if !byp { VC[0].gamma_multiply(0.7) } else { EDGE }), StrokeKind::Inside);
                {
                    let c = pr.center() - Vec2::new(18.0, 0.0);
                    let col = if !byp { VC[0] } else { DIM };
                    let a0 = -std::f32::consts::FRAC_PI_2 + 0.75;
                    let pts: Vec<Pos2> = (0..=24).map(|k| c + Vec2::angled(a0 + (std::f32::consts::TAU - 1.5) * k as f32 / 24.0) * 6.5).collect();
                    pa.add(egui::Shape::line(pts, PathStroke::new(1.8, col)));
                    pa.line_segment([c + Vec2::new(0.0, -8.5), c + Vec2::new(0.0, -2.0)], Stroke::new(1.8, col));
                    pa.text(pr.center() + Vec2::new(10.0, 0.0), Align2::CENTER_CENTER, if byp { "OFF" } else { "ON" }, bold(10.5), col);
                }

                // ================================================= graphs
                let g1 = rect(20.0, 56.0, 458.0, 192.0);
                let g2 = rect(482.0, 56.0, 458.0, 192.0);
                panel(ui, g1);
                panel(ui, g2);
                caption(ui, g1.left_top() + Vec2::new(16.0, 16.0), "GAIN / PAN", Align2::LEFT_CENTER);
                caption(ui, g2.left_top() + Vec2::new(16.0, 16.0), "DELAY (ms) / DETUNE (cents)", Align2::LEFT_CENTER);
                let a1 = Rect::from_min_max(g1.min + Vec2::new(40.0, 32.0), g1.max - Vec2::new(16.0, 24.0));
                let a2 = Rect::from_min_max(g2.min + Vec2::new(44.0, 32.0), g2.max - Vec2::new(16.0, 24.0));
                for a in [a1, a2] {
                    pa.rect_filled(a, CornerRadius::same(6), TRACK);
                }
                let (a1, a2) = (a1.shrink2(Vec2::new(14.0, 12.0)), a2.shrink2(Vec2::new(14.0, 12.0)));
                // gain / pan: a fan seen from the listener (bottom centre): angle = pan, distance = gain (0 dB on the outer arc)
                let c0 = Pos2::new(a1.center().x, a1.bottom());
                let rr = a1.height();
                let polar = |deg: f32, r: f32| {
                    let t = deg.to_radians();
                    c0 + Vec2::new(t.sin(), -t.cos()) * r
                };
                let gpos = |pan: f32, db: f32| polar(pan, rr * ((db + 48.0) / 48.0).clamp(0.0, 1.0));
                {
                    // the ±45° sector
                    let mut pts = vec![c0];
                    for k in 0..=48 {
                        pts.push(polar(-45.0 + 90.0 * k as f32 / 48.0, rr));
                    }
                    pa.add(egui::Shape::convex_polygon(pts, Color32::from_white_alpha(4), Stroke::NONE));
                }
                for d in [0, -12, -24, -36] {
                    let r = rr * (d as f32 + 48.0) / 48.0;
                    let arc: Vec<Pos2> = (0..=72).map(|k| polar(-90.0 + 180.0 * k as f32 / 72.0, r)).collect();
                    pa.add(egui::Shape::line(arc, PathStroke::new(1.0, GRID)));
                    let sector: Vec<Pos2> = (0..=36).map(|k| polar(-45.0 + 90.0 * k as f32 / 36.0, r)).collect();
                    pa.add(egui::Shape::line(sector, PathStroke::new(1.0, if d == 0 { FAINT } else { EDGE })));
                    pa.text(polar(-90.0, r) + Vec2::new(-4.0, -7.0), Align2::RIGHT_CENTER, format!("{d}"), font(9.5), FAINT);
                }
                for (pan, lbl) in [(-45.0, "L 45°"), (-22.5, ""), (0.0, "C"), (22.5, ""), (45.0, "R 45°")] {
                    pa.line_segment([c0, polar(pan, rr)], Stroke::new(1.0, if lbl.is_empty() { GRID } else { EDGE }));
                    if !lbl.is_empty() {
                        pa.text(polar(pan, rr + 12.0), Align2::CENTER_CENTER, lbl, font(9.5), FAINT);
                    }
                }
                pa.circle_filled(c0, 3.0, FAINT);
                // delay / detune: x = delay 0..100 ms (the param's own skew), y = detune +100 (top) .. -100
                let dnorm = |ms: f32| p.voices[0].delay.preview_normalized(ms);
                let dx = |ms: f32| a2.left() + dnorm(ms) * a2.width();
                let dy = |c: f32| a2.center().y - c.clamp(-100.0, 100.0) / 100.0 * 0.5 * a2.height();
                for c in [-100, -50, 0, 50, 100] {
                    let y = dy(c as f32);
                    pa.line_segment([Pos2::new(a2.left(), y), Pos2::new(a2.right(), y)], Stroke::new(1.0, if c == 0 { FAINT } else { GRID }));
                    pa.text(Pos2::new(a2.left() - 20.0, y), Align2::RIGHT_CENTER, format!("{c:+}").replace("+0", "0"), font(9.5), FAINT);
                }
                for ms in [0.0f32, 5.0, 10.0, 20.0, 40.0, 70.0, 100.0] {
                    let x = dx(ms);
                    pa.line_segment([Pos2::new(x, a2.top()), Pos2::new(x, a2.bottom())], Stroke::new(1.0, GRID));
                    pa.text(Pos2::new(x, a2.bottom() + 22.0), Align2::CENTER_CENTER, format!("{ms:.0}"), font(9.5), FAINT);
                }
                                // the dots (direct only on gain / pan); drag to move
                let mut dot = |ui: &mut Ui, g: u8, v: usize, pos: Pos2, col: Color32, label: &str, on: bool| {
                    let r = Rect::from_center_size(pos, Vec2::splat(22.0));
                    let resp = ui.interact(r, egui::Id::new(("dot", g, v)), Sense::drag()).on_hover_text(if v < NV { format!("Voice {}: drag to move", v + 1) } else { "Direct: drag to move".into() });
                    if resp.drag_started() {
                        st.drag = Some((g, v));
                        if v < NV {
                            let vp = &p.voices[v];
                            if g == 0 {
                                setter.begin_set_parameter(&vp.pan);
                                setter.begin_set_parameter(&vp.gain);
                            } else {
                                setter.begin_set_parameter(&vp.delay);
                                setter.begin_set_parameter(&vp.detune);
                            }
                        } else {
                            setter.begin_set_parameter(&p.direct_pan);
                            setter.begin_set_parameter(&p.direct_gain);
                        }
                    }
                    let hot = resp.hovered() || st.drag == Some((g, v));
                    let fill = if on { col } else { col.gamma_multiply(0.3) };
                    if hot {
                        pa.circle_filled(pos, 15.0, col.gamma_multiply(0.18));
                    }
                    pa.circle_filled(pos, 10.0, fill);
                    pa.circle_stroke(pos, 10.0, Stroke::new(1.5, if hot { TXT } else { BG }));
                    pa.text(pos, Align2::CENTER_CENTER, label, bold(10.0), BG);
                };
                for v in 0..NV {
                    let vp = &p.voices[v];
                    dot(ui, 0, v, gpos(vp.pan.value(), vp.gain.value()), VC[v], &format!("{}", v + 1), vp.on.value());
                    dot(ui, 1, v, Pos2::new(dx(vp.delay.value()), dy(vp.detune.value())), VC[v], &format!("{}", v + 1), vp.on.value());
                }
                dot(ui, 0, NV, gpos(p.direct_pan.value(), p.direct_gain.value()), DC, "D", p.direct_on.value());
                if let (Some((g, v)), Some(q)) = (st.drag, pointer) {
                    let snap = |x: f32, step: f32| (x / step).round() * step;
                    if g == 0 {
                        let d = q - c0;
                        let pan = snap(d.x.atan2(-d.y).to_degrees().clamp(-45.0, 45.0), 0.5);
                        let gain = snap((d.length() / rr * 48.0 - 48.0).clamp(-48.0, 0.0), 0.1);
                        if v < NV {
                            setter.set_parameter(&p.voices[v].pan, pan);
                            setter.set_parameter(&p.voices[v].gain, gain);
                        } else {
                            setter.set_parameter(&p.direct_pan, pan);
                            setter.set_parameter(&p.direct_gain, gain);
                        }
                    } else if v < NV {
                        let n = ((q.x - a2.left()) / a2.width()).clamp(0.0, 1.0);
                        let det = snap(((a2.center().y - q.y) / (0.5 * a2.height()) * 100.0).clamp(-100.0, 100.0), 0.1);
                        setter.set_parameter_normalized(&p.voices[v].delay, n);
                        setter.set_parameter(&p.voices[v].detune, det);
                    }
                }

                // ================================================= voice table: a row per control, a column per voice
                let sp = rect(20.0, 256.0, 720.0, 330.0);
                panel(ui, sp);
                let lw = 104.0;
                let cw = 116.0;
                let colx = |k: usize| sp.left() + lw + k as f32 * (cw + 6.0);
                let rows = ["ON", "GAIN", "PAN", "DELAY", "FEEDBACK", "OCTAVER", "DETUNE", "MOD DEPTH", "MOD RATE"];
                let top = sp.top() + 42.0;
                let rh = 31.0;
                let ry = |k: usize| top + k as f32 * rh;
                for (k, name) in rows.iter().enumerate() {
                    pa.text(Pos2::new(sp.left() + 16.0, ry(k) + 13.0), Align2::LEFT_CENTER, *name, bold(10.5), DIM);
                }
                for c in 0..=NV {
                    // column 0 = direct, 1..4 = voices
                    let (col, title, on) = if c == 0 { (DC, "DIRECT".to_string(), p.direct_on.value()) } else { (VC[c - 1], format!("VOICE {c}"), p.voices[c - 1].on.value()) };
                    let x = colx(c);
                    let hc = Pos2::new(x + cw / 2.0, sp.top() + 20.0);
                    pa.circle_filled(hc - Vec2::new(cw / 2.0 - 12.0, 0.0), 5.0, if on { col } else { col.gamma_multiply(0.25) });
                    pa.text(hc, Align2::CENTER_CENTER, title, bold(11.0), if on { TXT } else { DIM });
                    if c > 0 {
                        let lvl = ((st.vpk[c - 1] + 48.0) / 48.0).clamp(0.0, 1.0);
                        glow_dot(ui, hc + Vec2::new(cw / 2.0 - 12.0, 0.0), col, if on { lvl } else { 0.0 });
                    }
                    let r = |k: usize| Rect::from_min_size(Pos2::new(x, ry(k)), Vec2::new(cw, rh - 5.0));
                    if c == 0 {
                        switch(ui, setter, &p.direct_on, r(0), if on { "ON" } else { "OFF" }, "don", DC);
                        cell(ui, setter, &p.direct_gain, r(1), "dg", DC, on);
                        cell(ui, setter, &p.direct_pan, r(2), "dp", DC, on);
                        let rest = Rect::from_min_max(r(3).min, r(8).max);
                        pa.rect_stroke(rest, CornerRadius::same(6), Stroke::new(1.0, GRID), StrokeKind::Inside);
                        pa.text(rest.center() - Vec2::new(0.0, 8.0), Align2::CENTER_CENTER, "the original", font(10.5), FAINT);
                        pa.text(rest.center() + Vec2::new(0.0, 8.0), Align2::CENTER_CENTER, "signal, untouched", font(10.5), FAINT);
                    } else {
                        let v = c - 1;
                        let vp = &p.voices[v];
                        switch(ui, setter, &vp.on, r(0), if on { "ON" } else { "OFF" }, ("on", v), col);
                        cell(ui, setter, &vp.gain, r(1), ("g", v), col, on);
                        cell(ui, setter, &vp.pan, r(2), ("p", v), col, on);
                        cell(ui, setter, &vp.delay, r(3), ("d", v), col, on);
                        cell(ui, setter, &vp.feedback, r(4), ("f", v), col, on);
                        switch(ui, setter, &vp.octave, r(5), if vp.octave.value() { "-1 OCT" } else { "OFF" }, ("o", v), col);
                        cell(ui, setter, &vp.detune, r(6), ("t", v), col, on);
                        cell(ui, setter, &vp.depth, r(7), ("m", v), col, on);
                        cell(ui, setter, &vp.rate, r(8), ("r", v), col, on);
                    }
                }

                // ================================================= EQ + master
                let mp = rect(750.0, 256.0, 190.0, 330.0);
                panel(ui, mp);
                caption(ui, mp.left_top() + Vec2::new(14.0, 16.0), "VOICE EQ", Align2::LEFT_CENTER);
                let lx = mp.left() + 12.0;
                switch(ui, setter, &p.lo_on, Rect::from_min_size(Pos2::new(lx, mp.top() + 30.0), Vec2::new(40.0, 28.0)), "LO", "lo_on", VC[0]);
                cell(ui, setter, &p.lo_gain, Rect::from_min_size(Pos2::new(lx + 44.0, mp.top() + 30.0), Vec2::new(60.0, 28.0)), "log", VC[0], p.lo_on.value());
                cell(ui, setter, &p.lo_freq, Rect::from_min_size(Pos2::new(lx + 108.0, mp.top() + 30.0), Vec2::new(62.0, 28.0)), "lof", VC[0], p.lo_on.value());
                switch(ui, setter, &p.hi_on, Rect::from_min_size(Pos2::new(lx, mp.top() + 62.0), Vec2::new(40.0, 28.0)), "HI", "hi_on", VC[0]);
                cell(ui, setter, &p.hi_gain, Rect::from_min_size(Pos2::new(lx + 44.0, mp.top() + 62.0), Vec2::new(60.0, 28.0)), "hig", VC[0], p.hi_on.value());
                cell(ui, setter, &p.hi_freq, Rect::from_min_size(Pos2::new(lx + 108.0, mp.top() + 62.0), Vec2::new(62.0, 28.0)), "hif", VC[0], p.hi_on.value());
                caption(ui, mp.left_top() + Vec2::new(14.0, 108.0), "MASTER", Align2::LEFT_CENTER);
                let row = |k: f32| mp.top() + 124.0 + k * 30.0;
                switch(ui, setter, &p.align, Rect::from_min_size(Pos2::new(lx, row(0.0)), Vec2::new(80.0, 24.0)), "ALIGN", "align", VC[2]);
                // mod reset: re-sync the modulators
                let mr = Rect::from_min_size(Pos2::new(lx + 86.0, row(0.0)), Vec2::new(80.0, 24.0));
                let mresp = ui.interact(mr, egui::Id::new("modrst"), Sense::click()).on_hover_text("MOD RESET: re-sync the voices' modulators");
                if mresp.clicked() {
                    sh.mod_reset.store(true, Ordering::Relaxed);
                }
                pa.rect_filled(mr, CornerRadius::same(6), if mresp.is_pointer_button_down_on() { PANEL_HI } else if mresp.hovered() { Color32::from_white_alpha(10) } else { TRACK });
                pa.rect_stroke(mr, CornerRadius::same(6), Stroke::new(1.0, EDGE), StrokeKind::Inside);
                pa.text(mr.center(), Align2::CENTER_CENTER, "MOD RESET", bold(10.5), DIM);
                // range / input segmented
                let seg2 = |ui: &mut Ui, r: Rect, a: &str, b: &str, second: bool, id: &str| -> Option<bool> {
                    let mut hit = None;
                    let pa = ui.painter().clone();
                    pa.rect_filled(r, CornerRadius::same(6), TRACK);
                    for (i, t) in [a, b].iter().enumerate() {
                        let c = Rect::from_min_size(Pos2::new(r.left() + r.width() / 2.0 * i as f32, r.top()), Vec2::new(r.width() / 2.0, r.height())).shrink(2.0);
                        let rs = ui.interact(c, egui::Id::new((id, i)), Sense::click());
                        let on = (i == 1) == second;
                        if on {
                            pa.rect_filled(c, CornerRadius::same(5), PANEL_HI);
                        }
                        pa.text(c.center(), Align2::CENTER_CENTER, *t, bold(10.0), if on { TXT } else { DIM });
                        if rs.clicked() {
                            hit = Some(i == 1);
                        }
                    }
                    hit
                };
                pa.text(Pos2::new(lx, row(1.0) + 12.0), Align2::LEFT_CENTER, "RANGE", bold(10.0), DIM);
                if let Some(b) = seg2(ui, Rect::from_min_size(Pos2::new(lx + 60.0, row(1.0)), Vec2::new(106.0, 24.0)), "20 Hz", "80 Hz", p.range.value() == Range::Low80, "range") {
                    setter.begin_set_parameter(&p.range);
                    setter.set_parameter(&p.range, if b { Range::Low80 } else { Range::Low20 });
                    setter.end_set_parameter(&p.range);
                }
                pa.text(Pos2::new(lx, row(2.0) + 12.0), Align2::LEFT_CENTER, "INPUT", bold(10.0), DIM);
                if let Some(b) = seg2(ui, Rect::from_min_size(Pos2::new(lx + 60.0, row(2.0)), Vec2::new(106.0, 24.0)), "L+R", "L / R", p.input.value() == Input::Split, "input") {
                    setter.begin_set_parameter(&p.input);
                    setter.set_parameter(&p.input, if b { Input::Split } else { Input::Sum });
                    setter.end_set_parameter(&p.input);
                }
                pa.text(Pos2::new(lx, row(3.0) + 12.0), Align2::LEFT_CENTER, "FB HPF", bold(10.0), DIM);
                cell(ui, setter, &p.fb_hpf, Rect::from_min_size(Pos2::new(lx + 60.0, row(3.0)), Vec2::new(88.0, 24.0)), "fbhpf", VC[1], true);
                pa.text(Pos2::new(lx, row(4.0) + 12.0), Align2::LEFT_CENTER, "HUMANIZE", bold(10.0), DIM);
                cell(ui, setter, &p.humanize, Rect::from_min_size(Pos2::new(lx + 60.0, row(4.0)), Vec2::new(88.0, 24.0)), "hum", VC[2], true);
                pa.text(Pos2::new(lx, row(5.0) + 12.0), Align2::LEFT_CENTER, "OUTPUT", bold(10.0), DIM);
                cell(ui, setter, &p.output, Rect::from_min_size(Pos2::new(lx + 60.0, row(5.0)), Vec2::new(88.0, 24.0)), "out", TXT, true);
                // output meters + clip
                let clip = now - st.clip_t < 1.5;
                for c in 0..2 {
                    let m = Rect::from_min_size(Pos2::new(lx + 154.0 + c as f32 * 8.0, row(3.0)), Vec2::new(5.0, 3.0 * 30.0 - 6.0));
                    pa.rect_filled(m, CornerRadius::same(2), TRACK);
                    let l = ((st.peak[c] + 48.0) / 48.0).clamp(0.0, 1.0);
                    if l > 0.0 {
                        pa.rect_filled(Rect::from_min_max(Pos2::new(m.left(), m.bottom() - l * m.height()), m.max), CornerRadius::same(2), if st.peak[c] > -0.5 { RED } else if st.peak[c] > -6.0 { VC[3] } else { VC[2] });
                    }
                }
                let cr = Rect::from_center_size(Pos2::new(lx + 160.5, row(3.0) - 8.0), Vec2::splat(12.0));
                if ui.interact(cr, egui::Id::new("clip"), Sense::click()).on_hover_text("CLIP (click to clear)").clicked() {
                    st.clip_t = -10.0;
                }
                glow_dot(ui, cr.center(), RED, if clip { 1.0 } else { 0.0 });
                // peak counters (click to reset)
                let pr = Rect::from_min_size(Pos2::new(lx, row(6.0) - 4.0), Vec2::new(166.0, 22.0));
                let presp = ui.interact(pr, egui::Id::new("peaks"), Sense::click()).on_hover_text("Peak hold (click to reset)");
                if presp.clicked() {
                    st.hold = [-90.0; 2];
                    st.clip_t = -10.0;
                }
                let pk = |v: f32| if v <= -89.0 { "-inf".to_string() } else { format!("{v:.1}") };
                pa.text(pr.left_center(), Align2::LEFT_CENTER, "PEAK", bold(10.0), DIM);
                for c in 0..2 {
                    let col = if st.hold[c] > -0.05 { RED } else { TXT };
                    pa.text(Pos2::new(pr.left() + 96.0 + c as f32 * 58.0, pr.center().y), Align2::RIGHT_CENTER, pk(st.hold[c]), font(11.0), col);
                }
                let _ = (H, W);
            });
        },
    )
}
