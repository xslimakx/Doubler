## Doubler 1.0.0

First release: a four-voice vocal doubler.

- Four voices plus the direct signal, each with gain, pan, delay (0–100 ms), feedback, octave down, detune (±100 cents) and pitch modulation depth / rate
- Draggable GAIN / PAN and DELAY / DETUNE graphs
- Clean pitch shifting: one tap with correlation-matched splices (no comb filtering, detune accurate to 0.1 cent)
- HUMANIZE: random drift in pitch and timing so the voices sound like separate takes
- Voice EQ (low and high shelves), feedback high-pass, ALIGN with latency reporting, MOD RESET
- RANGE 20 / 80 Hz, INPUT L+R or L / R, OUTPUT trim with peak meters and CLIP light
- Modern flat window, mono and stereo, about 2.5 % of one CPU core with four modulated voices
- Type values into any cell: right-click or Ctrl/Cmd-click, units optional, commas work (`-6,5 dB`, `23.5 ms`, `L30`, `6k3`)
