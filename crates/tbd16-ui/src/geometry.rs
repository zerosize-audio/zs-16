//! Panel coordinates in millimetres for the 110 x 110 mm TBD-16-compatible front panel,
//! measured from the published hardware panel layout.

use tbd16_core::{ButtonId, EncoderId};

pub const PANEL_W_MM: f32 = 110.0;
pub const PANEL_H_MM: f32 = 110.0;
pub const PANEL_CORNER_MM: f32 = 1.0;

// OLED display bezel & active window (mm) — clean glossy black glass margin around active 128x64 area
pub const OLED_CX_MM: f32 = 55.0;
pub const OLED_CY_MM: f32 = 17.6;
pub const OLED_BODY_W_MM: f32 = 58.4;
pub const OLED_BODY_H_MM: f32 = 30.9;
pub const OLED_VIEW_W_MM: f32 = 52.0;
pub const OLED_VIEW_H_MM: f32 = 26.0;

pub const SCREWS_MM: [(f32, f32); 4] = [(8.9, 8.9), (101.1, 8.9), (8.9, 101.1), (101.1, 101.1)];

#[derive(Debug, Clone, Copy)]
pub struct EncoderGeom {
    pub id: EncoderId,
    pub x: f32,
    pub y: f32,
    pub diameter: f32,
    pub tooltip: &'static str,
}

pub const ENCODERS_MM: [EncoderGeom; 4] = [
    EncoderGeom {
        id: EncoderId::Knob1,
        x: 13.50,
        y: 45.0,
        diameter: 13.4,
        tooltip: "Knob 1 (Drag / Scroll to turn, Double-click to push)",
    },
    EncoderGeom {
        id: EncoderId::Knob2,
        x: 41.17,
        y: 45.0,
        diameter: 13.4,
        tooltip: "Knob 2 (Drag / Scroll to turn, Double-click to push)",
    },
    EncoderGeom {
        id: EncoderId::Knob3,
        x: 68.84,
        y: 45.0,
        diameter: 13.4,
        tooltip: "Knob 3 (Drag / Scroll to turn, Double-click to push)",
    },
    EncoderGeom {
        id: EncoderId::Knob4,
        x: 96.51,
        y: 45.0,
        diameter: 13.4,
        tooltip: "Knob 4 (Drag / Scroll to turn, Double-click to push)",
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    DarkBlank,
    DarkArrowUp,
    DarkArrowDown,
    DarkArrowLeft,
    DarkArrowRight,
    DarkRecDot,
    DarkPlayTri,
    LightGrayShift,
    SlateBlueHyper,
    DarkLetter(char),
    StepBlank,
    StepBeatDash,
}

#[derive(Debug, Clone, Copy)]
pub struct ButtonGeom {
    pub id: ButtonId,
    pub x: f32,
    pub y: f32,
    pub diameter: f32,
    pub style: ButtonStyle,
    pub tooltip: &'static str,
}

pub const AUX_BUTTONS_MM: [ButtonGeom; 14] = [
    // Flanking OLED
    ButtonGeom {
        id: ButtonId::Func1,
        x: 13.50,
        y: 19.50,
        diameter: 7.8,
        style: ButtonStyle::DarkBlank,
        tooltip: "FUNC 1 — Project & Firmware Loader Menu",
    },
    ButtonGeom {
        id: ButtonId::Func2,
        x: 96.50,
        y: 19.50,
        diameter: 7.8,
        style: ButtonStyle::DarkBlank,
        tooltip: "FUNC 2 — Toggle Global Sound / Sound",
    },
    // Upper middle row (y = 58.65)
    ButtonGeom {
        id: ButtonId::Up,
        x: 27.50,
        y: 58.65,
        diameter: 7.8,
        style: ButtonStyle::DarkArrowUp,
        tooltip: "Up — Prev Page / Menu Up",
    },
    ButtonGeom {
        id: ButtonId::Rec,
        x: 49.50,
        y: 58.65,
        diameter: 7.8,
        style: ButtonStyle::DarkRecDot,
        tooltip: "REC — Cycle Record Mode (OFF / LIVE / STEP)",
    },
    ButtonGeom {
        id: ButtonId::Play,
        x: 60.50,
        y: 58.65,
        diameter: 7.8,
        style: ButtonStyle::DarkPlayTri,
        tooltip: "PLAY — Start / Stop Sequencer (Space)",
    },
    // `x` is FUNC 3 and `y` is FUNC 4, matching the OLED menu ("SHF+X" sound presets,
    // "SHF+Y" kits) and the keyboard map.
    ButtonGeom {
        id: ButtonId::Func3,
        x: 82.50,
        y: 58.65,
        diameter: 7.8,
        style: ButtonStyle::DarkLetter('x'),
        tooltip: "FUNC 3 (x) — Cycle Sound / Track Mix / Track Params (Shift: Sound Presets)",
    },
    ButtonGeom {
        id: ButtonId::Func4,
        x: 93.50,
        y: 58.65,
        diameter: 7.8,
        style: ButtonStyle::DarkLetter('y'),
        tooltip: "FUNC 4 (y) — Pattern Select (Shift: Track Kits)",
    },
    // Lower middle row (y = 69.65)
    ButtonGeom {
        id: ButtonId::Left,
        x: 16.50,
        y: 69.65,
        diameter: 7.8,
        style: ButtonStyle::DarkArrowLeft,
        tooltip: "Left — Prev Track / Prev Screen",
    },
    ButtonGeom {
        id: ButtonId::Down,
        x: 27.50,
        y: 69.65,
        diameter: 7.8,
        style: ButtonStyle::DarkArrowDown,
        tooltip: "Down — Next Page / Shift: Mute Track",
    },
    ButtonGeom {
        id: ButtonId::Right,
        x: 38.50,
        y: 69.65,
        diameter: 7.8,
        style: ButtonStyle::DarkArrowRight,
        tooltip: "Right — Next Track / Next Screen",
    },
    ButtonGeom {
        id: ButtonId::Shift,
        x: 49.50,
        y: 69.65,
        diameter: 7.8,
        style: ButtonStyle::LightGrayShift,
        tooltip: "SHIFT — Hold for Secondary Functions",
    },
    ButtonGeom {
        id: ButtonId::Hyper,
        x: 60.50,
        y: 69.65,
        diameter: 7.8,
        style: ButtonStyle::SlateBlueHyper,
        tooltip: "HYPER — Hold for Fine Knob Control",
    },
    ButtonGeom {
        id: ButtonId::Func5,
        x: 82.50,
        y: 69.65,
        diameter: 7.8,
        style: ButtonStyle::DarkLetter('a'),
        tooltip: "FUNC 5 (a) — Confirm / Activate / Hold to Erase",
    },
    ButtonGeom {
        id: ButtonId::Func6,
        x: 93.50,
        y: 69.65,
        diameter: 7.8,
        style: ButtonStyle::DarkLetter('b'),
        tooltip: "FUNC 6 (b) — Track Select Overlay / Confirm",
    },
];

pub const STEP_COLS_MM: [f32; 8] = [16.50, 27.50, 38.50, 49.50, 60.50, 71.50, 82.50, 93.50];
pub const STEP_ROW_Y_MM: [f32; 2] = [84.65, 99.65];
pub const STEP_LED_Y_MM: [f32; 2] = [77.85, 92.85];
pub const STEP_DIAMETER_MM: f32 = 7.8;

pub const FUNC1_LED_MM: (f32, f32) = (13.50, 31.50);
pub const FUNC2_LED_MM: (f32, f32) = (96.50, 31.50);
pub const REC_LED_MM: (f32, f32) = (49.50, 51.40);

pub fn all_step_buttons() -> [ButtonGeom; 16] {
    std::array::from_fn(|i| {
        let row = i / 8;
        let col = i % 8;
        let is_beat = i % 4 == 0;
        ButtonGeom {
            id: ButtonId::Step(i as u8),
            x: STEP_COLS_MM[col],
            y: STEP_ROW_Y_MM[row],
            diameter: STEP_DIAMETER_MM,
            style: if is_beat {
                ButtonStyle::StepBeatDash
            } else {
                ButtonStyle::StepBlank
            },
            tooltip: "Step Button — Click to toggle/play, Hold + Turn Knob to P-Lock",
        }
    })
}

pub fn step_led_pos(i: usize) -> (f32, f32) {
    let row = i / 8;
    let col = i % 8;
    (STEP_COLS_MM[col], STEP_LED_Y_MM[row])
}
