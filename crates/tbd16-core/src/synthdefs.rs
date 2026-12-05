use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// Embedded official factory synthdefinitions.json from dadamachines/ctag-tbd
pub const EMBEDDED_SYNTHDEFS_JSON: &str =
    include_str!("../../../vendor/ctag-tbd/sdcard_image/factory/synthdefinitions.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SynthDefinitions {
    pub tracks: Vec<TrackDef>,
    pub machines: Vec<MachineDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackDef {
    pub index: usize,
    #[serde(rename = "type")]
    pub track_type: String, // "drum", "synth", "fx"
    pub name: String,
    pub midichannel: u8,
    #[serde(default)]
    pub drumnote: u8,
    #[serde(default)]
    pub basecc: u8,
    pub machines: Vec<String>,
    #[serde(default)]
    pub defaultbank: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MachineDef {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub machine_type: String,
    #[serde(default)]
    pub parameters: Vec<MachineParamDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MachineParamDef {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub param_type: String, // "cc" (0..127) or "nrpm" (0..4095)
    pub ctrl: u8,
    #[serde(default)]
    pub def: i32,
}

impl SynthDefinitions {
    pub fn load_embedded() -> Self {
        serde_json::from_str(EMBEDDED_SYNTHDEFS_JSON)
            .expect("embedded synthdefinitions.json must parse cleanly")
    }

    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let bytes = crate::firmware::read_capped(
            path,
            crate::firmware::MAX_JSON_BYTES,
            "synthdefinitions.json",
        )?;
        serde_json::from_slice(&bytes)
            .map_err(|e| format!("Failed to parse synthdefinitions.json: {e}"))
    }

    pub fn machine_by_id(&self, id: &str) -> Option<&MachineDef> {
        self.machines.iter().find(|m| m.id == id)
    }

    pub fn track_by_index(&self, idx: usize) -> Option<&TrackDef> {
        self.tracks.iter().find(|t| t.index == idx)
    }

    pub fn machine_map(&self) -> HashMap<String, MachineDef> {
        self.machines
            .iter()
            .cloned()
            .map(|m| (m.id.clone(), m))
            .collect()
    }
}

impl MachineParamDef {
    /// Maximum UI value (127 for standard 7-bit CC, 4095 for 12-bit NRPN)
    pub fn max_value(&self) -> i32 {
        if self.param_type == "nrpm" {
            4095
        } else {
            127
        }
    }

    /// Normalize parameter value to 0.0..=1.0
    pub fn normalize(&self, val: i32) -> f32 {
        let max = self.max_value().max(1) as f32;
        (val as f32 / max).clamp(0.0, 1.0)
    }

    /// Convert UI value to MIDI CC 0..=127 byte for GrooveBoxRack::handleMidiControlChange
    pub fn to_midi_cc7(&self, val: i32) -> u8 {
        if self.param_type == "nrpm" {
            ((val.clamp(0, 4095) * 127) / 4095) as u8
        } else {
            val.clamp(0, 127) as u8
        }
    }

    /// Format value cleanly for the 128x64 OLED display (Hz, ms, %, dB, etc.)
    pub fn format_oled_value(&self, val: i32) -> String {
        let norm = self.normalize(val);
        let id_low = self.id.to_lowercase();
        let name_low = self.name.to_lowercase();

        if id_low.contains("freq")
            || id_low.contains("cutoff")
            || name_low.contains("freq")
            || name_low.contains("cutoff")
        {
            let hz = 20.0 * (1000.0f32).powf(norm);
            if hz >= 1000.0 {
                format!("{:.1}k", hz / 1000.0)
            } else {
                format!("{}Hz", hz.round() as i32)
            }
        } else if id_low.contains("decay")
            || id_low.contains("release")
            || id_low.contains("time")
            || id_low.contains("atk")
        {
            let ms = 5.0 * (400.0f32).powf(norm);
            if ms >= 1000.0 {
                format!("{:.1}s", ms / 1000.0)
            } else {
                format!("{}ms", ms.round() as i32)
            }
        } else if id_low.contains("pan") {
            let p = ((norm - 0.5) * 100.0).round() as i32;
            if p == 0 {
                "C".to_string()
            } else if p < 0 {
                format!("L{}", -p)
            } else {
                format!("R{}", p)
            }
        } else if id_low.contains("tune") || id_low.contains("pitch") || id_low.contains("semi") {
            let st = ((norm - 0.5) * 48.0).round() as i32;
            if st > 0 {
                format!("+{st}")
            } else {
                format!("{st}")
            }
        } else {
            format!("{}%", (norm * 100.0).round() as i32)
        }
    }
}

/// Visual icon glyph style for a parameter on the TBD-16 OLED display
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamGraphic {
    SineWave,
    TriangleFilter,
    DecayCurve,
    DirtWave,
    LevelBar,
    PanDial,
    RingDial,
}

impl MachineParamDef {
    pub fn graphic_kind(&self) -> ParamGraphic {
        let k = format!("{} {}", self.id, self.name).to_lowercase();
        if k.contains("freq")
            || k.contains("pitch")
            || k.contains("tune")
            || k.contains("osc")
            || k.contains("fm")
        {
            ParamGraphic::SineWave
        } else if k.contains("tone")
            || k.contains("cut")
            || k.contains("filt")
            || k.contains("res")
            || k.contains("timbre")
        {
            ParamGraphic::TriangleFilter
        } else if k.contains("decay")
            || k.contains("env")
            || k.contains("rel")
            || k.contains("atk")
            || k.contains("time")
            || k.contains("len")
        {
            ParamGraphic::DecayCurve
        } else if k.contains("dirt")
            || k.contains("drive")
            || k.contains("dist")
            || k.contains("grit")
            || k.contains("crush")
            || k.contains("fold")
            || k.contains("morph")
        {
            ParamGraphic::DirtWave
        } else if k.contains("pan") {
            ParamGraphic::PanDial
        } else if k.contains("lev")
            || k.contains("vol")
            || k.contains("gain")
            || k.contains("mix")
            || k.contains("send")
            || k.contains("amt")
        {
            ParamGraphic::LevelBar
        } else {
            ParamGraphic::RingDial
        }
    }
}
