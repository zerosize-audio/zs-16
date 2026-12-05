//! Disk-touching work split into "prepare/write" halves that need no runtime reference (and can
//! therefore run on a background thread outside the runtime lock) and cheap "apply" halves that
//! install the result into a [`Tbd16Runtime`].
//!
//! - Loads: [`PreparedLoad::prepare`] then [`Tbd16Runtime::apply_prepared_load`].
//! - Saves: [`Tbd16Runtime::prepare_save_active_track_preset`] / [`Tbd16Runtime::prepare_save_current_track_kit`],
//!   then [`SaveJob::write`], then [`Tbd16Runtime::apply_saved`].
//! - Input recording: [`Tbd16Runtime::take_pending_recording`], [`PendingRecording::finalize`],
//!   then [`Tbd16Runtime::apply_finished_recording`].
//! - UI actions that need disk I/O queue an [`IoRequest`] (see [`Tbd16Runtime::take_io_requests`]).
//! - Host state: [`Tbd16Runtime::snapshot_json`] / [`Tbd16Runtime::restore_snapshot_json`].

use std::fmt;
use std::path::{Path, PathBuf};

use tbd16_dsp::ExternalDspModule;

use crate::firmware::{
    inspect_firmware_path, resolve_manifest_relative_path, FirmwareKind, FirmwareManifestJson,
    LoadedArtifact,
};
use crate::sdcard_library::{
    make_user_kit_entry, SaveJob, SavedItem, SdCardLibrary, SdSampleEntry, TrackKitTrackSpec,
};
use crate::sequencer::Sequencer;
use crate::synthdefs::SynthDefinitions;
use crate::ui_state::{
    sync_all_tracks_to_engine, GlobalFxState, Screen, Tbd16Runtime, Tbd16Snapshot,
};
use crate::wav_loader::{
    prepare_recorded_audio_for_rompler, prepare_wav_for_rompler, PreparedUserWav,
};

/// Largest project/state JSON accepted by [`Tbd16Runtime::restore_snapshot_json`].
pub const MAX_SNAPSHOT_JSON_BYTES: usize = 16 * 1024 * 1024;

/// Disk I/O requested by a UI action (button/encoder/menu). The editor services each request
/// outside the runtime lock and hands the result back via [`Tbd16Runtime::apply_prepared_load`]
/// or [`Tbd16Runtime::apply_saved`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IoRequest {
    /// Load this file/folder: `PreparedLoad::prepare(path)` then `apply_prepared_load`.
    Load(PathBuf),
    /// Save the active track as a user Sound Preset: `prepare_save_active_track_preset`,
    /// `SaveJob::write`, `apply_saved`.
    SaveTrackPreset,
    /// Save tracks 1-15 as a user kit: `prepare_save_current_track_kit`, `SaveJob::write`,
    /// `apply_saved`.
    SaveTrackKit,
}

/// Input audio captured by the audio thread, waiting to be turned into a [`PendingRecording`].
#[derive(Debug)]
pub(crate) struct RecordedInput {
    pub(crate) samples: Vec<f32>,
    pub(crate) sample_rate: f32,
    pub(crate) track: usize,
}

/// A stopped input recording ready to be resampled and written to disk by
/// [`PendingRecording::finalize`] (no runtime reference needed).
#[derive(Debug)]
pub struct PendingRecording {
    samples: Vec<f32>,
    sample_rate: u32,
    slot: u32,
    track: usize,
    name: String,
    out_dir: PathBuf,
}

/// A recording written to disk, ready for [`Tbd16Runtime::apply_finished_recording`].
#[derive(Debug, Clone)]
pub struct FinishedRecording {
    /// Track the sample will be assigned to (Rompler).
    pub track: usize,
    /// Absolute user sample slot (bank * 32 + slice).
    pub slot: u32,
    /// The normalized WAV on disk.
    pub wav: PreparedUserWav,
}

impl PendingRecording {
    /// Track this recording will be assigned to.
    pub fn track(&self) -> usize {
        self.track
    }

    /// Resamples to 44.1 kHz, normalizes and writes the WAV into the user samples folder.
    pub fn finalize(self) -> Result<FinishedRecording, String> {
        if self.samples.len() < 256 {
            return Err("Recorded sample too short".to_string());
        }
        let wav = prepare_recorded_audio_for_rompler(
            &self.samples,
            self.sample_rate,
            self.slot,
            &self.name,
            Some(&self.out_dir),
        )?;
        Ok(FinishedRecording {
            track: self.track,
            slot: self.slot,
            wav,
        })
    }
}

enum PreparedKind {
    SampleRom {
        path: PathBuf,
        size_bytes: usize,
    },
    Wav(PreparedUserWav),
    Dylib {
        path: PathBuf,
        // Keeps the library mapped so installing it under the lock is only a refcount bump
        _module: ExternalDspModule,
    },
    Uf2 {
        path: PathBuf,
        family: String,
        blocks: usize,
        payload_bytes: usize,
        base_addr: u32,
        detected_plugin: Option<String>,
    },
    Esp32 {
        path: PathBuf,
        project_name: String,
        version: String,
        idf_version: String,
        size_bytes: usize,
        detected_plugin: Option<String>,
    },
    Manifest {
        path: PathBuf,
        manifest: Box<FirmwareManifestJson>,
        sample_rom: Option<PathBuf>,
        dylib: Option<(PathBuf, ExternalDspModule)>,
        params_json: Option<String>,
    },
    Project(Box<Tbd16Snapshot>),
    PresetParams {
        name: String,
        raw_json: String,
    },
    SdCard {
        root: PathBuf,
        defs: Option<SynthDefinitions>,
        library: Box<SdCardLibrary>,
    },
}

/// A firmware / sample ROM / WAV / JSON / dylib / SD-card folder load whose disk reads,
/// parsing, WAV decoding, folder scanning and dylib opening are already done.
/// Install it with [`Tbd16Runtime::apply_prepared_load`].
pub struct PreparedLoad {
    source: PathBuf,
    kind: PreparedKind,
}

impl fmt::Debug for PreparedLoad {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match &self.kind {
            PreparedKind::SampleRom { .. } => "SampleRom",
            PreparedKind::Wav(_) => "Wav",
            PreparedKind::Dylib { .. } => "Dylib",
            PreparedKind::Uf2 { .. } => "Uf2",
            PreparedKind::Esp32 { .. } => "Esp32",
            PreparedKind::Manifest { .. } => "Manifest",
            PreparedKind::Project(_) => "Project",
            PreparedKind::PresetParams { .. } => "PresetParams",
            PreparedKind::SdCard { .. } => "SdCard",
        };
        f.debug_struct("PreparedLoad")
            .field("source", &self.source)
            .field("kind", &kind)
            .finish()
    }
}

/// Base of the user WAV slots (bank 1, slices 16..31): absolute slot = 48 + track.
const USER_WAV_BANK: u32 = 1;
const USER_WAV_SLICE_BASE: u32 = 16;

impl PreparedLoad {
    /// Does every slow part of a load: reads and parses the file, decodes/resamples a WAV into
    /// the sample cache, scans an SD-card folder, validates manifest paths and opens dylibs.
    /// Takes no runtime reference so it can run on any thread.
    pub fn prepare(path: &Path) -> Result<PreparedLoad, String> {
        let artifact = inspect_firmware_path(path)?;
        let kind = match artifact {
            LoadedArtifact::SampleRom { path, size_bytes } => {
                PreparedKind::SampleRom { path, size_bytes }
            }
            LoadedArtifact::WavSample { path } => PreparedKind::Wav(prepare_wav_for_rompler(
                &path,
                USER_WAV_BANK * 32 + USER_WAV_SLICE_BASE,
            )?),
            LoadedArtifact::DynamicDsp { path } => {
                let module = ExternalDspModule::load(&path)?;
                PreparedKind::Dylib {
                    path,
                    _module: module,
                }
            }
            LoadedArtifact::Uf2Firmware {
                path,
                family,
                blocks,
                payload_bytes,
                base_addr,
                detected_plugin,
            } => PreparedKind::Uf2 {
                path,
                family,
                blocks,
                payload_bytes,
                base_addr,
                detected_plugin,
            },
            LoadedArtifact::Esp32Firmware {
                path,
                project_name,
                version,
                idf_version,
                size_bytes,
                detected_plugin,
            } => PreparedKind::Esp32 {
                path,
                project_name,
                version,
                idf_version,
                size_bytes,
                detected_plugin,
            },
            LoadedArtifact::JsonManifest { path, manifest } => {
                let base_dir = path
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .to_path_buf();
                // Referenced files must be relative and stay inside the manifest's folder
                let sample_rom = match &manifest.sample_rom {
                    Some(rel) => match resolve_manifest_relative_path(&base_dir, rel) {
                        Ok(p) => Some(p),
                        Err(e) if e.contains("not found") => None,
                        Err(e) => return Err(e),
                    },
                    None => None,
                };
                let dylib = match &manifest.dylib {
                    Some(rel) => {
                        let p = resolve_manifest_relative_path(&base_dir, rel)?;
                        let module = ExternalDspModule::load(&p)?;
                        Some((p, module))
                    }
                    None => None,
                };
                let params_json = manifest.params.as_ref().map(|v| v.to_string());
                PreparedKind::Manifest {
                    path,
                    manifest: Box::new(manifest),
                    sample_rom,
                    dylib,
                    params_json,
                }
            }
            LoadedArtifact::JsonPreset { path, raw_json } => {
                if json_looks_like_project(&raw_json) {
                    let snap = parse_snapshot_json(&raw_json, &SynthDefinitions::load_embedded())?;
                    PreparedKind::Project(Box::new(snap))
                } else {
                    let name = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("preset")
                        .to_string();
                    PreparedKind::PresetParams { name, raw_json }
                }
            }
            LoadedArtifact::SdCardDir { path } => {
                let synth_path = path.join("factory/synthdefinitions.json");
                let defs = SynthDefinitions::load_from_file(&synth_path).ok();
                let lib_defs = defs.clone().unwrap_or_else(SynthDefinitions::load_embedded);
                let library = SdCardLibrary::load(Some(&path), &lib_defs);
                PreparedKind::SdCard {
                    root: path,
                    defs,
                    library: Box::new(library),
                }
            }
        };
        Ok(PreparedLoad {
            source: path.to_path_buf(),
            kind,
        })
    }

    /// The path this load was prepared from.
    pub fn source(&self) -> &Path {
        &self.source
    }
}

/// True if a JSON document is a ZS-16 project/state (has a top-level `"sequencer"` object).
fn json_looks_like_project(raw: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .is_some_and(|v| v.get("sequencer").is_some_and(|s| s.is_object()))
}

/// Deep-merges `overlay` onto `base`: objects merge per key, arrays of objects merge per
/// element (keeping extra base elements), everything else is replaced by the overlay.
fn merge_json(base: &mut serde_json::Value, overlay: serde_json::Value) {
    use serde_json::Value;
    match (base, overlay) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                match b.get_mut(&k) {
                    Some(slot) => merge_json(slot, v),
                    None => {
                        b.insert(k, v);
                    }
                }
            }
        }
        (Value::Array(b), Value::Array(o))
            if b.iter().all(Value::is_object)
                && o.iter().all(Value::is_object)
                && !b.is_empty() =>
        {
            for (i, v) in o.into_iter().enumerate() {
                if i < b.len() {
                    merge_json(&mut b[i], v);
                } else {
                    b.push(v);
                }
            }
        }
        (slot, v) => *slot = v,
    }
}

/// Parses a (possibly older, partial or hostile) project JSON into a sanitized snapshot.
///
/// Missing fields are filled from a fresh default project built from `defs`; the result is
/// validated by [`Tbd16Snapshot::sanitize`].
pub fn parse_snapshot_json(json: &str, defs: &SynthDefinitions) -> Result<Tbd16Snapshot, String> {
    if json.len() > MAX_SNAPSHOT_JSON_BYTES {
        return Err("Project state too large".to_string());
    }
    let incoming: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("Invalid project JSON: {e}"))?;
    if !incoming.get("sequencer").is_some_and(|s| s.is_object()) {
        return Err("Not a ZS-16 project (missing \"sequencer\")".to_string());
    }
    let mut merged = serde_json::to_value(Tbd16Snapshot::default_for(defs))
        .map_err(|e| format!("Failed to build default project: {e}"))?;
    merge_json(&mut merged, incoming);
    let mut snap: Tbd16Snapshot =
        serde_json::from_value(merged).map_err(|e| format!("Invalid project state: {e}"))?;
    snap.sanitize(defs);
    Ok(snap)
}

impl Tbd16Snapshot {
    /// A fresh default project (demo grooves, default mixer/FX).
    pub fn default_for(defs: &SynthDefinitions) -> Self {
        Self {
            sequencer: Sequencer::new(defs),
            global_fx: GlobalFxState::default(),
            active_track: 0,
            active_plugin_id: "GrooveBoxRack".to_string(),
            record_mode: Default::default(),
            screen: Screen::Sound,
        }
    }

    /// Validates every index/range (see [`Sequencer::sanitize`]), clamps parameter values to
    /// their machine's ranges (padding missing ones with defaults) and resets transient state.
    pub fn sanitize(&mut self, defs: &SynthDefinitions) {
        self.sequencer.sanitize_with_template(&Sequencer::new(defs));
        self.sequencer.playing = false;
        for tr in &mut self.sequencer.tracks {
            if let Some(mdef) = defs.machine_by_id(tr.active_machine_id()) {
                let n = mdef.parameters.len();
                if tr.param_values.len() < n {
                    let start = tr.param_values.len();
                    tr.param_values
                        .extend(mdef.parameters[start..].iter().map(|p| p.def));
                }
                tr.param_values.truncate(n);
                // A few factory defaults sit above the nominal 12-bit range, so allow up to them
                for (v, pdef) in tr.param_values.iter_mut().zip(&mdef.parameters) {
                    *v = (*v).clamp(0, pdef.max_value().max(pdef.def));
                }
            }
        }
        self.global_fx.sanitize();
        self.active_track = self.active_track.min(crate::sequencer::NUM_TRACKS - 1);
        if self.active_plugin_id.len() > 128 {
            self.active_plugin_id.clear();
        }
        if self.screen == Screen::BootSplash {
            self.screen = Screen::Sound;
        }
    }
}

impl Tbd16Runtime {
    /// Serializes the persistent project state (no transient playback state) for host saving.
    pub fn snapshot_json(&self) -> String {
        serde_json::to_string(&self.snapshot()).unwrap_or_default()
    }

    /// Restores host-saved state. Tolerates older/partial JSON (missing fields take defaults),
    /// sanitizes everything, never starts playback. On error the runtime is left unchanged.
    pub fn restore_snapshot_json(&mut self, json: &str) -> Result<(), String> {
        let snap = parse_snapshot_json(json, &self.defs)?;
        self.restore_snapshot(snap);
        Ok(())
    }

    /// Queues a disk I/O request for the editor (see [`Tbd16Runtime::take_io_requests`]).
    pub(crate) fn request_io(&mut self, req: IoRequest) {
        if self.io_requests.len() < 64 {
            self.io_requests.push(req);
        }
    }

    /// Takes all disk I/O requested by UI actions since the last call. Service each outside the
    /// lock: `Load(p)` -> `PreparedLoad::prepare(&p)` -> `apply_prepared_load`;
    /// `SaveTrackPreset`/`SaveTrackKit` -> `prepare_save_*` (under the lock, cheap) ->
    /// `SaveJob::write` -> `apply_saved`.
    pub fn take_io_requests(&mut self) -> Vec<IoRequest> {
        std::mem::take(&mut self.io_requests)
    }

    /// Services all queued I/O requests and a pending recording synchronously on the calling
    /// thread (standalone app / tests only: this does disk I/O while `self` is borrowed).
    pub fn run_io_requests_blocking(&mut self) {
        for req in self.take_io_requests() {
            match req {
                IoRequest::Load(path) => {
                    let res =
                        PreparedLoad::prepare(&path).and_then(|l| self.apply_prepared_load(l));
                    if let Err(err) = res {
                        self.show_error_toast(&err);
                    }
                }
                IoRequest::SaveTrackPreset => {
                    let res = self
                        .prepare_save_active_track_preset()
                        .and_then(SaveJob::write);
                    self.apply_saved(res);
                }
                IoRequest::SaveTrackKit => {
                    let res = self
                        .prepare_save_current_track_kit()
                        .and_then(SaveJob::write);
                    self.apply_saved(res);
                }
            }
        }
        if let Some(rec) = self.take_pending_recording() {
            let res = rec.finalize();
            self.apply_finished_recording(res);
        }
    }

    fn show_error_toast(&mut self, err: &str) {
        let short: String = err.chars().take(15).collect();
        self.show_toast(format!("ERR: {short}"));
        self.refresh_oled_and_leds();
    }

    // ---------------------------------------------------------------- input recording

    /// Arms live input sampling (max 4 s). The record buffer is reserved here, on the calling
    /// (UI) thread, so the audio thread never grows it.
    pub fn start_input_sampling(&mut self) {
        let sr = self.last_sample_rate.clamp(8_000.0, 384_000.0);
        let frames = (sr * 4.0) as usize + 1;
        self.input_record_buf.clear();
        if self.input_record_buf.capacity() < frames {
            self.input_record_buf.reserve(frames);
        }
        self.input_record_track = self.active_track.min(14);
        self.input_recording = true;
        self.show_toast("REC INPUT (4S MAX)");
    }

    /// Stops live input sampling and stashes the buffer for [`Tbd16Runtime::take_pending_recording`].
    /// No disk I/O. Recordings shorter than 256 samples are discarded.
    pub fn stop_input_sampling(&mut self) {
        if !self.input_recording {
            return;
        }
        self.input_recording = false;
        if self.input_record_buf.len() < 256 {
            self.input_record_buf.clear();
            self.show_toast("REC TOO SHORT");
            return;
        }
        let samples = std::mem::take(&mut self.input_record_buf);
        self.pending_recording = Some(crate::io_jobs::RecordedInput {
            samples,
            sample_rate: self.input_record_sr,
            track: self.input_record_track,
        });
        self.show_toast("SAVING SAMPLE...");
    }

    /// Takes a stopped recording (stopped by the UI or automatically by the audio thread when the
    /// 4 s buffer filled). Run [`PendingRecording::finalize`] off the lock, then hand the result to
    /// [`Tbd16Runtime::apply_finished_recording`]. Poll this regularly from the editor.
    pub fn take_pending_recording(&mut self) -> Option<PendingRecording> {
        let rec = self.pending_recording.take()?;
        self.user_rec_counter = self.user_rec_counter.wrapping_add(1);
        let track = rec.track.min(14);
        let slot = (112u32 + (track as u32 % 16)).min(127);
        Some(PendingRecording {
            samples: rec.samples,
            sample_rate: rec.sample_rate.round().clamp(8_000.0, 384_000.0) as u32,
            slot,
            track,
            name: format!("REC_T{:02}_{:02}", track + 1, self.user_rec_counter),
            out_dir: SdCardLibrary::user_storage_root().join("samples"),
        })
    }

    /// Installs a finished recording: registers the WAV with the engine, switches its track to
    /// the Rompler on that slot, adds it to the sample browser and shows a toast (or an error toast).
    pub fn apply_finished_recording(&mut self, rec: Result<FinishedRecording, String>) {
        if let Err(err) = self.apply_finished_recording_msg(rec) {
            if err.contains("too short") {
                self.show_toast("REC TOO SHORT");
            } else {
                self.show_error_toast(&err);
            }
        }
        self.refresh_oled_and_leds();
    }

    fn apply_finished_recording_msg(
        &mut self,
        rec: Result<FinishedRecording, String>,
    ) -> Result<String, String> {
        let rec = rec?;
        let prepared = rec.wav;
        self.engine.register_user_wav(
            rec.slot,
            &prepared.normalized_path,
            prepared.nsamples,
            prepared.data_offset,
            &prepared.display_name,
        )?;
        let track = rec.track.min(14);
        self.assign_rompler_slot(track, rec.slot / 32, rec.slot % 32);
        self.sd_library.samples.push(SdSampleEntry {
            category: "USER".to_string(),
            name: prepared.display_name.clone(),
            path: prepared.normalized_path.clone(),
        });
        let msg = format!("SAMPLED T{}: {}", track + 1, prepared.display_name);
        self.show_toast(msg.clone());
        self.state_rev = self.state_rev.wrapping_add(1);
        Ok(msg)
    }

    /// Synchronous stop + finalize + apply (standalone/tests). Does disk I/O on the calling thread.
    pub fn finish_input_sampling(&mut self) -> Result<String, String> {
        self.stop_input_sampling();
        let rec = self
            .take_pending_recording()
            .ok_or_else(|| "Recorded sample too short".to_string())?;
        let res = rec.finalize();
        let out = self.apply_finished_recording_msg(res);
        if let Err(err) = &out {
            self.show_error_toast(err);
        }
        out
    }

    /// Points `track` at a Rompler sample slot (bank/slice), resets its Rompler params and
    /// auditions it.
    fn assign_rompler_slot(&mut self, track: usize, bank: u32, slice_in_bank: u32) {
        let Some(tr) = self.sequencer.tracks.get_mut(track) else {
            return;
        };
        let Some(ro_idx) = tr.available_machines.iter().position(|m| m == "ro") else {
            return;
        };
        if tr.machine_idx != ro_idx {
            tr.clear_param_locks_and_automation();
        }
        tr.machine_idx = ro_idx;
        if let Some(mdef) = self.defs.machine_by_id("ro") {
            tr.param_values = mdef.parameters.iter().map(|p| p.def).collect();
            if tr.param_values.len() >= 12 {
                tr.param_values[0] = bank as i32; // Bank
                tr.param_values[1] = slice_in_bank as i32; // Slice
                tr.param_values[2] = 0; // Start
                tr.param_values[3] = 127; // End
                tr.param_values[4] = 127; // Cutoff wide open
                tr.param_values[8] = 0; // Attack 0
                tr.param_values[9] = 127; // Decay full
                tr.param_values[10] = 96; // Speed +1.0x (cv 3072)
                tr.param_values[11] = 64; // Pitch 0 ST (cv 2048)
            }
        }
        let ro_vm = self.sd_library.volmult_for_machine("ro");
        let _ = self.engine.set_track_machine(track as u8, "ro", ro_vm);
        let ch_prefix = format!("ch{}_smp", track + 1);
        let _ = self.engine.set_param(
            &format!("{ch_prefix}_bank"),
            bank.saturating_mul(32).min(4095) as i32,
        );
        let _ = self.engine.set_param(
            &format!("{ch_prefix}_slice"),
            slice_in_bank.saturating_mul(32).min(4095) as i32,
        );
        let _ = self.engine.set_param(&format!("{ch_prefix}_start"), 0);
        let _ = self.engine.set_param(&format!("{ch_prefix}_end"), 4095);
        let _ = self.engine.set_param(&format!("{ch_prefix}_fc"), 4095);
        let _ = self.engine.set_param(&format!("{ch_prefix}_fq"), 0);
        let _ = self.engine.set_param(&format!("{ch_prefix}_ft"), 0);
        let _ = self.engine.set_param(&format!("{ch_prefix}_atk"), 0);
        let _ = self.engine.set_param(&format!("{ch_prefix}_dcy"), 4095);
        let _ = self.engine.set_param(&format!("{ch_prefix}_speed"), 3072); // +1.0x natural forward speed
        let _ = self.engine.set_param(&format!("{ch_prefix}_pitch"), 2048); // 0 semitones (center)

        // Audition immediately
        let tr = &mut self.sequencer.tracks[track];
        let note = if tr.is_drum { tr.drum_note } else { 60 };
        self.engine
            .queue_midi(&[0x90 | (tr.midi_channel & 0x0F), note, 118]);
        tr.trigger_flash = 1.0;
    }

    // ---------------------------------------------------------------- saves

    /// Captures the active track as a user Sound Preset save job (in-memory only, cheap).
    pub fn prepare_save_active_track_preset(&self) -> Result<SaveJob, String> {
        let tr = self
            .sequencer
            .tracks
            .get(self.active_track)
            .ok_or_else(|| "No active track".to_string())?;
        let mid = tr.active_machine_id();
        let mname = self
            .defs
            .machine_by_id(mid)
            .map(|m| m.name.as_str())
            .unwrap_or(mid);
        let prefix = format!("usr-{mid}-");
        let count = self
            .sd_library
            .sound_presets
            .iter()
            .filter(|p| p.id.starts_with(&prefix))
            .count()
            + 1;
        let id = format!("usr-{mid}-{count:02}");
        let name = format!("User {mname} {count:02}");
        let entry =
            self.sd_library
                .make_user_preset_entry(&id, &name, mid, mname, &tr.param_values);
        Ok(SaveJob::preset(entry))
    }

    /// Captures tracks 1-15 as a user kit save job (in-memory only, cheap).
    pub fn prepare_save_current_track_kit(&self) -> Result<SaveJob, String> {
        let count = self
            .sd_library
            .track_kits
            .iter()
            .filter(|k| k.id.starts_with("usr-kit-"))
            .count()
            + 1;
        let kit_id = format!("usr-kit-{count:02}");
        let kit_name = format!("User Kit {count:02}");
        let mut specs = Vec::with_capacity(15);
        let mut presets = Vec::with_capacity(15);
        for ti in 0..15 {
            let tr = &self.sequencer.tracks[ti];
            let mid = tr.active_machine_id();
            let pid = format!("{kit_id}-t{:02}", ti + 1);
            let pname = format!("K{count:02} T{:02} {}", ti + 1, mid.to_uppercase());
            presets.push(self.sd_library.make_user_preset_entry(
                &pid,
                &pname,
                mid,
                "UserKit",
                &tr.param_values,
            ));
            let (sb, ss) = if mid == "ro" && tr.param_values.len() >= 2 {
                (
                    Some(tr.param_values[0].clamp(0, 127) as u32),
                    Some(tr.param_values[1].clamp(0, 127) as u32),
                )
            } else {
                (None, None)
            };
            specs.push(TrackKitTrackSpec {
                index: ti,
                preset_id: pid,
                machine_id: Some(mid.to_string()),
                sample_bank: sb,
                sample_slice: ss,
            });
        }
        let sample_kit_idx = if self.firmware.sample_rom_name.contains("A4 Dub") {
            1
        } else {
            0
        };
        let kit = make_user_kit_entry(&kit_id, &kit_name, sample_kit_idx, &specs);
        Ok(SaveJob::kit(presets, kit))
    }

    /// Installs the result of a [`SaveJob::write`]: updates the in-memory library (no rescan) and
    /// shows a toast (or an error toast).
    pub fn apply_saved(&mut self, result: Result<SavedItem, String>) {
        match result {
            Ok(item) => {
                self.sd_library.insert_saved(&item);
                if let SavedItem::Kit { kit, .. } = &item {
                    self.active_kit_name = kit.name.clone();
                }
                self.show_toast(item.message());
            }
            Err(err) => self.show_error_toast(&err),
        }
        self.state_rev = self.state_rev.wrapping_add(1);
        self.refresh_oled_and_leds();
    }

    /// Synchronous save of the active track preset (disk I/O on the calling thread).
    pub fn save_active_track_preset(&mut self) -> Result<String, String> {
        let res = self
            .prepare_save_active_track_preset()
            .and_then(SaveJob::write);
        let msg = res.as_ref().map(SavedItem::message).map_err(Clone::clone);
        self.apply_saved(res);
        msg
    }

    /// Synchronous save of the current kit (disk I/O on the calling thread).
    pub fn save_current_track_kit(&mut self) -> Result<String, String> {
        let res = self
            .prepare_save_current_track_kit()
            .and_then(SaveJob::write);
        let msg = res.as_ref().map(SavedItem::message).map_err(Clone::clone);
        self.apply_saved(res);
        msg
    }

    // ---------------------------------------------------------------- loads

    /// Loads ANY supported TBD-16 firmware, sample ROM, kit/preset JSON, .uf2, .bin, .dylib, or
    /// SD card folder synchronously (prepare + apply). Prefer the split API off the audio lock.
    pub fn load_firmware_file(&mut self, path: &Path) -> Result<String, String> {
        let load = PreparedLoad::prepare(path)?;
        self.apply_prepared_load_msg(load)
    }

    /// Installs a [`PreparedLoad`] into the runtime/engine (cheap; see the report notes for the
    /// few engine calls that still read files natively).
    pub fn apply_prepared_load(&mut self, load: PreparedLoad) -> Result<(), String> {
        self.apply_prepared_load_msg(load).map(|_| ())
    }

    fn adopt_detected_plugin(&mut self, detected_plugin: Option<&str>) {
        let Some(pid) = detected_plugin else {
            return;
        };
        if !self.ctag_plugins.iter().any(|p| p == pid) {
            return;
        }
        let _ = self.engine.load_plugin(pid);
        self.firmware.active_plugin_id = pid.to_string();
        if pid == "GrooveBoxRack" {
            sync_all_tracks_to_engine(
                &mut self.engine,
                &self.sequencer,
                &self.defs,
                &self.global_fx,
            );
        } else {
            self.ctag_active_params = self.engine.get_param_specs();
        }
    }

    fn apply_prepared_load_msg(&mut self, load: PreparedLoad) -> Result<String, String> {
        let msg = match load.kind {
            PreparedKind::SampleRom { path, size_bytes } => {
                self.engine.load_sample_rom(&path)?;
                if self.engine.is_groovebox() {
                    sync_all_tracks_to_engine(
                        &mut self.engine,
                        &self.sequencer,
                        &self.defs,
                        &self.global_fx,
                    );
                }
                let fname = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("sample-rom.tbd")
                    .to_string();
                self.firmware.sample_rom_name = fname.clone();
                self.firmware.sample_rom_bytes = size_bytes;
                format!("ROM: {} ({}KB)", fname, size_bytes / 1024)
            }
            PreparedKind::Wav(prepared) => {
                // Dedicated user WAV slot in Bank 1 (slots 16..31 => absolute sample slot 48..63)
                let track = self.active_track.min(14); // Tracks 0..14 support Rompler
                let slice_in_bank = USER_WAV_SLICE_BASE + track as u32;
                let sample_slot = USER_WAV_BANK * 32 + slice_in_bank;
                self.engine.register_user_wav(
                    sample_slot,
                    &prepared.normalized_path,
                    prepared.nsamples,
                    prepared.data_offset,
                    &prepared.display_name,
                )?;
                self.assign_rompler_slot(track, USER_WAV_BANK, slice_in_bank);
                format!("WAV T{}: {}", track + 1, prepared.display_name)
            }
            PreparedKind::Dylib { path, _module } => {
                // Already mapped by `prepare`, so this only bumps the loader's refcount
                let name = self.engine.load_external_module(&path)?;
                drop(_module);
                self.firmware.name = name.clone();
                self.firmware.version = "dylib-fw".to_string();
                self.firmware.active_plugin_id = format!("EXT:{name}");
                self.firmware.kind = FirmwareKind::ExternalDylib(path);
                self.firmware.notes = "Loaded external native DSP module".to_string();
                self.screen = Screen::FirmwareInfo;
                format!("DYLIB FW: {name}")
            }
            PreparedKind::Uf2 {
                path,
                family,
                blocks,
                payload_bytes,
                base_addr,
                detected_plugin,
            } => {
                let fname = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("firmware.uf2")
                    .to_string();
                self.adopt_detected_plugin(detected_plugin.as_deref());
                self.firmware.name = fname.clone();
                self.firmware.version = family.clone();
                self.firmware.notes = format!(
                    "{} blk, {}KB @0x{:X}",
                    blocks,
                    payload_bytes / 1024,
                    base_addr
                );
                self.firmware.kind = FirmwareKind::Uf2Binary {
                    path,
                    family,
                    blocks,
                    payload_bytes,
                    base_addr,
                };
                self.screen = Screen::FirmwareInfo;
                format!("UF2 LOADED: {fname}")
            }
            PreparedKind::Esp32 {
                path,
                project_name,
                version,
                idf_version,
                size_bytes,
                detected_plugin,
            } => {
                self.adopt_detected_plugin(detected_plugin.as_deref());
                self.firmware.name = project_name.clone();
                self.firmware.version = version.clone();
                self.firmware.notes = format!("P4 {} ({}KB)", idf_version, size_bytes / 1024);
                self.firmware.kind = FirmwareKind::Esp32Bin {
                    path,
                    project_name: project_name.clone(),
                    version,
                    idf_version,
                    size_bytes,
                };
                self.screen = Screen::FirmwareInfo;
                format!("P4 BIN: {project_name}")
            }
            PreparedKind::Manifest {
                path,
                manifest,
                sample_rom,
                dylib,
                params_json,
            } => {
                if let (Some(rom_p), Some(rom_rel)) = (&sample_rom, &manifest.sample_rom) {
                    if self.engine.load_sample_rom(rom_p).is_ok() {
                        self.firmware.sample_rom_name = rom_rel.clone();
                    }
                }
                if let Some((dp, module)) = dylib {
                    self.engine.load_external_module(&dp)?;
                    drop(module);
                } else if let Some(pid) = &manifest.plugin_id {
                    self.switch_ctag_plugin(pid)?;
                }
                if let Some(idx) = manifest.preset_index {
                    let _ = self.engine.load_preset(idx);
                }
                if let Some(machines) = &manifest.track_machines {
                    for (tr_idx, mid) in machines {
                        let Some(t) = self.sequencer.tracks.get_mut(*tr_idx as usize) else {
                            continue;
                        };
                        let Some(pos) = t.available_machines.iter().position(|m| m == mid) else {
                            continue;
                        };
                        if pos != t.machine_idx {
                            t.clear_param_locks_and_automation();
                        }
                        t.machine_idx = pos;
                        let vm = self.sd_library.volmult_for_machine(mid);
                        let _ = self.engine.set_track_machine(*tr_idx, mid, vm);
                    }
                }
                if let Some(params) = &params_json {
                    let _ = self.engine.apply_params_json(params);
                }
                let fw_name = manifest.name.clone().unwrap_or_else(|| {
                    path.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("TBD-FW")
                        .to_string()
                });
                self.firmware.name = fw_name.clone();
                if let Some(v) = manifest.version {
                    self.firmware.version = v;
                }
                self.firmware.kind = FirmwareKind::JsonBundle {
                    path,
                    bundle_type: "Manifest".to_string(),
                };
                format!("FW: {fw_name}")
            }
            PreparedKind::Project(snap) => {
                self.restore_snapshot(*snap);
                "PROJECT LOADED".to_string()
            }
            PreparedKind::PresetParams { name, raw_json } => {
                let _ = self.engine.apply_params_json(&raw_json);
                format!("PRESET: {name}")
            }
            PreparedKind::SdCard {
                root,
                defs,
                library,
            } => {
                self.engine.set_sdcard_root(&root)?;
                if let Some(new_defs) = defs {
                    self.defs = new_defs;
                }
                self.engine.refresh_sample_rom();
                self.sd_library = *library;
                self.sound_preset_cursor = 0;
                self.track_kit_cursor = 0;
                self.sd_sample_cursor = 0;
                format!(
                    "SD: {}P {}K",
                    self.sd_library.sound_presets.len(),
                    self.sd_library.track_kits.len()
                )
            }
        };
        self.show_toast(msg.clone());
        self.state_rev = self.state_rev.wrapping_add(1);
        self.refresh_oled_and_leds();
        Ok(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sequencer::TimedMidi;

    fn new_rt() -> Tbd16Runtime {
        crate::test_util::init_test_env();
        Tbd16Runtime::new().expect("runtime init")
    }

    use crate::test_util::lock_sample_rom;

    fn render(rt: &mut Tbd16Runtime, n: usize, midi: &[TimedMidi]) -> Vec<f32> {
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        rt.process_audio_synced(&mut l, &mut r, 48_000.0, midi, None, None, false);
        l.iter()
            .zip(&r)
            .map(|(a, b)| a.abs().max(b.abs()))
            .collect()
    }

    #[test]
    fn snapshot_json_round_trips() {
        let _guard = lock_sample_rom();
        let mut rt = new_rt();
        rt.sequencer.bpm = 133.0;
        rt.sequencer.tracks[3].patterns[2].steps[5].active = true;
        rt.sequencer.tracks[3].patterns[2].steps[5]
            .plocks
            .insert(1, 77);
        rt.global_fx.reverb_level = 1234;
        rt.active_track = 9;
        let json = rt.snapshot_json();

        let mut rt2 = new_rt();
        rt2.restore_snapshot_json(&json).expect("restore");
        assert_eq!(rt2.snapshot_json(), json);
        assert!(!rt2.sequencer.playing);
        assert_eq!(rt2.active_track, 9);
    }

    #[test]
    fn partial_snapshot_json_fills_defaults() {
        let _guard = lock_sample_rom();
        let mut rt = new_rt();
        rt.sequencer.playing = true;
        rt.restore_snapshot_json(r#"{"sequencer":{"bpm":99.5,"tracks":[{"muted":true}]}}"#)
            .expect("partial project restores");
        assert!((rt.sequencer.bpm - 99.5).abs() < 1e-3);
        assert_eq!(rt.sequencer.tracks.len(), crate::sequencer::NUM_TRACKS);
        assert!(rt.sequencer.tracks[0].muted);
        assert!(!rt.sequencer.tracks[1].muted);
        assert!(!rt.sequencer.playing, "restoring never starts playback");
        assert!(rt.sequencer.tracks.iter().all(|t| t.active_note.is_none()));
    }

    #[test]
    fn hostile_snapshot_json_is_sanitized_or_rejected() {
        let _guard = lock_sample_rom();
        let mut rt = new_rt();
        let before = rt.snapshot_json();
        assert!(rt.restore_snapshot_json("not json").is_err());
        assert!(
            rt.restore_snapshot_json(r#"{"global_fx":{}}"#).is_err(),
            "missing sequencer"
        );
        assert!(rt
            .restore_snapshot_json(r#"{"sequencer":{"tracks":"nope"}}"#)
            .is_err());
        assert_eq!(
            rt.snapshot_json(),
            before,
            "failed restores leave state untouched"
        );

        let mut v: serde_json::Value = serde_json::from_str(&before).unwrap();
        v["sequencer"]["bpm"] = serde_json::json!(1e9);
        v["active_track"] = serde_json::json!(999);
        v["active_plugin_id"] = serde_json::json!("NoSuchPlugin");
        let t0 = &mut v["sequencer"]["tracks"][0];
        t0["machine_idx"] = serde_json::json!(4000);
        t0["active_pattern"] = serde_json::json!(77);
        t0["param_values"] = serde_json::json!([999_999, -5]);
        t0["patterns"][0]["steps"][0]["ratchets"] = serde_json::json!(200);
        t0["patterns"][0]["steps"][0]["probability"] = serde_json::json!(250);
        rt.restore_snapshot_json(&v.to_string())
            .expect("sanitized restore");

        assert!(rt.sequencer.bpm <= 300.0);
        assert!(rt.active_track < crate::sequencer::NUM_TRACKS);
        assert_ne!(rt.firmware.active_plugin_id, "NoSuchPlugin");
        let t = &rt.sequencer.tracks[0];
        assert!(t.machine_idx < t.available_machines.len());
        assert!(t.active_pattern < t.patterns.len());
        let mdef = rt.defs.machine_by_id(t.active_machine_id()).unwrap();
        assert_eq!(t.param_values.len(), mdef.parameters.len());
        for (v, p) in t.param_values.iter().zip(&mdef.parameters) {
            assert!((0..=p.max_value().max(p.def)).contains(v));
        }
        assert_eq!(t.patterns[0].steps[0].ratchets, 8);
        assert_eq!(t.patterns[0].steps[0].probability, 100);
    }

    #[test]
    fn midi_input_offsets_are_rendered_sample_accurately() {
        let _guard = lock_sample_rom();
        let mut rt = new_rt();
        let _ = render(&mut rt, 2048, &[]);
        let tr = &rt.sequencer.tracks[0];
        let on = [0x90 | (tr.midi_channel & 0x0F), tr.drum_note, 120];
        let out = render(&mut rt, 1024, &[TimedMidi::new(256, on)]);
        let first = out
            .iter()
            .position(|&s| s > 1e-4)
            .expect("note should sound");
        assert!(
            (256..256 + 64).contains(&first),
            "note at offset 256 started at sample {first}"
        );
    }

    #[test]
    fn stop_sends_note_offs_to_daw_midi_out() {
        let _guard = lock_sample_rom();
        let mut rt = new_rt();
        rt.sequencer.clear_all_patterns();
        rt.sequencer.midi_out_all_tracks = true;
        let mel = rt
            .sequencer
            .tracks
            .iter()
            .position(|t| {
                !t.is_drum && !crate::sequencer::is_external_midi_machine(t.active_machine_id())
            })
            .unwrap();
        let ch = rt.sequencer.tracks[mel].midi_channel & 0x0F;
        let st = &mut rt.sequencer.tracks[mel].patterns[0].steps[0];
        st.active = true;
        st.note = 61;
        st.probability = 100;
        st.gate_steps = 16;
        rt.sequencer.playing = true;
        rt.sequencer.reset_playhead();
        let _ = render(&mut rt, 512, &[]);
        assert!(rt
            .daw_midi_out
            .iter()
            .any(|e| e.bytes == [0x90 | ch, 61, st_vel(&rt, mel)]));
        rt.daw_midi_out.clear();

        rt.sequencer.playing = false;
        rt.stop_all_notes();
        let _ = render(&mut rt, 512, &[]);
        assert!(
            rt.daw_midi_out
                .iter()
                .any(|e| e.bytes == [0x80 | ch, 61, 0]),
            "expected note-off in DAW MIDI out, got {:?}",
            rt.daw_midi_out
        );
        assert!(
            !rt.daw_midi_out.iter().any(|e| e.bytes[0] & 0xF0 == 0x90),
            "no new notes after stop"
        );
    }

    fn st_vel(rt: &Tbd16Runtime, ti: usize) -> u8 {
        rt.sequencer.tracks[ti].patterns[0].steps[0]
            .velocity
            .clamp(1, 127)
    }

    #[test]
    fn save_requests_run_off_the_runtime_and_update_the_library() {
        let _guard = lock_sample_rom();
        let mut rt = new_rt();
        rt.request_io(IoRequest::SaveTrackPreset);
        rt.request_io(IoRequest::SaveTrackKit);
        let reqs = rt.take_io_requests();
        assert_eq!(
            reqs,
            vec![IoRequest::SaveTrackPreset, IoRequest::SaveTrackKit]
        );
        assert!(rt.take_io_requests().is_empty());

        let n_presets = rt.sd_library.sound_presets.len();
        let n_kits = rt.sd_library.track_kits.len();
        let preset_job = rt.prepare_save_active_track_preset().unwrap();
        let kit_job = rt.prepare_save_current_track_kit().unwrap();
        // The writes need no runtime reference (they would run on a worker thread)
        let saved_preset = std::thread::spawn(move || preset_job.write())
            .join()
            .unwrap();
        let saved_kit = std::thread::spawn(move || kit_job.write()).join().unwrap();
        let preset_path = match &saved_preset {
            Ok(SavedItem::Preset(p)) => p.id.clone(),
            other => panic!("preset save failed: {other:?}"),
        };
        rt.apply_saved(saved_preset);
        rt.apply_saved(saved_kit);
        assert_eq!(rt.sd_library.sound_presets.len(), n_presets + 1 + 15);
        assert_eq!(rt.sd_library.track_kits.len(), n_kits + 1);
        assert!(rt
            .sd_library
            .sound_presets
            .iter()
            .any(|p| p.id == preset_path));
        let root = SdCardLibrary::user_storage_root();
        assert!(
            root.starts_with(std::env::temp_dir()),
            "tests must not write the real user library"
        );
    }

    #[test]
    fn input_recording_is_finalized_outside_the_runtime() {
        let _guard = lock_sample_rom();
        let mut rt = new_rt();
        rt.active_track = 5;
        rt.start_input_sampling();
        let mut l: Vec<f32> = (0..4096).map(|i| (i as f32 * 0.07).sin() * 0.5).collect();
        let mut r = l.clone();
        rt.process_audio_synced(&mut l, &mut r, 48_000.0, &[], None, None, false);
        rt.stop_input_sampling();
        let pending = rt.take_pending_recording().expect("pending recording");
        assert_eq!(pending.track(), 5);
        assert!(rt.take_pending_recording().is_none());
        let finished = std::thread::spawn(move || pending.finalize())
            .join()
            .unwrap();
        rt.apply_finished_recording(finished);
        assert_eq!(rt.sequencer.tracks[5].active_machine_id(), "ro");
        assert!(rt
            .sd_library
            .samples
            .iter()
            .any(|s| s.name.starts_with("REC_T06")));
    }
}
