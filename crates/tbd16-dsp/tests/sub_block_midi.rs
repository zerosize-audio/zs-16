//! `process_stereo` must give the same result whether the host buffer is processed in one call or
//! split into arbitrary sub-slices with `queue_midi` in between (the sample-accurate MIDI pattern).
//! Kept in its own test binary (single test) so no other engine runs concurrently in the process.

use tbd16_dsp::CtagEngine;

const TOTAL: usize = 4096;

fn engine() -> CtagEngine {
    let mut eng = CtagEngine::new(None, None).expect("engine create");
    eng.set_track_machine(8, "td3", 1.0).expect("set bass");
    eng
}

/// Deterministic, non-trivial input so the audio-input path is exercised too.
fn input(i: usize) -> (f32, f32) {
    let x = i as f32;
    ((x * 0.013).sin() * 0.25, (x * 0.007).cos() * 0.25)
}

/// Processes TOTAL frames; `events` are (frame offset, MIDI bytes) and `cuts` are extra split
/// points. Each slice ends at the next event/cut; events are queued right before their slice.
fn render(
    eng: &mut CtagEngine,
    events: &[(usize, Vec<u8>)],
    cuts: &[usize],
) -> (Vec<f32>, Vec<f32>) {
    let mut left: Vec<f32> = (0..TOTAL).map(|i| input(i).0).collect();
    let mut right: Vec<f32> = (0..TOTAL).map(|i| input(i).1).collect();
    let mut bounds: Vec<usize> = events
        .iter()
        .map(|e| e.0)
        .chain(cuts.iter().copied())
        .collect();
    bounds.push(0);
    bounds.push(TOTAL);
    bounds.sort_unstable();
    bounds.dedup();
    for w in bounds.windows(2) {
        let (start, end) = (w[0], w[1]);
        for (_, bytes) in events.iter().filter(|e| e.0 == start) {
            eng.queue_midi(bytes);
        }
        eng.process_stereo(
            &mut left[start..end],
            &mut right[start..end],
            &[0.0; 4],
            &[0; 2],
            120.0,
            4,
        );
    }
    (left, right)
}

#[test]
fn sub_slices_with_midi_match_block_aligned_reference() {
    // Odd slice lengths (1, 7, 31, 33, 333, ...), none a multiple of 32.
    let mut cuts = Vec::new();
    let mut pos = 0;
    for len in [1usize, 7, 31, 33, 333, 5, 64, 1000, 17].iter().cycle() {
        pos += len;
        if pos >= TOTAL {
            break;
        }
        cuts.push(pos);
    }

    // MIDI at offsets that are not block-aligned; the engine delivers each one with the block at
    // the next 32-frame grid boundary (documented latency), so the reference queues the same
    // events exactly on those boundaries and processes in whole 32-frame slices.
    let raw_events: Vec<(usize, Vec<u8>)> = vec![
        (37, vec![0x90, 48, 100]),
        (700, vec![0x80, 48, 0]),
        (701, vec![0x90, 55, 90]),
        (2050, vec![0x90, 55, 0]),
    ];
    let aligned: Vec<(usize, Vec<u8>)> = raw_events
        .iter()
        .map(|(t, b)| (t.div_ceil(32) * 32, b.clone()))
        .collect();
    let grid: Vec<usize> = (32..TOTAL).step_by(32).collect();

    let mut a = engine();
    let (ref_l, ref_r) = render(&mut a, &aligned, &grid);
    let mut b = engine();
    let (got_l, got_r) = render(&mut b, &raw_events, &cuts);

    assert!(got_l.iter().chain(got_r.iter()).all(|x| x.is_finite()));
    let peak = ref_l.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak > 0.01, "reference produced no audio (peak {peak})");
    for i in 0..TOTAL {
        assert!(
            (ref_l[i] - got_l[i]).abs() < 1e-6 && (ref_r[i] - got_r[i]).abs() < 1e-6,
            "mismatch at frame {i}: ref=({}, {}) got=({}, {})",
            ref_l[i],
            ref_r[i],
            got_l[i],
            got_r[i]
        );
    }

    // Single-sample slices for a while must also behave identically to one big call.
    let mut c = engine();
    let mut d = engine();
    let mut l1 = vec![0.0f32; 512];
    let mut r1 = vec![0.0f32; 512];
    c.queue_midi(&[0x90, 48, 100]);
    c.process_stereo(&mut l1, &mut r1, &[0.0; 4], &[0; 2], 120.0, 4);
    d.queue_midi(&[0x90, 48, 100]);
    let mut l2 = vec![0.0f32; 512];
    let mut r2 = vec![0.0f32; 512];
    for i in 0..512 {
        d.process_stereo(
            &mut l2[i..i + 1],
            &mut r2[i..i + 1],
            &[0.0; 4],
            &[0; 2],
            120.0,
            4,
        );
    }
    assert_eq!(l1, l2);
    assert_eq!(r1, r2);
}
