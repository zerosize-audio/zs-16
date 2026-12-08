//! Plugin patch files under `user/plugins/` are rewritten on every plugin load. These tests run
//! against a private copy of the sdcard image (the sdcard root is process-global, so they live in
//! one test function in their own test binary).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};

use tbd16_dsp::CtagEngine;

const PLUGIN: &str = "GrooveBoxRack";

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// A copy of the bundled sdcard image without samples, web UI or runtime user patch files.
fn private_sdcard() -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/ctag-tbd/sdcard_image");
    let dst = std::env::temp_dir().join(format!("tbd16-user-patch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dst);
    for sub in ["factory", "system"] {
        copy_dir(&src.join(sub), &dst.join(sub));
    }
    std::fs::create_dir_all(dst.join("user/plugins")).unwrap();
    dst
}

fn assert_parses(path: &Path) {
    let text = std::fs::read(path).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&text)
        .unwrap_or_else(|e| panic!("{} does not parse: {e}", path.display()));
    assert!(
        json.get("patches").is_some_and(|p| p.is_array()),
        "{} has no patches",
        path.display()
    );
}

fn plays(engine: &mut CtagEngine) -> bool {
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    engine.process_stereo(&mut l, &mut r, &[0.0; 4], &[0; 2], 120.0, 4);
    l.iter().chain(&r).all(|x| x.is_finite())
}

#[test]
fn user_patch_files_survive_damage_and_concurrent_loads() {
    let root = private_sdcard();
    let user_file = root.join(format!("user/plugins/mp-{PLUGIN}.json"));

    // A damaged user copy (as left by an interrupted write) is replaced from factory/
    std::fs::write(&user_file, vec![0u8; 3000]).unwrap();
    let mut engine = CtagEngine::new(Some(&root), None).expect("engine");
    engine
        .load_plugin(PLUGIN)
        .expect("load over a damaged user file");
    assert!(plays(&mut engine));
    assert_parses(&user_file);
    drop(engine);

    // Many engines (each plugin load rewrites the user copy) never leave a torn file behind
    let threads = 6;
    let barrier = Arc::new(Barrier::new(threads));
    let handles: Vec<_> = (0..threads)
        .map(|_| {
            let (barrier, root) = (barrier.clone(), root.clone());
            std::thread::spawn(move || {
                barrier.wait();
                for _ in 0..4 {
                    let mut engine = CtagEngine::new(Some(&root), None).expect("engine");
                    engine.load_plugin(PLUGIN).expect("load");
                }
            })
        })
        .collect();
    for h in handles {
        h.join().expect("loader thread");
    }
    assert_parses(&user_file);
    let leftovers: Vec<_> = std::fs::read_dir(root.join("user/plugins"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".tmp-"))
        .collect();
    assert!(leftovers.is_empty(), "temporary files left: {leftovers:?}");

    let _ = std::fs::remove_dir_all(&root);
}
