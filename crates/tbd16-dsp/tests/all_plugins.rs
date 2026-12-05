//! Every compiled-in processor must load into the per-instance arena allocator and produce finite
//! output (regression test for the arena / overflow policy in cpp/ctag_allocator_vst.cpp).

use tbd16_dsp::{available_plugin_ids, CtagEngine};

#[test]
fn every_compiled_plugin_loads_and_processes() {
    let mut eng = CtagEngine::new(None, None).expect("engine create");
    let mut failures = Vec::new();
    let ids = available_plugin_ids();
    assert!(
        ids.len() >= 40,
        "expected >=40 compiled plugins, got {}",
        ids.len()
    );
    for id in ids {
        if let Err(e) = eng.load_plugin(&id) {
            failures.push(format!("{id}: {e}"));
            continue;
        }
        assert_eq!(eng.active_plugin_id(), id);
        eng.queue_midi(&[0x90, 60, 100]);
        let (mut l, mut r) = (vec![0.1f32; 256], vec![-0.1f32; 256]);
        eng.process_stereo(&mut l, &mut r, &[0.0; 4], &[0; 2], 120.0, 4);
        assert!(
            l.iter()
                .chain(r.iter())
                .all(|x| x.is_finite() && x.abs() <= 1.5),
            "{id}: bad output"
        );
        eng.queue_midi(&[0x80, 60, 0]);
    }
    assert!(failures.is_empty(), "plugins failed to load: {failures:#?}");
}
