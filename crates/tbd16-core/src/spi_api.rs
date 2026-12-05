//! Exact command protocol matching dadamachines/dada-tbd-app-template/src/SpiAPI.h
//! Routes RP2350-side commands (opcodes 0x01..0x23) to the native ESP32-P4 ctag-tbd DSP engine.

use serde::{Deserialize, Serialize};
use tbd16_dsp::{available_plugin_ids, CtagEngine};

use crate::firmware::FirmwareInfo;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpiCommandOpcode {
    GetPlugins = 0x01,
    GetActivePlugin = 0x02,
    GetActivePluginParams = 0x03,
    SetActivePlugin = 0x04,
    SetPluginParam = 0x05,
    GetPresets = 0x08,
    LoadPreset = 0x0B,
    SetPluginParamsJson = 0x14,
    GetFirmwareInfo = 0x19,
    SetAbletonLinkTempo = 0x20,
    SetAbletonLinkStartStop = 0x21,
}

#[derive(Debug, Clone)]
pub enum SpiRequest {
    GetPlugins,
    GetActivePlugin,
    GetActivePluginParams,
    SetActivePlugin { plugin_id: String },
    SetPluginParam { param_id: String, value: i32 },
    GetPresets,
    LoadPreset { preset_id: i32 },
    SetPluginParamsJson { json: String },
    GetFirmwareInfo,
}

#[derive(Debug, Clone)]
pub enum SpiResponse {
    Ok(String),
    Err(String),
}

pub fn execute_spi_command(
    engine: &mut CtagEngine,
    fw_info: &FirmwareInfo,
    req: SpiRequest,
) -> SpiResponse {
    match req {
        SpiRequest::GetPlugins => {
            let ids = available_plugin_ids();
            match serde_json::to_string(&ids) {
                Ok(s) => SpiResponse::Ok(s),
                Err(e) => SpiResponse::Err(e.to_string()),
            }
        }
        SpiRequest::GetActivePlugin => SpiResponse::Ok(engine.active_plugin_id()),
        SpiRequest::GetActivePluginParams => SpiResponse::Ok(engine.get_params_json()),
        SpiRequest::SetActivePlugin { plugin_id } => match engine.load_plugin(&plugin_id) {
            Ok(()) => SpiResponse::Ok(plugin_id),
            Err(e) => SpiResponse::Err(e),
        },
        SpiRequest::SetPluginParam { param_id, value } => {
            match engine.set_param(&param_id, value) {
                Ok(()) => SpiResponse::Ok("OK".to_string()),
                Err(e) => SpiResponse::Err(e),
            }
        }
        SpiRequest::GetPresets => SpiResponse::Ok(engine.get_presets_json()),
        SpiRequest::LoadPreset { preset_id } => match engine.load_preset(preset_id) {
            Ok(()) => SpiResponse::Ok("OK".to_string()),
            Err(e) => SpiResponse::Err(e),
        },
        SpiRequest::SetPluginParamsJson { json } => match engine.apply_params_json(&json) {
            Ok(()) => SpiResponse::Ok("OK".to_string()),
            Err(e) => SpiResponse::Err(e),
        },
        SpiRequest::GetFirmwareInfo => {
            let payload = serde_json::json!({
                "HWV": "ZS-16",
                "FWV": fw_info.version,
                "NAME": fw_info.name,
                "PLUGIN": fw_info.active_plugin_id,
                "SROM": fw_info.sample_rom_name,
                "OTA": 0
            });
            SpiResponse::Ok(payload.to_string())
        }
    }
}
