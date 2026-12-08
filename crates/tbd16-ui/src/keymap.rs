//! Computer-keyboard bindings for the panel's push controls (buttons and encoder pushes).
//!
//! Keys are named by physical position using W3C `KeyboardEvent.code` names (`KeyA`, `Digit1`,
//! `ShiftLeft`, ...), so the layout stays the same on AZERTY, QWERTZ and other layouts.
//! Encoders are turned with the mouse; the keyboard only pushes.
//!
//! The bindings live in `keymap.json` in the user data folder and apply to every project.
//! A missing file means the default layout; controls absent from the file keep their defaults.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use tbd16_core::{ButtonId, EncoderId};

/// A panel control that a key can push.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Control {
    Button(ButtonOrd),
    EncoderPush(u8),
    Back,
}

/// `ButtonId` wrapped with a stable order, so controls sort the way the overlay lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ButtonOrd(u8);

impl ButtonOrd {
    pub fn new(b: ButtonId) -> Self {
        Self(match b {
            ButtonId::Step(i) => i.min(15),
            ButtonId::Shift => 16,
            ButtonId::Hyper => 17,
            ButtonId::Play => 18,
            ButtonId::Rec => 19,
            ButtonId::Func1 => 20,
            ButtonId::Func2 => 21,
            ButtonId::Func3 => 22,
            ButtonId::Func4 => 23,
            ButtonId::Func5 => 24,
            ButtonId::Func6 => 25,
            ButtonId::Up => 26,
            ButtonId::Down => 27,
            ButtonId::Left => 28,
            ButtonId::Right => 29,
        })
    }

    pub fn id(self) -> ButtonId {
        match self.0 {
            i @ 0..=15 => ButtonId::Step(i),
            16 => ButtonId::Shift,
            17 => ButtonId::Hyper,
            18 => ButtonId::Play,
            19 => ButtonId::Rec,
            20 => ButtonId::Func1,
            21 => ButtonId::Func2,
            22 => ButtonId::Func3,
            23 => ButtonId::Func4,
            24 => ButtonId::Func5,
            25 => ButtonId::Func6,
            26 => ButtonId::Up,
            27 => ButtonId::Down,
            28 => ButtonId::Left,
            _ => ButtonId::Right,
        }
    }
}

impl Control {
    pub fn button(b: ButtonId) -> Self {
        Self::Button(ButtonOrd::new(b))
    }

    pub fn encoder(e: EncoderId) -> Self {
        Self::EncoderPush(e.index() as u8)
    }

    pub fn encoder_id(index: u8) -> EncoderId {
        match index {
            0 => EncoderId::Knob1,
            1 => EncoderId::Knob2,
            2 => EncoderId::Knob3,
            _ => EncoderId::Knob4,
        }
    }

    /// Every bindable control, in display order.
    pub fn all() -> Vec<Control> {
        let mut v: Vec<Control> = (0..30).map(|i| Control::Button(ButtonOrd(i))).collect();
        v.extend((0..4).map(Control::EncoderPush));
        v.push(Control::Back);
        v
    }

    /// Stable name used in `keymap.json`.
    pub fn name(self) -> String {
        match self {
            Control::Button(b) => match b.id() {
                ButtonId::Step(i) => format!("step{}", i + 1),
                ButtonId::Shift => "shift".into(),
                ButtonId::Hyper => "hyper".into(),
                ButtonId::Play => "play".into(),
                ButtonId::Rec => "rec".into(),
                ButtonId::Func1 => "func1".into(),
                ButtonId::Func2 => "func2".into(),
                ButtonId::Func3 => "x".into(),
                ButtonId::Func4 => "y".into(),
                ButtonId::Func5 => "a".into(),
                ButtonId::Func6 => "b".into(),
                ButtonId::Up => "up".into(),
                ButtonId::Down => "down".into(),
                ButtonId::Left => "left".into(),
                ButtonId::Right => "right".into(),
            },
            Control::EncoderPush(i) => format!("encoder{}", i + 1),
            Control::Back => "back".into(),
        }
    }

    pub fn from_name(name: &str) -> Option<Control> {
        Control::all().into_iter().find(|c| c.name() == name)
    }

    /// Short label for the key overlay.
    pub fn label(self) -> String {
        match self {
            Control::Button(b) => match b.id() {
                ButtonId::Step(i) => format!("Step {}", i + 1),
                ButtonId::Shift => "SHIFT".into(),
                ButtonId::Hyper => "HYPER".into(),
                ButtonId::Play => "PLAY".into(),
                ButtonId::Rec => "REC".into(),
                ButtonId::Func1 => "FUNC 1".into(),
                ButtonId::Func2 => "FUNC 2".into(),
                ButtonId::Func3 => "x".into(),
                ButtonId::Func4 => "y".into(),
                ButtonId::Func5 => "a".into(),
                ButtonId::Func6 => "b".into(),
                ButtonId::Up => "Up".into(),
                ButtonId::Down => "Down".into(),
                ButtonId::Left => "Left".into(),
                ButtonId::Right => "Right".into(),
            },
            Control::EncoderPush(i) => format!("Knob {} push", i + 1),
            Control::Back => "Back".into(),
        }
    }
}

/// The key that opens the key overlay. It cannot be rebound.
pub const OVERLAY_KEY: &str = "F12";

/// Key-to-control bindings. One key pushes at most one control; a control may have several keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap {
    by_key: BTreeMap<String, Control>,
}

impl Default for Keymap {
    fn default() -> Self {
        let mut map = Self {
            by_key: BTreeMap::new(),
        };
        for (control, keys) in default_bindings() {
            for key in keys {
                map.by_key.insert(key.to_string(), control);
            }
        }
        map
    }
}

fn default_bindings() -> Vec<(Control, Vec<&'static str>)> {
    const TOP: [&str; 8] = [
        "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8",
    ];
    const BOTTOM: [&str; 8] = [
        "KeyQ", "KeyW", "KeyE", "KeyR", "KeyT", "KeyY", "KeyU", "KeyI",
    ];
    let mut v = Vec::new();
    for (i, key) in TOP.iter().chain(BOTTOM.iter()).enumerate() {
        v.push((Control::button(ButtonId::Step(i as u8)), vec![*key]));
    }
    for (i, key) in ["KeyA", "KeyS", "KeyD", "KeyF"].iter().enumerate() {
        v.push((Control::EncoderPush(i as u8), vec![*key]));
    }
    v.extend([
        (Control::button(ButtonId::Func3), vec!["KeyZ"]),
        (Control::button(ButtonId::Func4), vec!["KeyX"]),
        (Control::button(ButtonId::Func5), vec!["KeyC"]),
        (Control::button(ButtonId::Func6), vec!["KeyV"]),
        (Control::button(ButtonId::Shift), vec!["ShiftLeft"]),
        (Control::button(ButtonId::Hyper), vec!["AltLeft"]),
        (Control::button(ButtonId::Play), vec!["Space"]),
        (Control::button(ButtonId::Rec), vec!["KeyG"]),
        (Control::button(ButtonId::Func1), vec!["F1", "BracketLeft"]),
        (Control::button(ButtonId::Func2), vec!["F2", "BracketRight"]),
        (Control::button(ButtonId::Up), vec!["ArrowUp"]),
        (Control::button(ButtonId::Down), vec!["ArrowDown"]),
        (Control::button(ButtonId::Left), vec!["ArrowLeft"]),
        (Control::button(ButtonId::Right), vec!["ArrowRight"]),
        (Control::Back, vec!["Escape"]),
    ]);
    v
}

impl Keymap {
    /// The control `code` pushes, if any.
    pub fn control_for(&self, code: &str) -> Option<Control> {
        self.by_key.get(code).copied()
    }

    /// The keys bound to `control`, sorted.
    pub fn keys_for(&self, control: Control) -> Vec<&str> {
        self.by_key
            .iter()
            .filter(|(_, c)| **c == control)
            .map(|(k, _)| k.as_str())
            .collect()
    }

    /// Makes `code` push `control`, taking the key from whatever it pushed before.
    /// Returns `false` (and changes nothing) for the overlay key.
    pub fn bind(&mut self, code: &str, control: Control) -> bool {
        if code == OVERLAY_KEY || code.is_empty() {
            return false;
        }
        self.by_key.insert(code.to_string(), control);
        true
    }

    /// Removes every key from `control`.
    pub fn clear(&mut self, control: Control) {
        self.by_key.retain(|_, c| *c != control);
    }

    pub fn to_json(&self) -> String {
        let mut bindings = Map::new();
        for control in Control::all() {
            let keys: Vec<Value> = self
                .keys_for(control)
                .into_iter()
                .map(|k| Value::String(k.to_string()))
                .collect();
            bindings.insert(control.name(), Value::Array(keys));
        }
        let doc = json!({ "version": 1, "bindings": Value::Object(bindings) });
        serde_json::to_string_pretty(&doc).unwrap_or_default()
    }

    /// Parses `keymap.json`. Controls the file leaves out keep their default keys; an empty list
    /// leaves a control unbound. Unknown control names are an error, so typos don't go unnoticed.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let doc: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let bindings = doc
            .get("bindings")
            .and_then(Value::as_object)
            .ok_or("missing \"bindings\" object")?;
        let mut map = Keymap::default();
        for (name, keys) in bindings {
            let control =
                Control::from_name(name).ok_or_else(|| format!("unknown control \"{name}\""))?;
            let keys = keys
                .as_array()
                .ok_or_else(|| format!("\"{name}\" must be a list of key names"))?;
            map.clear(control);
            for key in keys {
                let key = key
                    .as_str()
                    .ok_or_else(|| format!("\"{name}\" must be a list of key names"))?;
                if key == OVERLAY_KEY {
                    return Err(format!("{OVERLAY_KEY} is reserved for the key overlay"));
                }
                map.bind(key, control);
            }
        }
        Ok(map)
    }

    /// `keymap.json` next to the user library folder.
    pub fn default_path() -> PathBuf {
        let root = tbd16_core::sdcard_library::SdCardLibrary::user_storage_root();
        root.parent().unwrap_or(&root).join("keymap.json")
    }

    /// Loads the keymap at `path`. A missing file gives the defaults; an unreadable or invalid
    /// one gives the defaults and a message saying why.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match Self::from_json(&text) {
                Ok(map) => (map, None),
                Err(e) => (
                    Self::default(),
                    Some(format!("{}: {e}; using the default keys", path.display())),
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Self::default(), None),
            Err(e) => (
                Self::default(),
                Some(format!("{}: {e}; using the default keys", path.display())),
            ),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, self.to_json()).map_err(|e| e.to_string())
    }
}

/// Short, readable name for a key code, for the overlay (`KeyA` → `A`, `Digit1` → `1`).
pub fn key_label(code: &str) -> String {
    if let Some(rest) = code.strip_prefix("Key") {
        return rest.to_string();
    }
    if let Some(rest) = code.strip_prefix("Digit") {
        return rest.to_string();
    }
    if let Some(rest) = code.strip_prefix("Numpad") {
        return format!("Num {rest}");
    }
    let mac = cfg!(target_os = "macos");
    let named = match code {
        "ShiftLeft" => "LShf",
        "ShiftRight" => "RShf",
        "AltLeft" if mac => "LOpt",
        "AltRight" if mac => "ROpt",
        "AltLeft" => "LAlt",
        "AltRight" => "RAlt",
        "ControlLeft" => "LCtl",
        "ControlRight" => "RCtl",
        "MetaLeft" if mac => "LCmd",
        "MetaRight" if mac => "RCmd",
        "MetaLeft" => "LWin",
        "MetaRight" => "RWin",
        "ArrowUp" => "Up",
        "ArrowDown" => "Dn",
        "ArrowLeft" => "Lt",
        "ArrowRight" => "Rt",
        "Space" => "Spc",
        "Enter" => "Ent",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Semicolon" => ";",
        "Quote" => "'",
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        "Backslash" => "\\",
        "Backquote" => "`",
        "Minus" => "-",
        "Equal" => "=",
        "Escape" => "Esc",
        "Backspace" => "Bksp",
        other => other,
    };
    named.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_control_has_a_unique_name_and_label() {
        let all = Control::all();
        assert_eq!(all.len(), 35);
        let names: std::collections::HashSet<_> = all.iter().map(|c| c.name()).collect();
        let labels: std::collections::HashSet<_> = all.iter().map(|c| c.label()).collect();
        assert_eq!(names.len(), all.len());
        assert_eq!(labels.len(), all.len());
        assert_eq!(Control::button(ButtonId::Func3).label(), "x");
        assert_eq!(Control::button(ButtonId::Step(15)).name(), "step16");
        for (i, e) in [
            EncoderId::Knob1,
            EncoderId::Knob2,
            EncoderId::Knob3,
            EncoderId::Knob4,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(Control::encoder(e), Control::EncoderPush(i as u8));
            assert_eq!(Control::encoder_id(i as u8), e);
            assert_eq!(Control::encoder(e).label(), format!("Knob {} push", i + 1));
        }
        assert_eq!(Control::Back.label(), "Back");
    }

    #[test]
    fn key_labels_are_short() {
        assert_eq!(key_label("KeyQ"), "Q");
        assert_eq!(key_label("Digit7"), "7");
        assert_eq!(key_label("Numpad4"), "Num 4");
        assert_eq!(key_label("ShiftLeft"), "LShf");
        assert_eq!(key_label("ArrowDown"), "Dn");
        assert_eq!(key_label("Backslash"), "\\");
        assert_eq!(key_label("F5"), "F5");
        let alt = if cfg!(target_os = "macos") {
            "LOpt"
        } else {
            "LAlt"
        };
        assert_eq!(key_label("AltLeft"), alt);
        let meta = if cfg!(target_os = "macos") {
            "RCmd"
        } else {
            "RWin"
        };
        assert_eq!(key_label("MetaRight"), meta);
        for code in [
            "ShiftRight",
            "AltRight",
            "ControlLeft",
            "ControlRight",
            "MetaLeft",
            "ArrowUp",
            "ArrowLeft",
            "ArrowRight",
            "Space",
            "Enter",
            "BracketLeft",
            "BracketRight",
            "Semicolon",
            "Quote",
            "Comma",
            "Period",
            "Slash",
            "Backquote",
            "Minus",
            "Equal",
            "Escape",
            "Backspace",
        ] {
            let label = key_label(code);
            assert!(!label.is_empty() && label.len() <= 4, "{code} -> {label}");
        }
    }

    #[test]
    fn a_saved_keymap_loads_back() {
        let dir = std::env::temp_dir().join(format!("zs16-keymap-{}", std::process::id()));
        let path = dir.join("nested/keymap.json");
        let mut map = Keymap::default();
        map.clear(Control::button(ButtonId::Play));
        map.bind("KeyP", Control::button(ButtonId::Play));
        map.save(&path).unwrap();
        let (loaded, warning) = Keymap::load(&path);
        assert!(warning.is_none(), "{warning:?}");
        assert_eq!(
            loaded.keys_for(Control::button(ButtonId::Play)),
            vec!["KeyP"]
        );
        assert_eq!(loaded.to_json(), map.to_json());
        let _ = std::fs::remove_dir_all(&dir);
        assert!(Keymap::default_path().ends_with("keymap.json"));
    }

    #[test]
    fn malformed_bindings_are_explained() {
        let err = Keymap::from_json(r#"{"bindings":{"play":"KeyP"}}"#).unwrap_err();
        assert!(err.contains("list of key names"), "{err}");
        let err = Keymap::from_json(r#"{"bindings":{"play":[1]}}"#).unwrap_err();
        assert!(err.contains("list of key names"), "{err}");
        let err = Keymap::from_json(r#"{"bindings":{"plya":[]}}"#).unwrap_err();
        assert!(err.contains("unknown control"), "{err}");
        assert!(Keymap::from_json(r#"{"version":1}"#).is_err());
    }

    #[test]
    fn defaults_cover_every_step_and_have_unique_keys() {
        let map = Keymap::default();
        for i in 0..16u8 {
            assert_eq!(
                map.keys_for(Control::button(ButtonId::Step(i))).len(),
                1,
                "step {i}"
            );
        }
        assert_eq!(
            map.control_for("KeyQ"),
            Some(Control::button(ButtonId::Step(8)))
        );
        assert_eq!(map.control_for("KeyA"), Some(Control::EncoderPush(0)));
        assert_eq!(
            map.control_for("ShiftLeft"),
            Some(Control::button(ButtonId::Shift))
        );
        assert_eq!(map.control_for("Escape"), Some(Control::Back));
        assert_eq!(
            map.keys_for(Control::button(ButtonId::Func1)),
            vec!["BracketLeft", "F1"]
        );
        assert_eq!(map.control_for(OVERLAY_KEY), None);
    }

    #[test]
    fn control_names_round_trip() {
        let all = Control::all();
        assert_eq!(all.len(), 35);
        for c in all {
            assert_eq!(Control::from_name(&c.name()), Some(c));
            if let Control::Button(b) = c {
                assert_eq!(ButtonOrd::new(b.id()), b);
            }
        }
    }

    #[test]
    fn json_round_trip_and_partial_files() {
        let mut map = Keymap::default();
        map.clear(Control::button(ButtonId::Rec));
        map.bind("KeyP", Control::button(ButtonId::Rec));
        map.bind("KeyA", Control::Back);
        let back = Keymap::from_json(&map.to_json()).unwrap();
        assert_eq!(back, map);

        let partial = Keymap::from_json(r#"{"bindings":{"play":["Enter"],"rec":[]}}"#).unwrap();
        assert_eq!(
            partial.control_for("Enter"),
            Some(Control::button(ButtonId::Play))
        );
        assert_eq!(partial.control_for("Space"), None);
        assert!(partial.keys_for(Control::button(ButtonId::Rec)).is_empty());
        assert_eq!(
            partial.control_for("Digit1"),
            Some(Control::button(ButtonId::Step(0)))
        );
    }

    #[test]
    fn bad_files_are_rejected() {
        assert!(Keymap::from_json("not json").is_err());
        assert!(Keymap::from_json(r#"{"bindings":{"plya":["KeyP"]}}"#).is_err());
        assert!(Keymap::from_json(r#"{"bindings":{"play":"KeyP"}}"#).is_err());
        assert!(Keymap::from_json(r#"{"bindings":{"play":["F12"]}}"#).is_err());
    }

    #[test]
    fn load_falls_back_to_defaults() {
        let dir = std::env::temp_dir().join(format!("zs16_keymap_test_{}", std::process::id()));
        let path = dir.join("keymap.json");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(Keymap::load(&path), (Keymap::default(), None));

        let mut map = Keymap::default();
        map.bind("KeyP", Control::button(ButtonId::Play));
        map.save(&path).unwrap();
        assert_eq!(Keymap::load(&path), (map, None));

        std::fs::write(&path, "{").unwrap();
        let (fallback, err) = Keymap::load(&path);
        assert_eq!(fallback, Keymap::default());
        assert!(err.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn overlay_key_cannot_be_bound() {
        let mut map = Keymap::default();
        assert!(!map.bind(OVERLAY_KEY, Control::Back));
        assert_eq!(map.control_for(OVERLAY_KEY), None);
    }
}
