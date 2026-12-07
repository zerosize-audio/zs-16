# ZS-16 MIDI implementation

<!-- Generated from crates/tbd16-core/src/midi_map.rs; do not edit by hand. Regenerate with `UPDATE_MIDI_CHART=1 cargo test -p tbd16-core midi_chart`. -->

Incoming MIDI reaches the panel first and the sound engine second, so the screen always shows the value you hear. Channels below are 1-based.

Three maps work side by side:

1. **Hardware map**: the controller numbers the TBD-16 firmware uses, on each track's channel. Existing TBD-16 controller setups keep working.
2. **Extended map**: every panel parameter as an NRPN on the control channel (channel 16, set by the plugin's *MIDI control channel* parameter), plus sequencer controls.
3. **Learned map**: controllers you assign on the panel (Shift + push a knob on the Sound screen), saved with the project.

Notes, pitch bend and aftertouch go to the engine unchanged. Program Change is only used on the control channel.

## Control channel

| Message | Function |
|---|---|
| CC 20–35 | Mute track 1–16 (64–127 mute, 0–63 unmute) |
| CC 40–55 | Solo track 1–16 (64–127 solo, 0–63 unsolo) |
| CC 102 | Transport: 64–127 play, 0–63 stop (ignored while following the host) |
| CC 103 | Record mode: 0–42 off, 43–84 live, 85–127 step |
| CC 104 | Select track: value 0–15 |
| Program Change 0–5 | Switch every track to pattern 1–6 |
| CC 99 / 98, then CC 6 (and CC 38) | NRPN: extended map below |

## Extended map (NRPN on the control channel)

Select the parameter with CC 99 (MSB) and CC 98 (LSB), then send the value with CC 6, or CC 6 and CC 38 for 14-bit resolution. The full 0–16383 range is spread over the parameter's range; on/off parameters switch on at 8192.

### Tracks: MSB 1–16 = track 1–16

| LSB | Parameter | Range |
|---|---|---|
| 0 | Level | 0–4095 |
| 1 | Pan | -4095–4095 |
| 2 | Delay send | 0–4095 |
| 3 | Reverb send | 0–4095 |
| 4 | Mute | off / on |
| 5 | Solo | off / on |
| 16+ | Machine parameter 1, 2, … of the track's current machine (table below) | |

### Delay: MSB 17

| LSB | Parameter | Range |
|---|---|---|
| 0 | Delay level | 0–4095 |
| 1 | Delay time | 0–4095 |
| 2 | Delay feedback | 0–4095 |
| 3 | Delay stereo width | 0–4095 |
| 4 | Delay filter base | 0–4095 |
| 5 | Delay filter width | 0–4095 |
| 6 | Delay input high-pass | 0–4095 |
| 7 | Delay to reverb | 0–4095 |
| 8 | Delay tempo sync | off / on |
| 9 | Delay freeze | off / on |
| 10 | Delay tape/digital | off / on |

### Reverb: MSB 18

| LSB | Parameter | Range |
|---|---|---|
| 0 | Reverb level | 0–4095 |
| 1 | Reverb time | 0–4095 |
| 2 | Reverb low-pass | 0–4095 |
| 3 | Reverb high-pass | 0–4095 |
| 4 | Reverb diffusion | 0–4095 |
| 5 | Reverb pre-delay | 0–4095 |
| 6 | Reverb input gain | 0–4095 |

### Master, compressor and input: MSB 19

| LSB | Parameter | Range |
|---|---|---|
| 0 | Master level | 0–4095 |
| 1 | Master drive | 0–4095 |
| 2 | Master mute | off / on |
| 3 | Audio input level | 0–4095 |
| 4 | Compressor mix | 0–4095 |
| 5 | Compressor threshold | 0–4095 |
| 6 | Compressor ratio | 0–4095 |
| 7 | Compressor attack | 0–4095 |
| 8 | Compressor release | 0–4095 |
| 9 | Compressor make-up gain | 0–4095 |
| 10 | Compressor side-chain low-pass | off / on |

### Sequencer: MSB 20

| LSB | Parameter | Range |
|---|---|---|
| 0 | Tempo (ignored while following the host) | 30–300 BPM |
| 1 | Swing | 0–100 % |

## Machine parameters

For each machine: the extended-map LSB, and the hardware CC as an offset from the track's base CC (see the track table). *14-bit* parameters also accept NRPN MSB 0, LSB = that CC, on the track's channel.

### Synth Kick (`db`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Freq | 14-bit |
| 17 | base + 9 | Tone | 7-bit |
| 18 | base + 10 | Decay | 7-bit |
| 19 | base + 11 | Dirt | 7-bit |
| 20 | base + 12 | Fm Env | 14-bit |
| 21 | base + 13 | Fm Decay | 14-bit |
| 22 | base + 14 | Fm Accent | 7-bit |

### Analog Bass Drum (`ab`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Freq | 14-bit |
| 17 | base + 9 | Tone | 7-bit |
| 18 | base + 10 | Decay | 7-bit |
| 19 | base + 11 | A FM | 7-bit |
| 20 | base + 12 | S FM | 14-bit |
| 21 | base + 13 | Accent | 7-bit |

### FM Kick (`fmb`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | FM | 14-bit |
| 17 | base + 9 | DB | 14-bit |
| 18 | base + 10 | FM | 14-bit |
| 19 | base + 11 | DM | 14-bit |
| 20 | base + 12 | BM | 14-bit |
| 21 | base + 13 | AF | 14-bit |
| 22 | base + 14 | DF | 14-bit |
| 23 | base + 15 | I | 14-bit |
| 24 | base + 16 | Ratio Mode | 7-bit |
| 25 | base + 17 | Env Sync | 7-bit |

### Digital Snare (`ds`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Freq | 7-bit |
| 17 | base + 9 | Decay | 7-bit |
| 18 | base + 10 | FM | 7-bit |
| 19 | base + 11 | Snap | 7-bit |
| 20 | base + 12 | Accent | 7-bit |

### Analog Snare (`as`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Freq | 7-bit |
| 17 | base + 9 | Tone | 7-bit |
| 18 | base + 10 | Decay | 7-bit |
| 19 | base + 11 | Snap | 7-bit |
| 20 | base + 12 | Accent | 7-bit |

### Hi-Hat 1 (`hh1`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Freq | 7-bit |
| 17 | base + 9 | Tone | 7-bit |
| 18 | base + 10 | Decay | 7-bit |
| 19 | base + 11 | Noise | 7-bit |
| 20 | base + 12 | Accent | 7-bit |

### Hi-Hat 2 (`hh2`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Freq | 7-bit |
| 17 | base + 9 | Tone | 7-bit |
| 18 | base + 10 | Decay | 7-bit |
| 19 | base + 11 | Noise | 7-bit |
| 20 | base + 12 | Accent | 7-bit |

### Rimshot (`rs`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Freq | 7-bit |
| 17 | base + 9 | Tone | 7-bit |
| 18 | base + 10 | Decay | 7-bit |
| 19 | base + 11 | Noise | 7-bit |
| 20 | base + 12 | Accent | 7-bit |

### Clap (`cl`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Freq | 7-bit |
| 17 | base + 9 | Tone | 7-bit |
| 18 | base + 10 | Decay | 7-bit |
| 19 | base + 11 | Scale | 7-bit |
| 20 | base + 12 | Trans | 7-bit |

### Rompler (`ro`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Bank | 7-bit |
| 17 | base + 9 | Slice | 7-bit |
| 18 | base + 10 | Start | 7-bit |
| 19 | base + 11 | End | 7-bit |
| 20 | base + 12 | Cutoff | 7-bit |
| 21 | base + 13 | Reso | 7-bit |
| 22 | base + 14 | Type | 7-bit |
| 23 | base + 15 | Bit.CR | 7-bit |
| 24 | base + 16 | Attack | 7-bit |
| 25 | base + 17 | Decay | 7-bit |
| 26 | base + 18 | Speed | 7-bit |
| 27 | base + 19 | Pitch | 7-bit |
| 28 | base + 20 | Loop | 7-bit |
| 29 | base + 21 | PingPong | 7-bit |
| 30 | base + 22 | PPStart | 7-bit |
| 31 | base + 23 | EG2FM | 7-bit |
| 32 | base + 24 | TSMode | 7-bit |
| 33 | base + 25 | TSAmt | 7-bit |

### TBD03 (`td3`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Bank | 7-bit |
| 17 | base + 9 | P0 | 14-bit |
| 18 | base + 10 | VCA D | 14-bit |
| 19 | base + 11 | VCF D | 14-bit |
| 20 | base + 12 | Cutoff | 14-bit |
| 21 | base + 13 | Reso | 14-bit |
| 22 | base + 14 | EnvDec | 14-bit |
| 23 | base + 15 | Type | 7-bit |
| 24 | base + 16 | Satur | 14-bit |
| 25 | base + 17 | Drive | 14-bit |
| 26 | base + 18 | Slide | 7-bit |
| 27 | base + 19 | Accent | 7-bit |
| 28 | base + 20 | P1 | 14-bit |
| 29 | base + 21 | P0 Amt | 14-bit |
| 30 | base + 22 | P1 Amt | 14-bit |
| 31 | base + 23 | Acc. Lev | 14-bit |
| 32 | base + 24 | Slide Lev | 7-bit |
| 33 | base + 25 | Sync Trig | 7-bit |

### Mono Synth (`mo`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Bank | 7-bit |
| 17 | base + 9 | P0 | 14-bit |
| 18 | base + 10 | P1 | 14-bit |
| 19 | base + 11 | Waveshape | 14-bit |
| 20 | base + 12 | P0 A | 14-bit |
| 21 | base + 13 | P1 A | 14-bit |
| 22 | base + 14 | FM A | 14-bit |
| 23 | base + 15 | Q Scale | 7-bit |
| 24 | base + 16 | Attack | 14-bit |
| 25 | base + 17 | Decay | 7-bit |
| 26 | base + 18 | Loop Env | 7-bit |
| 27 | base + 19 | Decim | 7-bit |
| 28 | base + 20 | Bit Red | 7-bit |

### Wavetable Osc (`wtosc`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Bank | 7-bit |
| 17 | base + 9 | Wave | 14-bit |
| 18 | base + 10 | Tune | 14-bit |
| 19 | base + 11 | Type | 7-bit |
| 20 | base + 12 | Cutoff | 14-bit |
| 21 | base + 13 | Reso | 14-bit |
| 22 | base + 14 | Gain | 14-bit |
| 23 | base + 15 | Attack | 14-bit |
| 24 | base + 16 | Decay | 14-bit |
| 25 | base + 17 | Sustain | 14-bit |
| 26 | base + 18 | Release | 14-bit |
| 27 | base + 19 | E2 Wave | 14-bit |
| 28 | base + 20 | E2 FM | 14-bit |
| 29 | base + 21 | E2 Filt | 14-bit |
| 30 | base + 22 | Speed | 14-bit |
| 31 | base + 23 | Sync | 7-bit |
| 32 | base + 24 | L2 Wave | 14-bit |
| 33 | base + 25 | L2 AM | 14-bit |
| 34 | base + 26 | L2 FM | 14-bit |
| 35 | base + 27 | L2 Filt | 14-bit |

### PolyPad (`pp`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Chord | 7-bit |
| 17 | base + 9 | Inversion | 7-bit |
| 18 | base + 10 | Detune | 14-bit |
| 19 | base + 11 | Cutoff | 14-bit |
| 20 | base + 12 | Reso | 14-bit |
| 21 | base + 13 | Type | 7-bit |
| 22 | base + 14 | Q Scale | 7-bit |
| 23 | base + 15 | Attack | 14-bit |
| 24 | base + 16 | Decay | 14-bit |
| 25 | base + 17 | Sustain | 14-bit |
| 26 | base + 18 | Release | 14-bit |
| 27 | base + 19 | L1 Speed | 14-bit |
| 28 | base + 20 | L1 Amount | 14-bit |
| 29 | base + 21 | L2 Speed | 14-bit |
| 30 | base + 22 | L2 Amount | 14-bit |
| 31 | base + 23 | E Filter Amount | 14-bit |
| 32 | base + 24 | L2 Random | 7-bit |
| 33 | base + 25 | Number of Notes | 7-bit |

### TBDings (`tbd`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Model | 7-bit |
| 17 | base + 9 | Freq | 14-bit |
| 18 | base + 10 | Structure | 14-bit |
| 19 | base + 11 | Position | 14-bit |
| 20 | base + 12 | Bright | 14-bit |
| 21 | base + 13 | Damp | 14-bit |
| 22 | base + 14 | Chord | 7-bit |
| 23 | base + 15 | Poly | 7-bit |
| 24 | base + 16 | Env Shape | 14-bit |
| 25 | base + 17 | Vel Amt | 14-bit |
| 26 | base + 18 | Air | 14-bit |
| 27 | base + 19 | Pluck | 7-bit |
| 28 | base + 20 | Mod Type | 7-bit |
| 29 | base + 21 | Mod Depth | 14-bit |
| 30 | base + 22 | Mod Rate | 14-bit |
| 31 | base + 23 | Mod Snap | 7-bit |

### TBDaits (`tbdait`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Model | 7-bit |
| 17 | base + 9 | Freq | 14-bit |
| 18 | base + 10 | Harm | 14-bit |
| 19 | base + 11 | Timbre | 14-bit |
| 20 | base + 12 | Morph | 14-bit |
| 21 | base + 13 | Decay | 14-bit |
| 22 | base + 14 | Color | 7-bit |
| 23 | base + 15 | Level | 14-bit |
| 24 | base + 16 | FMod | 14-bit |
| 25 | base + 17 | TMod | 14-bit |
| 26 | base + 18 | MMod | 14-bit |

### External Synth (`extsynth`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | MIDI Channel | 7-bit |

### External Drum (`extdrum`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | MIDI Channel | 7-bit |
| 17 | base + 9 | MIDI Note | 7-bit |

### Audio Input (`inp`)

| NRPN LSB | Hardware CC | Parameter | Resolution |
|---|---|---|---|
| 16 | base + 8 | Gain | 14-bit |
| 17 | base + 9 | Mono | 7-bit |
| 18 | base + 10 | HP | 14-bit |
| 19 | base + 11 | Drive | 14-bit |
| 20 | base + 12 | FType | 7-bit |
| 21 | base + 13 | FCut | 14-bit |
| 22 | base + 14 | FReso | 14-bit |
| 23 | base + 15 | FEnv | 14-bit |

## Hardware map: tracks

| Track | Name | Channel | Base CC | Machines |
|---|---|---|---|---|
| 1 | Kick | 10 | 0 | nodrum, db, ab, ro, extdrum |
| 2 | Kick2 | 10 | 40 | nodrum, fmb, ro, extdrum |
| 3 | Snare | 10 | 80 | nodrum, ds, as, ro, extdrum |
| 4 | Hat | 11 | 0 | nodrum, hh1, hh2, ro, extdrum |
| 5 | Rimshot | 11 | 40 | nodrum, rs, ro, extdrum |
| 6 | Clap | 11 | 80 | nodrum, cl, ro, extdrum |
| 7 | Rompler | 12 | 0 | nodrum, ro, extdrum |
| 8 | Rompler | 12 | 40 | nodrum, ro, extdrum |
| 9 | Bass | 1 | 0 | nosynth, td3, ro, extsynth |
| 10 | Bass2 | 2 | 0 | nosynth, td3, ro, extsynth |
| 11 | Lead | 3 | 0 | nosynth, mo, ro, extsynth |
| 12 | Lead2 | 4 | 0 | nosynth, wtosc, mo, tbd, tbdait, ro, extsynth |
| 13 | Rompler | 5 | 0 | nosynth, ro, extsynth |
| 14 | Rompler | 6 | 0 | nosynth, ro, extsynth |
| 15 | Chordo | 7 | 0 | nosynth, pp, tbd, ro, extsynth |
| 16 | Input | 8 | 0 | nosynth, inp |
| 17 | FX1 | 13 | 0 | nofx, fxdelay |
| 18 | FX2 | 13 | 20 | nofx, fxreverb |
| 19 | Master | 13 | 40 | nofx, fxmaster |

The FX tracks' controllers set the matching global parameters above; ones the panel has no control for go to the engine directly.
