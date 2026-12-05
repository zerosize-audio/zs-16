# Releasing ZS-16

Releases are built by the [CI workflow](.github/workflows/ci.yml). Pushing a
tag `vX.Y.Z` builds every platform, then creates a **draft pre-release** on
GitHub with one archive per platform and a `SHA256SUMS.txt`. Nothing is
published until someone presses "Publish release".

## Checklist

1. **Version.** Set `version` under `[workspace.package]` in `Cargo.toml`, then
   run `cargo check` so `Cargo.lock` follows. The tag must match it: CI refuses
   to draft a release for `v0.2.0` if the crates say `0.1.0`.
2. **Changelog.** Move the entries under `[Unreleased]` in `CHANGELOG.md` into
   a new `## [X.Y.Z]` section and update the links at the bottom. CI uses this
   section as the release notes.
3. **Green CI on `main`.** All three platforms must pass.
4. **Host test.** Load the VST3 and CLAP (and the AU on macOS) from the CI
   artifacts in at least one DAW per platform you can reach, and check:
   - host sync: play and stop, a tempo change, starting mid-bar, a loop
     region, and a count-in (step 1 must land on the downbeat);
   - MIDI out recorded into a clip with "MIDI Out All Tracks" on: no hanging
     notes after stop;
   - saving and reopening a project;
   - loading a WAV and a `.tbd` sample ROM;
   - closing the editor while a file dialog is open;
   - two instances side by side.
5. **Licence check.** The archives must not contain `sdcard_image/www`. The
   build fails if they do, but look once anyway.
6. **Tag and push.**

   ```bash
   git tag -a v0.1.0 -m "ZS-16 0.1.0"
   ```

   ```bash
   git push origin v0.1.0
   ```

7. **Publish.** When the workflow finishes, open the draft on the
   [releases page](https://github.com/zerosize-audio/zs-16/releases), read the
   notes, and publish it. Untick "pre-release" once the project leaves preview.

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
