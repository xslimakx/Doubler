<div align="center">

# Doubler

Four-voice vocal doubler (VST3) written in Rust.

</div>

![Doubler](docs/img/doubler.jpg)

Doubler turns one vocal take into a double-tracked one. Up to four extra voices are made from the original, each with its own delay, pitch offset, gain and pan position, plus slow random drift so they sound like separate performances rather than a chorus effect.

## Controls

- **GAIN / PAN fan**: the stereo field seen from the listener; drag a voice dot (1–4) or the direct dot (D): the angle sets the pan (±45°), the distance from the centre sets the gain.
- **DELAY / DETUNE graph**: drag a voice dot to set its delay (0–100 ms) and pitch offset (±100 cents).
- **Voice table**: a column per voice (1–4) with ON, GAIN, PAN, DELAY, FEEDBACK, OCTAVER (one octave down), DETUNE, and pitch modulation MOD DEPTH / MOD RATE. The light next to a voice name shows its level.
- **DIRECT column**: the original signal, with its own on/off, gain and pan.
- **VOICE EQ**: low and high shelves applied to the voices only (the direct signal stays clean).
- **ALIGN**: delays the direct signal so it lines up with the voices, and reports the latency to the host so the track stays in time.
- **MOD RESET**: restarts all modulators together.
- **RANGE 20 Hz / 80 Hz**: the lowest pitch the shifter expects. 80 Hz reacts faster and suits most vocals; 20 Hz suits bass and very low voices.
- **INPUT L+R / L / R**: sum the input, or feed the left and right channels separately.
- **FB HPF**: high-pass filter in the feedback path, so the repeats don't build up low end.
- **HUMANIZE**: amount of random drift in pitch and timing of each voice.
- **OUTPUT**: output trim, with peak meters, PEAK hold counters and a CLIP light (click to clear).

Value cells: drag up or down (hold Shift for fine steps), scroll, or double-click to reset. Right-click (or Ctrl/Cmd-click) a cell to type a value, Enter sets it, Esc cancels. Units are optional and commas work: `-6`, `-6,5 dB`, `23.5 ms`, `L30` / `R15` / `C` for pan, `6k3` or `6.3 kHz` for frequencies. Values outside the range are clamped; anything that is not a value turns the field red.

## Quick start

1. Put Doubler on a mono or stereo vocal track.
2. The default setting is a classic double: two voices panned left and right, a few cents off and a few milliseconds late.
3. Turn on voices 3 and 4 for a wider, thicker stack; lower the LO shelf to keep the low end tight.
4. Raise HUMANIZE for a looser, more natural double; lower it for a tight, polished one.

## Build

```
cargo xtask bundle -p doubler --release
```

The VST3 bundle is written to `target/bundled/Doubler.vst3`. Prebuilt bundles for Linux, Windows and macOS are on the Releases page.

## License

MIT
