# ZS-16 for TBD

[![CI](https://github.com/zerosize-audio/zs-16/actions/workflows/ci.yml/badge.svg)](https://github.com/zerosize-audio/zs-16/actions/workflows/ci.yml)
[![Licence: GPL-3.0-only](https://img.shields.io/badge/licence-GPL--3.0--only-blue.svg)](LICENSE)
[![Latest release](https://img.shields.io/github/v/release/zerosize-audio/zs-16?include_prereleases&sort=semver)](https://github.com/zerosize-audio/zs-16/releases)

A TBD-compatible groovebox plugin for macOS, Windows and Linux: VST3, CLAP, AUv2 (macOS) and a standalone app. It compiles the open-source [CTAG TBD](https://github.com/ctag-fh-kiel/ctag-tbd) DSP engine from the [dadamachines TBD-16 firmware](https://github.com/dadamachines/ctag-tbd) and wraps it in a playable copy of the TBD-16 front panel, so you can run the GrooveBoxRack and its sound processors in a DAW.

<p align="center">
  <img src="docs/panel.jpg" width="600" alt="ZS-16 front panel playing a demo groove: the OLED shows track 1's Sound page with its frequency, tone, decay and dirt graphics; the step LEDs show the pattern in green, parameter locks in pink and the playhead in blue">
</p>

> [!IMPORTANT]
> ZS-16 is an independent project. It is not made, endorsed or supported by dadamachines or CTAG.
> "dadamachines" and "TBD-16" are trademarks of dadamachines. They appear here only to say what this plugin is compatible with.
> To buy the hardware, go to [dadamachines.com](https://dadamachines.com).

## Contents

- [What it does](#what-it-does)
- [Status](#status)
- [Install](#install)
- [Playing it](#playing-it)
- [Building from source](#building-from-source)
- [How it is put together](#how-it-is-put-together)
- [Known issues](#known-issues)
- [Contributing](#contributing)
- [Credits and licence](#credits-and-licence)

## What it does

- Runs the real upstream C++ DSP code, not a re-implementation: the 16-track `GrooveBoxRack` with its drum and synth machines, plus 57 CTAG sound processors (Mutable Instruments Plaits, Braids, Rings, Clouds, Tides 2, Moog ladder filters, Airwindows and others).
- Emulates the RP2350 side of the instrument in Rust: a 16-track, 6-pattern, 64-step sequencer with parameter locks, Euclidean and arpeggiator modes, the SPI command bus that drives the DSP, and the 128×64 OLED.
- Draws the 110 × 110 mm panel from its measured geometry: 4 push encoders, 30 buttons, 19 LEDs and the OLED, all rendered with tiny-skia.
- Loads the factory SD-card library (kits, presets, samples), `.tbd` sample ROMs, user WAVs, kit and preset JSON, and firmware files (`.uf2`, `.bin`, `.dylib`/`.so` DSP modules).
- Locks to the host's tempo, transport and song position (see [Syncing to your DAW](#syncing-to-your-daw)), takes MIDI in, sends sequencer MIDI out, and saves its state with the DAW project.

<p align="center">
  <img src="docs/screens.jpg" width="800" alt="Eight OLED screens: mix levels, FX1 delay, FX2 reverb, master and compressor, tempo and clock, pattern select, track mixer and the CTAG plugin browser">
</p>

## Status

Early: the 0.1 releases are previews.

| Platform | Formats | State |
| --- | --- | --- |
| macOS (Apple Silicon) | VST3, CLAP, AUv2, standalone | Main development platform. Built and tested in CI. |
| Windows (x64) | VST3, CLAP, standalone | Built and tested in CI. Not yet checked in a DAW. |
| Linux (x86_64) | VST3, CLAP, standalone | Built and tested in CI. Not yet checked in a DAW. |

Bug reports from any platform are welcome, especially from Windows and Linux hosts. See [Contributing](#contributing).

## Install

### With the Zerosize Audio manager

The easiest way is the [Zerosize Audio manager](https://github.com/zerosize-audio/manager), a small app for macOS, Windows and Linux that installs and updates ZS-16 and the other zerosize-audio synths. Download it from its [latest release](https://github.com/zerosize-audio/manager/releases/latest), unpack it and open it (its README explains the one-time macOS and Windows warnings for unsigned apps), then click **INSTALL** on ZS-16.

The manager downloads the release for your system, checks it against `SHA256SUMS`, copies the plugins to your per-user plugin folders and the factory library to the user data folder listed below, and on macOS clears the quarantine flag for you. It needs no administrator rights unless you choose SETTINGS › INSTALL FOR › **ALL USERS**. When a new ZS-16 release comes out, it shows up under **UPDATES**.

### By hand

Download the archive for your system from the [releases page](https://github.com/zerosize-audio/zs-16/releases) and unpack it. Each archive holds:

| File | What it is |
| --- | --- |
| `ZS-16.vst3` | VST3 plugin, with the factory library inside the bundle |
| `ZS-16.clap` | CLAP plugin |
| `ZS-16.component` | Audio Unit v2 (macOS only), with the factory library inside |
| `tbd16-standalone` (`.exe` on Windows) | standalone app; run it from the unpacked folder |
| `sdcard_image/`, `sample-rom.tbd` | the factory sound library and sample ROM, about 36 MB |

Copy the plugins to your system's plugin folders:

| | VST3 | CLAP | AU |
| --- | --- | --- | --- |
| macOS | `~/Library/Audio/Plug-Ins/VST3/` | `~/Library/Audio/Plug-Ins/CLAP/` | `~/Library/Audio/Plug-Ins/Components/` |
| Windows | `C:\Program Files\Common Files\VST3\` | `C:\Program Files\Common Files\CLAP\` | |
| Linux | `~/.vst3/` | `~/.clap/` | |

The VST3 and AU bundles carry the factory library with them. A CLAP plugin on Windows and Linux is a single file and cannot, so if you use the CLAP there, also copy `sdcard_image/` and `sample-rom.tbd` into your user data folder:

| | User data folder |
| --- | --- |
| Windows | `%APPDATA%\zerosize-audio\ZS-16\` |
| Linux | `~/.local/share/zerosize-audio/ZS-16/` (or `$XDG_DATA_HOME/zerosize-audio/ZS-16/`) |
| macOS | `~/Library/Application Support/zerosize-audio/ZS-16/` (only needed if you move the standalone app away from its folder) |

### macOS: unsigned builds

The macOS builds are ad-hoc signed, not notarized, so Gatekeeper blocks them at first. Clear the quarantine flag on everything you copied:

```bash
xattr -cr ~/Library/Audio/Plug-Ins/VST3/ZS-16.vst3 ~/Library/Audio/Plug-Ins/CLAP/ZS-16.clap ~/Library/Audio/Plug-Ins/Components/ZS-16.component
```

After installing the AU, Logic Pro may need a rescan (Logic Pro › Settings › Plug-in Manager) before it lists ZS-16.

### Where it finds its assets

At startup the engine looks for `sdcard_image/` and `sample-rom.tbd` in this order:

1. `$TBD16_SDCARD_ROOT`
2. the plugin bundle's `Contents/Resources`
3. the folder that holds the standalone app
4. `vendor/ctag-tbd` under the current directory, for development
5. the user data folder above (on Linux also `~/.zs-16`)

If nothing is found the plugin still loads; the OLED shows a warning and the sample machines stay silent.

Presets and kits you save go to a `user` folder inside the user data folder (on Linux, `~/.zs-16/user`). Set `$TBD16_USER_ROOT` to use another folder.

## Playing it

Click and drag on the panel, or use the keyboard.

**Encoders.** Drag an encoder up or down, or scroll over it, to turn it. Click it to push it; hold it for half a second or more for a long press. Hold a step button and turn an encoder to set a parameter lock.

**Keyboard.** Keys push the panel's buttons and encoders; turning stays with the mouse. You can hold several keys at once, for example SHIFT and a step, or a step and an encoder push. Keys are matched by their position, so the layout below is the same on AZERTY, QWERTZ and other layouts (the table names the US keys).

| Keys | Panel control |
| --- | --- |
| `1`–`8` | step buttons 1–8 (top row) |
| `Q` `W` `E` `R` `T` `Y` `U` `I` | step buttons 9–16 (bottom row) |
| `A` `S` `D` `F` | push encoders 1–4 (hold for a long press) |
| `Z` `X` `C` `V` | `x` `y` `a` `b` |
| left `Shift` | SHIFT |
| left `Alt` / `Option` | HYPER (fine adjustment) |
| `Space` | PLAY |
| `G` | REC (off → live → step); with HYPER held, sample the audio input |
| `F1` or `[` | FUNC 1: project / SD-card menu (with SHIFT: CTAG plugin browser) |
| `F2` or `]` | FUNC 2: global sound |
| Arrow keys | D-pad: `←`/`→` switch track, `↑`/`↓` switch parameter page |
| `Esc` | back out of the current menu |
| `F12` | show and change the keys |

The [keyboard guide](docs/keyboard.md) has the full layout, key combinations, how to change keys and the `keymap.json` format.

Press `F12` to see every control's keys on the panel. To change one, click the control (click the screen for Back) and press the new key; press more keys to add them. `Backspace` removes a control's keys, and `Backspace` twice with nothing selected restores the defaults. `Esc` or `F12` closes the overlay. Changes apply to every project and are saved in `keymap.json` next to the `user` folder (on Linux, `~/.zs-16/keymap.json`). On Mac laptops the function keys may need `fn`.

**Loading files.** Use FUNC 1 or drop a file onto the panel. On macOS, right-clicking the panel also opens a menu for browsing presets, kits and samples, saving presets and kits, and loading a WAV. Accepted files: `.tbd` sample ROMs, `.wav` samples, kit, preset and project `.json` files, `*.tbd-fw.json` manifests (see [`examples/`](examples/)), `.uf2` and `.bin` firmware images (their metadata is read and shown), and native DSP modules (`.dylib` / `.so`).

### Syncing to your DAW

With the **DAW Transport Sync** parameter on (the default), the plugin follows the host:

- Pressing play in the DAW starts the sequencer; stopping the DAW stops it and releases every sounding note.
- Tempo follows the host, including tempo changes.
- The sequencer locks to the song position. A 16-step pattern is one 4/4 bar counted from the start of the song, so starting playback in the middle of a bar picks the pattern up at the matching step, and looping or jumping around the timeline relocks at once.
- During a count-in or pre-roll the sequencer waits, and step 1 lands on the downbeat.

Turn the parameter off to run the sequencer from the panel's PLAY button and tempo instead. The standalone app always runs on its own clock.

The sequencer's notes also go to the plugin's MIDI output, so you can record them or drive other instruments. By default only tracks that play external MIDI machines are sent; turn on **MIDI Out All Tracks** to send every track. Each track uses its own MIDI channel.

### MIDI control

MIDI from the DAW or a controller moves the panel as well as the sound, so the screen always shows what you hear.

- **TBD-16 controller numbers.** Each track listens on its own channel to the CC numbers the hardware uses. Machine parameters with 12-bit resolution also take a 14-bit NRPN on that channel.
- **Every panel parameter by NRPN.** On the control channel (16 by default; set it with the **MIDI Control Channel** parameter), NRPNs reach every track's level, pan, sends, mute, solo and machine parameters, the delay, reverb, master and compressor, and the tempo and swing.
- **Sequencer controls** on the control channel: CCs for play/stop, record mode, track select and per-track mute and solo, and Program Change to switch patterns.
- **MIDI learn.** On the Sound screen, hold SHIFT and push an encoder, then move a knob on your controller (or turn the encoder to pick a CC number). The assignment is saved with the project.

[`docs/midi-implementation.md`](docs/midi-implementation.md) lists every message and parameter number.

## Building from source

You need:

- Rust (stable), from [rustup.rs](https://rustup.rs)
- CMake 3.16 or newer
- A C++17 compiler: the Xcode command line tools on macOS, Visual Studio 2022 or later on Windows, with the "Desktop development with C++" workload and the "C++ Clang tools for Windows" component (the upstream DSP code needs clang-cl), GCC or Clang on Linux
- On Linux, the audio and windowing headers. On Debian or Ubuntu:

  ```bash
  sudo apt-get install libasound2-dev libjack-jackd2-dev libgl1-mesa-dev libgtk-3-dev libx11-dev libx11-xcb-dev libxcb1-dev libxcb-icccm4-dev libxcb-dri2-0-dev libxcursor-dev libxrandr-dev libxi-dev
  ```

The upstream firmware is a git submodule, and it has submodules of its own (Mutable Instruments, Moog ladders, esp-dsp). Clone recursively:

```bash
git clone --recursive https://github.com/zerosize-audio/zs-16.git
cd zs-16
```

If you already cloned without `--recursive`:

```bash
git submodule update --init --recursive
```

Run the tests:

```bash
cargo test --workspace
```

Build every plugin format:

```bash
cargo run -p xtask -- bundle-all
```

Everything lands in `target/bundled/` (or under `$CARGO_TARGET_DIR`), laid out like a release archive. On macOS each bundle is ad-hoc signed and its signature checked. The build fails if the dadamachines WebUI (`sdcard_image/www`) ends up anywhere in the output: it is proprietary and not covered by the GPL, so it is never redistributed.

The screenshots in this README come from the renderer itself. `--demo` plays the demo grooves to mid-bar with a few parameter locks set; `--track` picks the track shown (default 1) and `--size` the image width in pixels (default 1200):

```bash
cargo run --release --bin tbd16-standalone -- --screenshot panel.png --demo
```

```bash
cargo run --release --bin tbd16-standalone -- --screenshot mixer.png --demo --screen mixer
```

`--screen` takes `splash`, `project`, `plugins`, `global`, `firmware`, `mixer`, `trackmix`, `tempo`, `fx1`, `fx2`, `master` or `patterns`. Ready-made images for sharing are in [`docs/social/`](docs/social).

## How it is put together

| Crate | What it does |
| --- | --- |
| [`crates/tbd16-dsp`](crates/tbd16-dsp) | Builds the upstream C++ engine with CMake (no Boost, no ESP-IDF) and exposes it through a small C FFI. It also emulates the ESP32-P4's sample-ROM flash, uses a per-instance memory arena, and loads external `.dylib`/`.so` DSP modules. |
| [`crates/tbd16-core`](crates/tbd16-core) | Plays the RP2350's role: sequencer, SPI command bus (`0x01`–`0x23`), SD-card library, WAV loading, firmware and manifest parsing, and the OLED UI state machine. |
| [`crates/tbd16-ui`](crates/tbd16-ui) | Panel geometry, hit-testing and the tiny-skia renderer. `render_panel_png` draws the panel headlessly. |
| [`crates/tbd16-plugin`](crates/tbd16-plugin) | The [nih-plug](https://github.com/robbert-vdh/nih-plug) plugin and standalone app. On macOS the editor is a native `NSView`, and AUv2 comes from [clap-wrapper](https://github.com/free-audio/clap-wrapper). On Windows and Linux the editor is egui. |
| [`xtask`](xtask) | `bundle-all`: builds the release bundles, assembles the AU and copies in the factory assets. |
| [`vendor/ctag-tbd`](https://github.com/dadamachines/ctag-tbd) | The upstream firmware as a submodule, pinned to `dada-tbd-master`. |
| [`vendor/egui-baseview`](vendor/egui-baseview) | egui-baseview with a small patch that passes physical key codes to the Windows and Linux editor (see its `ZS16-PATCH.md`). |

## Known issues

- **Some loads can drop a block of audio.** File reading, WAV decoding and saving run outside the lock the audio thread uses. A few steps inside the upstream C++ engine still touch the disk while holding it: applying a sample ROM, switching a kit or CTAG plugin, and registering a user WAV. While one of those runs, the plugin outputs silence for that block instead of stalling the host.
- **Instances share engine state.** Sample-ROM and kit data in the C++ layer are process-wide, as on the hardware. Access is locked, so two instances are safe, but loading a ROM, switching the sample kit or loading an SD-card folder in one changes it for the other.
- **Timing grid.** MIDI reaches the engine on its 32-frame (0.7 ms at 44.1 kHz) block grid, and the plugin reports one block of latency to the host.
- **No right-click menu on Windows and Linux.** Use FUNC 1 or drag and drop to load files there.
- **Not notarized, not code-signed on Windows.** See the [macOS note](#macos-unsigned-builds) above. Windows SmartScreen may warn about the standalone app.
- **macOS builds are Apple Silicon only** for now. Intel Macs can build from source.

## Contributing

Issues and pull requests are welcome. Before opening a pull request, run:

```bash
cargo fmt --all
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test --workspace
```

CI runs the same checks on macOS, Windows and Linux, and builds every bundle. A few rules for this repository:

- Use "TBD-16" and "dadamachines" only to describe compatibility, never as a product name.
- Never commit or bundle `vendor/ctag-tbd/sdcard_image/www`.
- Contributions are accepted under the GPL-3.0-only licence of the project.

Releases follow [RELEASING.md](RELEASING.md); changes are listed in [CHANGELOG.md](CHANGELOG.md).

## Credits and licence

ZS-16 is a derivative of the dadamachines TBD-16 firmware and the CTAG TBD engine. It is released under the **[GNU General Public License v3.0 only](LICENSE)**, the same licence as the firmware.

Upstream projects:

- **[dadamachines/ctag-tbd](https://github.com/dadamachines/ctag-tbd)**: the TBD-16 firmware: GrooveBoxRack, the macro/preset/rack layer and the factory sound library. [Documentation](https://dadamachines.github.io/ctag-tbd/).
- **[ctag-fh-kiel/ctag-tbd](https://github.com/ctag-fh-kiel/ctag-tbd)**: the original CTAG TBD DSP platform by Robert Manzke at the Creative Technologies lab, Kiel University of Applied Sciences.

Copyright in the upstream code belongs to Robert Manzke (CTAG TBD engine and platform core), Johannes Elias Lohbihler / dadamachines (TBD-16 adaptation), Per-Olov Jernberg (macro/preset system and rack layer), and the authors of the third-party libraries vendored under `components/`. See [NOTICE](NOTICE) and the upstream [LICENSE](https://github.com/dadamachines/ctag-tbd/blob/dada-tbd-master/LICENSE).

The dadamachines WebUI is proprietary and is not part of this project or its bundles.
