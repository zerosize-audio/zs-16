//! A fresh process with no usable assets: creation must still succeed, report what is missing in
//! `startup_warnings`, and process audio without panicking. Own test binary, so the process-global
//! sdcard root is never set by another test.

use std::path::Path;
use tbd16_dsp::CtagEngine;

#[test]
fn engine_without_assets_reports_warnings_and_still_runs() {
    let missing = Path::new("/nonexistent/tbd16-no-assets");
    let mut eng = CtagEngine::new(Some(missing), Some(&missing.join("sample-rom.tbd")))
        .expect("missing assets must not be fatal");
    let warnings = eng.startup_warnings();
    assert!(
        warnings.len() >= 2,
        "expected sdcard + ROM warnings, got {warnings:?}"
    );
    assert!(warnings.iter().all(|w| !w.trim().is_empty()));
    assert!(eng.sdcard_root().is_none());
    assert_eq!(eng.sample_rom_slice_count(), 0);

    eng.queue_midi(&[0x99, 36, 120, 0x90, 48, 100]);
    for chunk in [1usize, 31, 33, 235] {
        let mut l = vec![0.0f32; chunk];
        let mut r = vec![0.0f32; chunk];
        eng.process_stereo(&mut l, &mut r, &[0.0; 4], &[0; 2], 120.0, 4);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
    }
}
