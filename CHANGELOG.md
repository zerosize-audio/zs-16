# Changelog

All notable changes to ZS-16 are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.1.1] - 2026-12-07

### Added

- Keyboard map for the panel's buttons and encoder pushes, matched by key
  position so it works on any keyboard layout. Several keys can be held at
  once, encoder keys give a click or a long press, and key repeat is ignored.
- `F12` key overlay: shows each control's keys on the panel and lets you
  rebind them. The keymap is saved in `keymap.json` in the user data folder.
- MIDI control of every panel parameter: track mix, mute, solo and machine
  parameters, delay, reverb, master, compressor, tempo and swing, as NRPNs on
  a control channel (16 by default, set by the new **MIDI Control Channel**
  parameter).
- Sequencer control over MIDI: play/stop, record mode, track select, mute and
  solo CCs, and Program Change for pattern select.
- MIDI learn by moving a controller while the CC map overlay is open.
- `docs/midi-implementation.md`, generated from the code.

### Changed

- Default keys: steps 9–16 moved to `Q`–`I`, encoder pushes to `A`–`F`,
  `x y a b` to `Z X C V`, and REC to `G`.
- Incoming controllers now update the panel as well as the sound, so the
  screen no longer goes out of step with MIDI.
- 12-bit machine parameters reach the engine at full resolution from the
  panel, presets and MIDI, instead of being rounded to 7 bits.

### Fixed

- Program Change no longer reaches the engine, whose parser misread it and
  could drop the messages that followed.
- CTAG plugin parameters inside groups now show up on the plugin control
  screen.

## [0.1.0]

First public preview.

### Added

- VST3, CLAP and standalone builds for macOS (Apple Silicon), Windows (x64)
  and Linux (x86_64), plus an Audio Unit v2 on macOS.
- The upstream CTAG TBD engine from the dadamachines TBD-16 firmware: the
  16-track GrooveBoxRack and 57 CTAG sound processors.
- A Rust emulation of the RP2350 side of the instrument: 16-track, 6-pattern,
  64-step sequencer with parameter locks, Euclidean and arpeggiator modes,
  the SPI command bus and the 128×64 OLED UI.
- A playable copy of the front panel, drawn from its measured geometry, with
  mouse, scroll-wheel, keyboard and drag-and-drop control.
- The factory SD-card library and sample ROM, bundled with every release.
- Loading of `.tbd` sample ROMs, WAV samples, kit, preset and project JSON,
  `*.tbd-fw.json` manifests, `.uf2`/`.bin` firmware metadata and native DSP
  modules.
- Host sync: transport start/stop, tempo changes, and song-position lock
  that follows loops, seeks and count-ins. MIDI in, sequencer MIDI out with a
  note-off for every note, and state saved with the DAW project.

[Unreleased]: https://github.com/zerosize-audio/zs-16/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/zerosize-audio/zs-16/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/zerosize-audio/zs-16/releases/tag/v0.1.0
