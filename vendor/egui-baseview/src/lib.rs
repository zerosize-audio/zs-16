mod renderer;
mod translate;
mod window;

pub use window::{EguiWindow, Queue};

pub use egui;
pub use renderer::GraphicsConfig;

/// egui temp-data key under which physical key events are queued, as
/// `Vec<(code, pressed, repeat)>` with W3C `KeyboardEvent.code` names. Added for zs-16.
pub const PHYSICAL_KEYS_ID: &str = "egui_baseview_physical_keys";
