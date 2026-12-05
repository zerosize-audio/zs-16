//! Event handling shared by the macOS and egui editors.
//!
//! The audio thread waits (briefly) on the same runtime mutex the editor takes, so the rule here
//! is: hold the lock only to read or change in-memory state. Disk reads, file writes, WAV
//! decoding and resampling happen with the lock released, through core's prepare/apply split.

use parking_lot::Mutex;
use tbd16_core::{
    IoRequest, Overlay, PendingRecording, PreparedLoad, SaveJob, Screen, Tbd16Runtime, UiAction,
};
use tbd16_ui::UiInputEvent;

/// Slow work collected while the lock is held, run after it is released.
enum Work {
    Load(std::path::PathBuf),
    Save(SaveJob),
    FinalizeRecording(PendingRecording),
}

/// Applies `events` to the runtime and runs any file work they trigger.
///
/// Returns the file dialog the runtime asked for, if any. Opening it is left to the caller
/// because the two editors need different threading for a modal dialog.
pub(crate) fn apply_ui_events(
    runtime: &Mutex<Tbd16Runtime>,
    events: impl IntoIterator<Item = UiInputEvent>,
) -> Option<UiAction> {
    let mut dialog = None;
    let mut work = Vec::new();
    {
        let mut rt = runtime.lock();
        for ev in events {
            if let Some(action) = apply_one(&mut rt, ev, &mut work) {
                dialog = Some(action);
            }
        }
        collect_io_requests(&mut rt, &mut work);
    }
    run_work(runtime, work);
    dialog
}

fn apply_one(rt: &mut Tbd16Runtime, ev: UiInputEvent, work: &mut Vec<Work>) -> Option<UiAction> {
    let action = match ev {
        UiInputEvent::ButtonPress(b) => rt.press_button(b),
        UiInputEvent::ButtonRelease(b) => {
            rt.release_button(b);
            UiAction::None
        }
        UiInputEvent::EncoderTurn(e, d) => {
            rt.turn_encoder(e, d);
            UiAction::None
        }
        UiInputEvent::EncoderClick(e) => rt.click_encoder(e),
        UiInputEvent::EncoderLongPress(e) => {
            rt.long_press_encoder(e);
            UiAction::None
        }
        UiInputEvent::Escape => {
            rt.escape_back();
            UiAction::None
        }
        UiInputEvent::LoadFile(path) => {
            work.push(Work::Load(path));
            UiAction::None
        }
        UiInputEvent::OpenSoundPresets => {
            rt.open_sound_preset_browser();
            touched(rt);
            UiAction::None
        }
        UiInputEvent::OpenTrackKits => {
            rt.overlay = Overlay::None;
            rt.screen = Screen::TrackKitBrowser;
            touched(rt);
            UiAction::None
        }
        UiInputEvent::OpenSdSamples => {
            rt.overlay = Overlay::None;
            rt.screen = Screen::SdSampleBrowser;
            touched(rt);
            UiAction::None
        }
        UiInputEvent::OpenCtagBrowser => {
            rt.screen = Screen::CtagPluginBrowser;
            touched(rt);
            UiAction::None
        }
        UiInputEvent::ResetGroovebox => {
            if let Err(err) = rt.switch_ctag_plugin("GrooveBoxRack") {
                rt.show_toast(short_error(&err));
            }
            touched(rt);
            UiAction::None
        }
        UiInputEvent::SaveTrackPreset => {
            queue_save(rt, work, Tbd16Runtime::prepare_save_active_track_preset);
            UiAction::None
        }
        UiInputEvent::SaveUserKit => {
            queue_save(rt, work, Tbd16Runtime::prepare_save_current_track_kit);
            UiAction::None
        }
        UiInputEvent::ToggleInputSampling => {
            if rt.input_recording {
                rt.stop_input_sampling();
            } else {
                rt.start_input_sampling();
            }
            touched(rt);
            UiAction::None
        }
        UiInputEvent::ToggleMidiOutAll => {
            let all = !rt.sequencer.midi_out_all_tracks;
            rt.sequencer.midi_out_all_tracks = all;
            rt.show_toast(if all {
                "MIDI OUT: ALL TRKS"
            } else {
                "MIDI OUT: EXT ONLY"
            });
            touched(rt);
            UiAction::None
        }
    };
    (action != UiAction::None).then_some(action)
}

fn queue_save(
    rt: &mut Tbd16Runtime,
    work: &mut Vec<Work>,
    prepare: fn(&Tbd16Runtime) -> Result<SaveJob, String>,
) {
    match prepare(rt) {
        Ok(job) => work.push(Work::Save(job)),
        Err(err) => rt.apply_saved(Err(err)),
    }
}

/// Moves requests the runtime queued from inside button handling (and a finished input
/// recording, if the audio thread hasn't handed it to the background task yet) into `work`.
fn collect_io_requests(rt: &mut Tbd16Runtime, work: &mut Vec<Work>) {
    for req in rt.take_io_requests() {
        match req {
            IoRequest::Load(path) => work.push(Work::Load(path)),
            IoRequest::SaveTrackPreset => {
                queue_save(rt, work, Tbd16Runtime::prepare_save_active_track_preset)
            }
            IoRequest::SaveTrackKit => {
                queue_save(rt, work, Tbd16Runtime::prepare_save_current_track_kit)
            }
        }
    }
    if let Some(rec) = rt.take_pending_recording() {
        work.push(Work::FinalizeRecording(rec));
    }
}

/// Runs each job with the lock released, then applies its result under the lock. Applying a
/// result can queue further requests (a manifest that names a sample ROM, say), so loop until
/// the queue is empty, with a cap in case two files keep naming each other.
fn run_work(runtime: &Mutex<Tbd16Runtime>, mut work: Vec<Work>) {
    for _ in 0..8 {
        if work.is_empty() {
            return;
        }
        for job in std::mem::take(&mut work) {
            match job {
                Work::Load(path) => {
                    let prepared = PreparedLoad::prepare(&path);
                    let mut rt = runtime.lock();
                    if let Err(err) = prepared.and_then(|p| rt.apply_prepared_load(p)) {
                        rt.show_toast(short_error(&err));
                    }
                    touched(&mut rt);
                }
                Work::Save(job) => {
                    let result = job.write();
                    let mut rt = runtime.lock();
                    rt.apply_saved(result);
                    touched(&mut rt);
                }
                Work::FinalizeRecording(rec) => {
                    let result = rec.finalize();
                    let mut rt = runtime.lock();
                    rt.apply_finished_recording(result);
                    touched(&mut rt);
                }
            }
        }
        collect_io_requests(&mut runtime.lock(), &mut work);
    }
}

/// Finalizes an input recording handed off by the audio thread. Runs on nih-plug's background
/// task thread.
pub(crate) fn finalize_recording(runtime: &Mutex<Tbd16Runtime>, rec: PendingRecording) {
    run_work(runtime, vec![Work::FinalizeRecording(rec)]);
}

fn touched(rt: &mut Tbd16Runtime) {
    rt.refresh_oled_and_leds();
    rt.state_rev = rt.state_rev.wrapping_add(1);
}

/// The OLED fits about 15 characters after the "ERR: " prefix.
fn short_error(err: &str) -> String {
    let short: String = err.chars().take(15).collect();
    format!("ERR: {short}")
}
