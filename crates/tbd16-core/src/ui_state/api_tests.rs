//! The SPI-style command API ([`Tbd16Runtime::spi_command`]), as the RP2350 side drives the engine.

use super::test_rig::*;
use super::*;

fn ok(resp: SpiResponse) -> String {
    match resp {
        SpiResponse::Ok(s) => s,
        SpiResponse::Err(e) => panic!("command failed: {e}"),
    }
}

#[test]
fn every_spi_request_answers() {
    let mut rt = rt();
    let plugins: Vec<String> =
        serde_json::from_str(&ok(rt.spi_command(SpiRequest::GetPlugins))).unwrap();
    assert!(plugins.iter().any(|p| p == "GrooveBoxRack"));
    assert_eq!(
        ok(rt.spi_command(SpiRequest::GetActivePlugin)),
        "GrooveBoxRack"
    );

    let info: serde_json::Value =
        serde_json::from_str(&ok(rt.spi_command(SpiRequest::GetFirmwareInfo))).unwrap();
    assert_eq!(info["HWV"], "ZS-16");
    assert_eq!(info["PLUGIN"], "GrooveBoxRack");
    assert_eq!(info["FWV"], rt.firmware.version.as_str());

    // Switch to another plugin: the runtime follows (firmware info, screen, parameter list)
    let other = plugins
        .iter()
        .find(|p| *p != "GrooveBoxRack")
        .unwrap()
        .clone();
    assert_eq!(
        ok(rt.spi_command(SpiRequest::SetActivePlugin {
            plugin_id: other.clone()
        })),
        other
    );
    assert!(!rt.engine.is_groovebox());
    assert_eq!(rt.firmware.active_plugin_id, other);
    assert_eq!(rt.screen, Screen::CtagPluginControl);
    assert!(!rt.ctag_active_params.is_empty());
    let info: serde_json::Value =
        serde_json::from_str(&ok(rt.spi_command(SpiRequest::GetFirmwareInfo))).unwrap();
    assert_eq!(info["PLUGIN"], other.as_str());

    let params: serde_json::Value =
        serde_json::from_str(&ok(rt.spi_command(SpiRequest::GetActivePluginParams))).unwrap();
    assert!(params["params"].is_array());
    let presets: serde_json::Value =
        serde_json::from_str(&ok(rt.spi_command(SpiRequest::GetPresets))).unwrap();
    assert!(presets.is_array() || presets.is_object());
    ok(rt.spi_command(SpiRequest::LoadPreset { preset_id: 0 }));

    // Set one parameter, directly and as JSON, and read it back
    let spec = rt
        .ctag_active_params
        .iter()
        .find(|p| p.max > p.min + 1)
        .expect("a ranged parameter")
        .clone();
    ok(rt.spi_command(SpiRequest::SetPluginParam {
        param_id: spec.id.clone(),
        value: spec.min + 1,
    }));
    let current = |rt: &Tbd16Runtime| {
        rt.ctag_active_params
            .iter()
            .find(|p| p.id == spec.id)
            .unwrap()
            .current
    };
    assert_eq!(current(&rt), spec.min + 1);
    let json = format!(
        r#"{{"params":[{{"id":"{}","current":{}}}]}}"#,
        spec.id, spec.max
    );
    ok(rt.spi_command(SpiRequest::SetPluginParamsJson { json }));
    assert_eq!(current(&rt), spec.max);

    // Errors come back as errors
    assert!(matches!(
        rt.spi_command(SpiRequest::SetActivePlugin {
            plugin_id: "NoSuchPlugin".into()
        }),
        SpiResponse::Err(_)
    ));
    assert_eq!(rt.firmware.active_plugin_id, other);
    assert!(matches!(
        rt.spi_command(SpiRequest::SetPluginParam {
            param_id: "a\0b".into(),
            value: 1
        }),
        SpiResponse::Err(_)
    ));
    assert!(matches!(
        rt.spi_command(SpiRequest::SetPluginParamsJson { json: "x\0".into() }),
        SpiResponse::Err(_)
    ));

    // Back to the groovebox: the tracks are put back into the engine
    ok(rt.spi_command(SpiRequest::SetActivePlugin {
        plugin_id: "GrooveBoxRack".into(),
    }));
    assert!(rt.engine.is_groovebox());
    assert_eq!(rt.screen, Screen::Sound);
    assert_eq!(
        engine_param(&rt, "ch1_lev"),
        Some(rt.sequencer.tracks[0].level)
    );
}
