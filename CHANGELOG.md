# Changelog

All notable changes to ZS-16 are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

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

[Unreleased]: https://github.com/zerosize-audio/zs-16/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/zerosize-audio/zs-16/releases/tag/v0.1.0
