//! The F12 key overlay: shows which key pushes each control and lets the user rebind them.
//!
//! Click a control (the screen stands for Back), then press one or more keys to bind them; the
//! first key replaces the control's old keys. Backspace unbinds the selected control; with
//! nothing selected, Backspace twice resets every key. Escape or a click elsewhere finishes,
//! F12 closes the overlay. Every change is saved to `keymap.json` straight away.

use tbd16_core::{OledFramebuffer, OLED_W};

use crate::geometry::{all_step_buttons, AUX_BUTTONS_MM, ENCODERS_MM};
use crate::keymap::{key_label, Control, Keymap, OVERLAY_KEY};
use crate::renderer::KeyBadge;

/// What a key press did while the overlay is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayOutcome {
    /// Nothing to persist.
    Unchanged,
    /// The keymap changed and should be saved.
    KeymapChanged,
    /// The user closed the overlay.
    Close,
}

#[derive(Debug, Default, Clone)]
pub struct KeyOverlay {
    pub selected: Option<Control>,
    /// The next key replaces the selected control's keys instead of adding to them.
    replace_next: bool,
    confirm_reset: bool,
    pub message: Option<String>,
}

impl KeyOverlay {
    pub fn new(message: Option<String>) -> Self {
        Self {
            message,
            ..Self::default()
        }
    }

    pub fn select(&mut self, control: Option<Control>) {
        self.selected = control;
        self.replace_next = true;
        self.confirm_reset = false;
        self.message = None;
    }

    pub fn on_key_down(&mut self, keymap: &mut Keymap, code: &str) -> OverlayOutcome {
        if code == OVERLAY_KEY {
            return OverlayOutcome::Close;
        }
        let is_backspace = code == "Backspace" || code == "Delete";
        match self.selected {
            Some(control) => {
                if code == "Escape" && control != Control::Back {
                    self.select(None);
                    return OverlayOutcome::Unchanged;
                }
                if is_backspace {
                    keymap.clear(control);
                    self.select(None);
                    self.message = Some(format!("{} unbound", control.label()));
                    return OverlayOutcome::KeymapChanged;
                }
                let previous = keymap.control_for(code);
                if self.replace_next {
                    keymap.clear(control);
                    self.replace_next = false;
                }
                keymap.bind(code, control);
                self.message = match previous {
                    Some(p) if p != control => {
                        Some(format!("{} taken from {}", key_label(code), p.label()))
                    }
                    _ => None,
                };
                OverlayOutcome::KeymapChanged
            }
            None => {
                if code == "Escape" {
                    return OverlayOutcome::Close;
                }
                if is_backspace {
                    if self.confirm_reset {
                        *keymap = Keymap::default();
                        self.confirm_reset = false;
                        self.message = Some("Default keys restored".into());
                        return OverlayOutcome::KeymapChanged;
                    }
                    self.confirm_reset = true;
                    return OverlayOutcome::Unchanged;
                }
                self.confirm_reset = false;
                self.message = Some(match keymap.control_for(code) {
                    Some(c) => format!("{} = {}", key_label(code), c.label()),
                    None => format!("{} is not bound", key_label(code)),
                });
                OverlayOutcome::Unchanged
            }
        }
    }

    /// Help text for the OLED.
    pub fn oled(&self, keymap: &Keymap) -> OledFramebuffer {
        let mut fb = OledFramebuffer::default();
        fb.fill_rect(0, 0, OLED_W as i32, 9, true);
        fb.draw_text(1, 1, "KEY MAP   F12: close", false);
        let mut lines: Vec<String> = Vec::new();
        match self.selected {
            Some(control) => {
                lines.push(control.label());
                lines.push(format!("Keys: {}", keys_text(keymap, control)));
                lines.push("Press key(s) to bind".into());
                lines.push("Bksp: unbind".into());
                lines.push(if control == Control::Back {
                    "Click away: done".into()
                } else {
                    "Esc / click: done".into()
                });
            }
            None => {
                lines.push("Click a control,".into());
                lines.push("then press its key.".into());
                lines.push(format!("Screen=Back: {}", keys_text(keymap, Control::Back)));
                lines.push(if self.confirm_reset {
                    "Bksp again: RESET".into()
                } else {
                    "Bksp x2: reset all".into()
                });
                lines.push("Esc: close".into());
            }
        }
        if let Some(m) = &self.message {
            lines.truncate(5);
            lines.push(m.clone());
        }
        for (i, line) in lines.iter().enumerate() {
            let clipped: String = line.chars().take(21).collect();
            fb.draw_text(1, 12 + i as i32 * 9, &clipped, true);
        }
        fb
    }

    /// One badge per panel control, showing its keys.
    pub fn badges(&self, keymap: &Keymap) -> Vec<KeyBadge> {
        let mut badges = Vec::new();
        for b in AUX_BUTTONS_MM.iter().chain(all_step_buttons().iter()) {
            let control = Control::button(b.id);
            badges.push(KeyBadge {
                x_mm: b.x,
                y_mm: b.y,
                text: keys_text(keymap, control),
                selected: self.selected == Some(control),
            });
        }
        for (i, e) in ENCODERS_MM.iter().enumerate() {
            let control = Control::EncoderPush(i as u8);
            badges.push(KeyBadge {
                x_mm: e.x,
                y_mm: e.y,
                text: keys_text(keymap, control),
                selected: self.selected == Some(control),
            });
        }
        badges
    }
}

fn keys_text(keymap: &Keymap, control: Control) -> String {
    let keys = keymap.keys_for(control);
    if keys.is_empty() {
        return "-".into();
    }
    keys.iter()
        .map(|k| key_label(k))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The overlay's control under a click, if any: buttons, encoders, or the screen for Back.
pub fn control_at(x_mm: f32, y_mm: f32) -> Option<Control> {
    use crate::geometry::{OLED_BODY_H_MM, OLED_BODY_W_MM, OLED_CX_MM, OLED_CY_MM};
    if let Some(i) = crate::hit_test_encoder(x_mm, y_mm) {
        return Some(Control::EncoderPush(i as u8));
    }
    if let Some(b) = crate::hit_test_button(x_mm, y_mm) {
        return Some(Control::button(b));
    }
    if (x_mm - OLED_CX_MM).abs() <= OLED_BODY_W_MM * 0.5
        && (y_mm - OLED_CY_MM).abs() <= OLED_BODY_H_MM * 0.5
    {
        return Some(Control::Back);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use tbd16_core::ButtonId;

    #[test]
    fn first_key_replaces_then_further_keys_add() {
        let mut map = Keymap::default();
        let mut ov = KeyOverlay::new(None);
        let play = Control::button(ButtonId::Play);
        ov.select(Some(play));
        assert_eq!(
            ov.on_key_down(&mut map, "KeyP"),
            OverlayOutcome::KeymapChanged
        );
        assert_eq!(
            ov.on_key_down(&mut map, "Enter"),
            OverlayOutcome::KeymapChanged
        );
        assert_eq!(map.keys_for(play), vec!["Enter", "KeyP"]);
        assert_eq!(map.control_for("Space"), None);
    }

    #[test]
    fn taking_a_key_from_another_control_says_so() {
        let mut map = Keymap::default();
        let mut ov = KeyOverlay::new(None);
        ov.select(Some(Control::button(ButtonId::Rec)));
        ov.on_key_down(&mut map, "Space");
        assert_eq!(
            map.control_for("Space"),
            Some(Control::button(ButtonId::Rec))
        );
        assert!(map.keys_for(Control::button(ButtonId::Play)).is_empty());
        assert_eq!(ov.message.as_deref(), Some("Spc taken from PLAY"));
    }

    #[test]
    fn escape_finishes_unless_rebinding_back() {
        let mut map = Keymap::default();
        let mut ov = KeyOverlay::new(None);
        ov.select(Some(Control::button(ButtonId::Rec)));
        assert_eq!(
            ov.on_key_down(&mut map, "Escape"),
            OverlayOutcome::Unchanged
        );
        assert_eq!(ov.selected, None);
        assert_eq!(ov.on_key_down(&mut map, "Escape"), OverlayOutcome::Close);

        ov.select(Some(Control::Back));
        ov.on_key_down(&mut map, "Backquote");
        ov.on_key_down(&mut map, "Escape");
        assert_eq!(map.keys_for(Control::Back), vec!["Backquote", "Escape"]);
    }

    #[test]
    fn backspace_unbinds_or_resets_after_confirming() {
        let mut map = Keymap::default();
        let mut ov = KeyOverlay::new(None);
        ov.select(Some(Control::button(ButtonId::Step(0))));
        ov.on_key_down(&mut map, "Backspace");
        assert!(map.keys_for(Control::button(ButtonId::Step(0))).is_empty());
        assert_eq!(
            ov.on_key_down(&mut map, "Backspace"),
            OverlayOutcome::Unchanged
        );
        assert_ne!(map, Keymap::default());
        assert_eq!(
            ov.on_key_down(&mut map, "Backspace"),
            OverlayOutcome::KeymapChanged
        );
        assert_eq!(map, Keymap::default());
    }

    #[test]
    fn overlay_key_closes_and_never_binds() {
        let mut map = Keymap::default();
        let mut ov = KeyOverlay::new(None);
        ov.select(Some(Control::button(ButtonId::Rec)));
        assert_eq!(ov.on_key_down(&mut map, OVERLAY_KEY), OverlayOutcome::Close);
        assert_eq!(map, Keymap::default());
    }

    #[test]
    fn every_panel_control_gets_a_badge() {
        let ov = KeyOverlay::new(None);
        let badges = ov.badges(&Keymap::default());
        assert_eq!(badges.len(), 34);
        assert!(badges.iter().all(|b| b.text != "-"));
        assert!(badges.iter().any(|b| b.text == "[ F1"));
    }

    #[test]
    fn clicks_select_controls_and_the_screen_means_back() {
        let enc = ENCODERS_MM[2];
        assert_eq!(control_at(enc.x, enc.y), Some(Control::EncoderPush(2)));
        let step = all_step_buttons()[9];
        assert_eq!(
            control_at(step.x, step.y),
            Some(Control::button(ButtonId::Step(9)))
        );
        use crate::geometry::{OLED_CX_MM, OLED_CY_MM};
        assert_eq!(control_at(OLED_CX_MM, OLED_CY_MM), Some(Control::Back));
        assert_eq!(control_at(1.0, 1.0), None);
    }
}
