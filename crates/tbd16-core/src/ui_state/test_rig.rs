//! Shared helpers for the panel tests: drive the runtime the way the editor does and read back
//! what reached the DSP engine.

use super::*;

pub(crate) fn rt() -> Tbd16Runtime {
    crate::test_util::init_test_env();
    let mut rt = Tbd16Runtime::new().expect("runtime init");
    rt.toast = None;
    rt
}

/// Presses and releases `btn`, returning the press action.
pub(crate) fn tap(rt: &mut Tbd16Runtime, btn: ButtonId) -> UiAction {
    let a = rt.press_button(btn);
    rt.release_button(btn);
    a
}

/// Holds `modifier` while pressing and releasing `btn`.
pub(crate) fn tap_with(rt: &mut Tbd16Runtime, modifier: ButtonId, btn: ButtonId) -> UiAction {
    rt.press_button(modifier);
    let a = tap(rt, btn);
    rt.release_button(modifier);
    a
}

pub(crate) fn step(n: u8) -> ButtonId {
    ButtonId::Step(n)
}

pub(crate) const KNOBS: [EncoderId; 4] = [
    EncoderId::Knob1,
    EncoderId::Knob2,
    EncoderId::Knob3,
    EncoderId::Knob4,
];

/// Current text of the OLED toast, or "" when none is showing.
pub(crate) fn toast(rt: &Tbd16Runtime) -> String {
    rt.toast.as_ref().map(|t| t.0.clone()).unwrap_or_default()
}

/// Rack parameters the rack sets by name but leaves out of its parameter list, so their value
/// cannot be read back (see `knowYourself` in the vendored GrooveBoxRack).
pub(crate) const UNLISTED_RACK_PARAMS: &[&str] = &[
    "fx1_input_hp",
    "fx2_diffuse",
    "fx2_predelay",
    "fx2_input_gain",
    "fx2_hp",
    "sum_drive",
];

/// The engine's current value of parameter `id` (queued changes included), or `None` for one of
/// [`UNLISTED_RACK_PARAMS`]. Any other unknown id fails the test.
pub(crate) fn engine_param(rt: &Tbd16Runtime, id: &str) -> Option<i32> {
    let found = rt
        .engine
        .get_param_specs()
        .into_iter()
        .find(|p| p.id == id)
        .map(|p| p.current);
    assert!(
        found.is_some() || UNLISTED_RACK_PARAMS.contains(&id),
        "engine has no parameter '{id}'"
    );
    found
}

/// Splits raw queued MIDI into messages (channel messages and the private 5-byte CC14).
pub(crate) fn split_midi(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let n = match bytes[i] {
            0xF4 => 5,
            s if s & 0xF0 == 0xC0 || s & 0xF0 == 0xD0 => 2,
            _ => 3,
        };
        let end = (i + n).min(bytes.len());
        out.push(bytes[i..end].to_vec());
        i = end;
    }
    out
}

/// MIDI the engine has queued since `mark` (a previous `rt.engine.queued_midi().len()`).
pub(crate) fn midi_since(rt: &Tbd16Runtime, mark: usize) -> Vec<Vec<u8>> {
    split_midi(&rt.engine.queued_midi()[mark..])
}

pub(crate) fn mark(rt: &Tbd16Runtime) -> usize {
    rt.engine.queued_midi().len()
}

pub(crate) fn note_ons(msgs: &[Vec<u8>]) -> Vec<(u8, u8)> {
    msgs.iter()
        .filter(|m| m.len() == 3 && m[0] & 0xF0 == 0x90 && m[2] > 0)
        .map(|m| (m[0] & 0x0F, m[1]))
        .collect()
}

/// Lets queued engine work run (one short block, transport stopped).
pub(crate) fn flush(rt: &mut Tbd16Runtime) {
    let mut l = vec![0.0f32; 64];
    let mut r = vec![0.0f32; 64];
    rt.process_audio(&mut l, &mut r, 48_000.0, &[], None, false);
}

/// First track whose current machine is melodic (not a drum voice).
pub(crate) fn synth_track(rt: &Tbd16Runtime) -> usize {
    rt.sequencer
        .tracks
        .iter()
        .take(15)
        .position(|t| !t.is_drum)
        .expect("a synth track")
}
