# ZS-16 for TBD

A TBD-compatible groovebox plugin: VST3, CLAP, AUv2 (macOS) and a standalone app. It compiles the open-source [CTAG TBD](https://github.com/ctag-fh-kiel/ctag-tbd) DSP engine from the [dadamachines TBD-16 firmware](https://github.com/dadamachines/ctag-tbd) and wraps it in a playable copy of the TBD-16 front panel, so you can run the GrooveBoxRack and its sound processors in a DAW.

<p align="center">
  <img src="docs/panel.jpg" width="600" alt="ZS-16 front panel: OLED showing a synth track's Sound page, four encoders, function buttons and 16 step buttons with the pattern lit in green">
</p>

> [!IMPORTANT]
> ZS-16 is an independent project. It is not made, endorsed or supported by dadamachines or CTAG.
> "dadamachines" and "TBD-16" are trademarks of dadamachines. They appear here only to say what this plugin is compatible with.
> To buy the hardware, go to [dadamachines.com](https://dadamachines.com).

## What it does

- Runs the real upstream C++ DSP code, not a re-implementation: the 16-track `GrooveBoxRack` with its drum and synth machines, plus 57 CTAG sound processors (Mutable Instruments Plaits, Braids, Rings, Clouds, Tides 2, Moog ladder filters, Airwindows and others).
- Emulates the RP2350 side of the instrument in Rust: a 16-track, 6-pattern, 64-step sequencer with parameter locks, Euclidean and arpeggiator modes, the SPI command bus that drives the DSP, and the 128×64 OLED.
- Draws the 110 × 110 mm panel from its measured geometry: 4 push encoders, 30 buttons, 19 LEDs and the OLED, all rendered with tiny-skia.
- Loads the factory SD-card library (kits, presets, samples), `.tbd` sample ROMs, user WAVs, kit and preset JSON, and firmware files (`.uf2`, `.bin`, `.dylib`/`.so` DSP modules).
- Syncs to host tempo and transport, takes MIDI in, sends sequencer MIDI out, and saves its state with the DAW project.

| Boot | Project menu | CTAG plugin browser |
| :---: | :---: | :---: |
| <img src="docs/splash.jpg" width="260" alt="Boot splash"> | <img src="docs/project.jpg" width="260" alt="Project / SD card menu"> | <img src="docs/plugins.jpg" width="260" alt="CTAG plugin browser"> |

## Status

Early. It builds, runs and passes its tests on macOS (Apple Silicon). Linux should build but is untested. Windows does not build yet: the C++ glue uses `posix_memalign`. See [Known issues](#known-issues) before using it in a session you care about.

There are no prebuilt binaries yet. Build from source.

## Building

You need:

- Rust (stable)
- CMake 3.16 or newer
- A C++17 compiler (on macOS, the Xcode command line tools)

The upstream firmware is a git submodule, and it has submodules of its own (Mutable Instruments, Moog ladders, esp-dsp). Clone recursively:

```bash
git clone --recursive https://github.com/zerosize-audio/tbd-16.git
cd tbd-16
```

If you already cloned without `--recursive`:

```bash
git submodule update --init --recursive
```

Run the tests:

```bash
cargo test -p tbd16-dsp -p tbd16-core
```

Build every plugin format:

```bash
cargo run -p xtask -- bundle-all
```

The bundles land in `target/bundled/`:

| File | Copy to (macOS) |
| --- | --- |
| `ZS-16.vst3` | `~/Library/Audio/Plug-Ins/VST3/` |
| `ZS-16.clap` | `~/Library/Audio/Plug-Ins/CLAP/` |
| `ZS-16.component` | `~/Library/Audio/Plug-Ins/Components/` |
| `tbd16-standalone` | run it from anywhere |

The bundles are ad-hoc signed, not notarized. If macOS blocks a bundle, clear the quarantine flag:

```bash
xattr -cr ~/Library/Audio/Plug-Ins/VST3/ZS-16.vst3
```

Each bundle carries the upstream factory SD-card library and `sample-rom.tbd` in `Contents/Resources`, about 36 MB. The dadamachines WebUI (`sdcard_image/www`) is left out on purpose: it is proprietary and not covered by the GPL.

## Playing it

Click and drag on the panel. You can also use the keyboard:

| Key | Panel control |
| --- | --- |
| `Space` | PLAY |
| `R` | REC (off → live → step) |
| Arrow keys | D-pad: `←`/`→` switch track, `↑`/`↓` switch parameter page |
| `F1` or `[` | FUNC 1: project / SD-card menu |
| `F2` or `]` | FUNC 2: global sound |
| `X`, `Y`, `A` (or `Return`), `B` | the `x`, `y`, `a`, `b` buttons |
| `1`–`8` | step buttons 1–8 |
| `S` `D` `F` `G` `H` `J` `K` `L` | step buttons 9–16 |
| `Shift` | SHIFT |
| `Option` | HYPER (fine adjustment) |

To use an encoder, drag it vertically or scroll over it. Double-click pushes it. To set a parameter lock, hold a step button and turn an encoder.

To load a file, use FUNC 1, drop it onto the panel, or right-click the panel. Accepted files: `.tbd` sample ROMs, `.wav` samples, kit, preset and project `.json` files, `*.tbd-fw.json` manifests (see [`examples/`](examples/)), `.uf2` and `.bin` firmware images (their metadata is read and shown), and native DSP modules (`.dylib` / `.so`).

### Where it finds its assets

At startup the engine looks for `sdcard_image/` and `sample-rom.tbd` in this order:

1. `$TBD16_SDCARD_ROOT`
2. the plugin bundle's `Contents/Resources`
3. `vendor/ctag-tbd` in this checkout, for development
4. `~/Library/Application Support/zerosize-audio/ZS-16` or `~/.zs-16`

Presets and kits you save go to `…/ZS-16/user`.

## How it is put together

| Crate | What it does |
| --- | --- |
| [`crates/tbd16-dsp`](crates/tbd16-dsp) | Builds the upstream C++ engine with CMake (no Boost, no ESP-IDF) and exposes it through a small C FFI. It also emulates the ESP32-P4's sample-ROM flash, uses a per-instance memory arena, and loads external `.dylib`/`.so` DSP modules. |
| [`crates/tbd16-core`](crates/tbd16-core) | Plays the RP2350's role: sequencer, SPI command bus (`0x01`–`0x23`), SD-card library, WAV loading, firmware and manifest parsing, and the OLED UI state machine. |
| [`crates/tbd16-ui`](crates/tbd16-ui) | Panel geometry, hit-testing and the tiny-skia renderer. `render_panel_png` draws the panel headlessly. |
| [`crates/tbd16-plugin`](crates/tbd16-plugin) | The [nih-plug](https://github.com/robbert-vdh/nih-plug) plugin and standalone app. On macOS the editor is a native `NSView`, and AUv2 comes from [clap-wrapper](https://github.com/free-audio/clap-wrapper). Elsewhere the editor is egui. |
| [`xtask`](xtask) | `bundle-all`: builds the release bundles, assembles the AU and copies in the factory assets. |
| [`vendor/ctag-tbd`](https://github.com/dadamachines/ctag-tbd) | The upstream firmware as a submodule, pinned to `dada-tbd-master`. |

The screenshots in this README come from the renderer itself:

```bash
cargo run --release --bin tbd16-standalone -- --screenshot panel.png --playing
cargo run --release --bin tbd16-standalone -- --screenshot menu.png --screen project   # also: splash, plugins, global, firmware
```

## Known issues

A pre-release review found these. They are not fixed yet:

- **Audio dropouts during file loads.** The audio thread and the editor share one mutex. Loading a sample, ROM or kit, or saving one, holds that mutex and stalls `process()`.
- **macOS editor lifetime.** A file dialog opened from the editor can re-enter the editor's tick callback. Closing the plugin window while a dialog is open can crash the host.
- **Untrusted input can crash the host.** Restored or dropped project state is not validated, and a WAV with a bogus sample rate can trigger a huge allocation.
- **Sequencer timing.** Parameter locks never revert to the base value. At large buffer sizes the free-running clock can skip or double-fire steps. MIDI in and out is quantized to the start of the audio block.
- **Shared engine state.** Sample ROM and kit state in the C++ layer is process-global, so two plugin instances affect each other.
- **Keyboard `X`/`Y`.** These keys press the panel buttons labelled `y`/`x`. The labels and the mapping disagree.

## Credits and licence

ZS-16 is a derivative of the dadamachines TBD-16 firmware and the CTAG TBD engine. It is released under the **[GNU General Public License v3.0 only](LICENSE)**, the same licence as the firmware.

Upstream projects:

- **[dadamachines/ctag-tbd](https://github.com/dadamachines/ctag-tbd)**: the TBD-16 firmware: GrooveBoxRack, the macro/preset/rack layer and the factory sound library. [Documentation](https://dadamachines.github.io/ctag-tbd/).
- **[ctag-fh-kiel/ctag-tbd](https://github.com/ctag-fh-kiel/ctag-tbd)**: the original CTAG TBD DSP platform by Robert Manzke at the Creative Technologies lab, Kiel University of Applied Sciences.

Copyright in the upstream code belongs to Robert Manzke (CTAG TBD engine and platform core), Johannes Elias Lohbihler / dadamachines (TBD-16 adaptation), Per-Olov Jernberg (macro/preset system and rack layer), and the authors of the third-party libraries vendored under `components/`. See [NOTICE](NOTICE) and the upstream [LICENSE](https://github.com/dadamachines/ctag-tbd/blob/dada-tbd-master/LICENSE).

The dadamachines WebUI is proprietary and is not part of this project or its bundles.
