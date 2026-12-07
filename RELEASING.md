# Releasing ZS-16

Releases are made by the [CI workflow](.github/workflows/ci.yml). When a push to
`main` carries a `Cargo.toml` version that has no `v<version>` tag yet, and all
three platforms build and pass their tests, CI publishes a GitHub pre-release
`v<version>` on that commit: one archive per platform, the source archive and a
`SHA256SUMS.txt`, with the version's `CHANGELOG.md` section as the notes. It
creates the tag itself. A push to `main` that does not change the version
releases nothing.

Pushing a `v<version>` tag by hand still works and does the same; the tag must
match `Cargo.toml`.

## Checklist

1. **Changelog.** Move the entries under `[Unreleased]` in `CHANGELOG.md` into a
   new `## [X.Y.Z] - YYYY-MM-DD` section and update the links at the bottom.
   CI refuses to release a version without a section.
2. **Version.** Set `version` under `[workspace.package]` in `Cargo.toml`, then
   run `cargo check` so `Cargo.lock` follows.
3. **Host test** (before the version bump reaches `main`). Load the VST3 and
   CLAP (and the AU on macOS) from a branch's CI artifacts in at least one DAW
   per platform you can reach, and check:
   - host sync: play and stop, a tempo change, starting mid-bar, a loop
     region, and a count-in (step 1 must land on the downbeat);
   - MIDI out recorded into a clip with "MIDI Out All Tracks" on: no hanging
     notes after stop;
   - saving and reopening a project;
   - loading a WAV and a `.tbd` sample ROM;
   - closing the editor while a file dialog is open;
   - two instances side by side.
4. **Push to `main`.** Commit the version and changelog together and push. If
   CI fails, the release is not made; fix and push again, and the next green
   run releases.
5. **Check.** The archives must not contain `sdcard_image/www` (the build
   fails if they do, but look once anyway). Untick "pre-release" on the
   [releases page](https://github.com/zerosize-audio/zs-16/releases) once the
   project leaves preview.

## Archive layout

```
ZS-16-0.1.0-<platform>/
  ZS-16.vst3/          VST3 bundle, factory library in Contents/Resources
  ZS-16.clap           CLAP (a bundle with resources on macOS, a single file elsewhere)
  ZS-16.component/     Audio Unit v2 (macOS only)
  tbd16-standalone     standalone app (.exe on Windows)
  sdcard_image/        factory library, used by the standalone app and the CLAP
  sample-rom.tbd       factory sample ROM
  README.md  LICENSE  NOTICE
```

Platforms: `macos-arm64` (`.zip`), `windows-x86_64` (`.zip`),
`linux-x86_64` (`.tar.gz`).

## GPL source obligations

The archives contain object code built from GPL-3.0 sources, including the
`vendor/ctag-tbd` submodule. GitHub's automatic source archives do **not**
include submodules, so the release job also attaches
`zs-16-X.Y.Z-src.tar.gz`: the tagged tree with every submodule, minus `.git`
and the proprietary `sdcard_image/www`. Keep it attached to the release.
