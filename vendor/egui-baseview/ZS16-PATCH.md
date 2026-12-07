# Local patch

This is egui-baseview at commit `ec70c3fe6b2f070dcacbc22924431edbe24bd1c0`
(https://github.com/BillyDM/egui-baseview, MIT licence, see `LICENSE`), the revision
nih-plug's `nih_plug_egui` uses. The workspace `Cargo.toml` swaps it in with `[patch]`.

One change: `src/window.rs` queues every keyboard event's physical key (the W3C
`KeyboardEvent.code` name, such as `KeyA`), its state and its repeat flag in egui's temp data
under `PHYSICAL_KEYS_ID` (`src/lib.rs`). Upstream passes `physical_key: None` to egui and gives
no way to see modifier keys on their own, which the ZS-16 key map needs.

The `examples/` folder and screenshot are left out.
