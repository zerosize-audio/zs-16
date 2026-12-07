//! High-DPI procedural renderer for the 110 x 110 mm TBD-16-compatible front panel:
//! - Cool steel-gray bead-blasted anodized aluminum 110x110 mm faceplate
//! - 4 bright brushed stainless-steel hex-socket corner screws
//! - 4 tall knurled matte-black cylindrical encoders with soft downward studio shadows
//! - 30 tactile push-buttons (matte black, light-gray SHIFT, cerulean-blue HYPER, crisp x/y/a/b, D-pad, REC/PLAY, beat dashes)
//! - 19 frosted translucent LED lenses (mint-green step LEDs, lavender status LED)
//! - Glossy jet-black recessed 128x64 monochrome OLED glass
//!
//! `FastHardwareCanvas` serves both the live editors and headless PNG export
//! (`crate::render_panel_png`).

use std::collections::HashSet;
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder,
    Pixmap, Point, RadialGradient, Rect, SpreadMode, Stroke, Transform,
};

use tbd16_core::font::{glyph_5x7, CHAR_ADVANCE};
use tbd16_core::{ButtonId, HardwareLeds, OledFramebuffer, OLED_H, OLED_W};

use crate::geometry::{
    all_step_buttons, step_led_pos, ButtonGeom, ButtonStyle, EncoderGeom, AUX_BUTTONS_MM,
    ENCODERS_MM, FUNC1_LED_MM, FUNC2_LED_MM, OLED_BODY_H_MM, OLED_BODY_W_MM, OLED_CX_MM,
    OLED_CY_MM, OLED_VIEW_H_MM, OLED_VIEW_W_MM, PANEL_CORNER_MM, PANEL_W_MM, REC_LED_MM, SCREWS_MM,
};

/// Minimal crisp 1px perimeter margin so the steel-gray aluminum fills the plugin window cleanly
pub const FRAME_MARGIN_RATIO: f32 = 0.008;

#[derive(Debug, Clone, Copy)]
pub struct PanelTransform {
    pub canvas_px: u32,
    pub origin_px: f32,
    pub panel_px: f32,
    pub px_per_mm: f32,
}

impl PanelTransform {
    pub fn new(canvas_px: u32) -> Self {
        let s = canvas_px as f32;
        let margin = (s * FRAME_MARGIN_RATIO).round();
        let panel_px = s - margin * 2.0;
        Self {
            canvas_px,
            origin_px: margin,
            panel_px,
            px_per_mm: panel_px / PANEL_W_MM,
        }
    }

    #[inline]
    pub fn mm_x(&self, x_mm: f32) -> f32 {
        self.origin_px + x_mm * self.px_per_mm
    }

    #[inline]
    pub fn mm_y(&self, y_mm: f32) -> f32 {
        self.origin_px + y_mm * self.px_per_mm
    }

    #[inline]
    pub fn mm(&self, v_mm: f32) -> f32 {
        v_mm * self.px_per_mm
    }
}

/// Everything about the panel that changes from frame to frame.
pub struct PanelFrame<'a> {
    pub oled: &'a OledFramebuffer,
    pub leds: &'a HardwareLeds,
    pub encoder_angles: &'a [f32; 4],
    pub pressed_buttons: &'a HashSet<ButtonId>,
    pub hovered_button: Option<ButtonId>,
    pub hovered_encoder: Option<usize>,
    pub pressed_encoder: Option<usize>,
    /// Key labels drawn over the controls while the key overlay is open (empty otherwise).
    pub key_badges: &'a [KeyBadge],
}

/// A key label pinned to a control, centred at `(x_mm, y_mm)`.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyBadge {
    pub x_mm: f32,
    pub y_mm: f32,
    pub text: String,
    /// The control being rebound.
    pub selected: bool,
}

/// Panel compositor. The chassis (plate, screws, bezel, LED wells) is baked once; each frame
/// copies it and draws the OLED, LEDs, buttons and encoders on top.
pub struct FastHardwareCanvas {
    pub xf: PanelTransform,
    static_base: Pixmap,
    pub frame: Pixmap,
}

impl FastHardwareCanvas {
    pub fn new(canvas_px: u32) -> Self {
        let xf = PanelTransform::new(canvas_px);
        let static_base = bake_chassis_plate(xf);
        let frame = static_base.clone();
        Self {
            xf,
            static_base,
            frame,
        }
    }

    pub fn composite(&mut self, f: &PanelFrame) {
        self.frame
            .data_mut()
            .copy_from_slice(self.static_base.data());

        draw_oled_pixels(&mut self.frame, self.xf, f.oled);

        let leds = f.leds;
        draw_led(
            &mut self.frame,
            self.xf,
            FUNC1_LED_MM.0,
            FUNC1_LED_MM.1,
            leds.func1_rgb,
        );
        draw_led(
            &mut self.frame,
            self.xf,
            FUNC2_LED_MM.0,
            FUNC2_LED_MM.1,
            leds.func2_rgb,
        );
        draw_led(
            &mut self.frame,
            self.xf,
            REC_LED_MM.0,
            REC_LED_MM.1,
            leds.rec_led_rgb,
        );
        for (i, rgb) in leds.step_rgb.iter().enumerate() {
            let (lx, ly) = step_led_pos(i);
            draw_led(&mut self.frame, self.xf, lx, ly, *rgb);
        }

        for btn in AUX_BUTTONS_MM.iter().chain(all_step_buttons().iter()) {
            let pressed = f.pressed_buttons.contains(&btn.id);
            let hovered = f.hovered_button == Some(btn.id);
            draw_button(&mut self.frame, self.xf, *btn, pressed, hovered);
        }

        for (ei, enc) in ENCODERS_MM.iter().enumerate() {
            draw_knurled_encoder(
                &mut self.frame,
                self.xf,
                *enc,
                f.encoder_angles[ei],
                f.hovered_encoder == Some(ei),
                f.pressed_encoder == Some(ei),
            );
        }

        if !f.key_badges.is_empty() {
            draw_key_badges(&mut self.frame, self.xf, f.key_badges);
        }
    }

    /// Premultiplied RGBA8, the layout CGImage's `kCGImageAlphaPremultipliedLast` expects.
    pub fn premultiplied_rgba(&self) -> &[u8] {
        self.frame.data()
    }

    /// Straight-alpha RGBA8, for egui textures and PNG export.
    pub fn unpremultiplied_rgba(&self) -> Vec<u8> {
        self.frame
            .pixels()
            .iter()
            .flat_map(|p| {
                let c = p.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect()
    }

    pub fn save_png(&self, path: &std::path::Path) -> Result<(), String> {
        let img = image::RgbaImage::from_raw(
            self.xf.canvas_px,
            self.xf.canvas_px,
            self.unpremultiplied_rgba(),
        )
        .ok_or_else(|| "Failed to construct RGBA image".to_string())?;
        img.save(path)
            .map_err(|e| format!("Failed to save PNG: {e}"))
    }
}

fn bake_chassis_plate(xf: PanelTransform) -> Pixmap {
    let mut pm = Pixmap::new(xf.canvas_px, xf.canvas_px).expect("valid pixmap size");
    let s = xf.canvas_px as f32;

    // Clean dark neutral studio backdrop around the steel-gray aluminum block
    if let Some(bg_grad) = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(0.0, s),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(34, 37, 40, 255)),
            GradientStop::new(1.0, Color::from_rgba8(22, 24, 27, 255)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let p = Paint {
            shader: bg_grad,
            ..Paint::default()
        };
        if let Some(r) = Rect::from_xywh(0.0, 0.0, s, s) {
            pm.fill_rect(r, &p, Transform::identity(), None);
        }
    }

    // Soft studio drop shadow cast by the aluminum faceplate
    let px = xf.origin_px;
    let py = xf.origin_px;
    let pw = xf.panel_px;
    let pr = xf.mm(PANEL_CORNER_MM * 0.65);
    for step in 0..12 {
        let t = step as f32 / 11.0;
        let spread = (1.0 - t) * xf.mm(2.8);
        let oy = xf.mm(0.8) + (1.0 - t) * xf.mm(2.2);
        let alpha = (5.0 + t * 20.0) as u8;
        let mut paint = Paint::default();
        paint.set_color_rgba8(0, 0, 0, alpha);
        paint.anti_alias = true;
        if let Some(path) = rounded_rect_path(
            px - spread * 0.35,
            py - spread * 0.2 + oy,
            pw + spread * 0.7,
            pw + spread * 0.7,
            pr + spread * 0.2,
        ) {
            pm.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    // Cool bright silver-steel bead-blasted anodized aluminum faceplate matching the original TBD-16 photo
    if let Some(panel_path) = rounded_rect_path(px, py, pw, pw, pr) {
        if let Some(grad) = LinearGradient::new(
            Point::from_xy(px, py),
            Point::from_xy(px + pw * 0.82, py + pw * 0.95),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(158, 166, 170, 255)), // bright cool silver-steel top-left
                GradientStop::new(0.46, Color::from_rgba8(147, 155, 159, 255)), // mid anodized bead-blasted aluminum
                GradientStop::new(1.0, Color::from_rgba8(134, 142, 146, 255)), // soft studio falloff bottom-right
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let paint = Paint {
                shader: grad,
                anti_alias: true,
                ..Paint::default()
            };
            pm.fill_path(
                &panel_path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }

        // Procedurally generated multi-scale glass-bead-blasted anodized aluminum texture
        // (matched mathematically to the original hardware photo's micro-dimple grain & metallic sparkle)
        apply_beadblast_grain(&mut pm, px as u32, py as u32, pw as u32, pw as u32);

        // Crisp precision machined aluminum edge chamfer
        let rim_stroke = Stroke {
            width: (xf.px_per_mm * 0.22).max(1.1),
            ..Stroke::default()
        };
        let mut border = Paint::default();
        border.set_color_rgba8(68, 74, 79, 215);
        border.anti_alias = true;
        pm.stroke_path(
            &panel_path,
            &border,
            &rim_stroke,
            Transform::identity(),
            None,
        );

        // Fine specular highlight along top & left milled edges
        let mut hi_pb = PathBuilder::new();
        hi_pb.move_to(px + xf.mm(0.5), py + pw - xf.mm(0.9));
        hi_pb.line_to(px + xf.mm(0.5), py + xf.mm(0.45));
        hi_pb.line_to(px + pw - xf.mm(0.8), py + xf.mm(0.45));
        if let Some(hi_path) = hi_pb.finish() {
            let mut hi = Paint::default();
            hi.set_color_rgba8(208, 215, 220, 170);
            let st = Stroke {
                width: (xf.px_per_mm * 0.18).max(1.0),
                ..Stroke::default()
            };
            pm.stroke_path(&hi_path, &hi, &st, Transform::identity(), None);
        }
    }

    for &(sx, sy) in SCREWS_MM.iter() {
        draw_corner_screw(&mut pm, xf, sx, sy);
    }

    // Recessed glossy-black OLED display cutout
    draw_oled_bezel(&mut pm, xf);

    // Subtle milled pockets for all 30 buttons
    for btn in AUX_BUTTONS_MM.iter() {
        draw_button_pocket(&mut pm, xf, btn.x, btn.y, btn.diameter);
    }
    for btn in all_step_buttons().iter() {
        draw_button_pocket(&mut pm, xf, btn.x, btn.y, btn.diameter);
    }

    // Subtle recessed rims for all 19 frosted LED lenses
    draw_led_well(&mut pm, xf, FUNC1_LED_MM.0, FUNC1_LED_MM.1);
    draw_led_well(&mut pm, xf, FUNC2_LED_MM.0, FUNC2_LED_MM.1);
    draw_led_well(&mut pm, xf, REC_LED_MM.0, REC_LED_MM.1);
    for i in 0..16 {
        let (lx, ly) = step_led_pos(i);
        draw_led_well(&mut pm, xf, lx, ly);
    }

    pm
}

#[inline]
fn hash2d_f32(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        ^ seed.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    // Uniform in [-1.0, +1.0]
    ((h as f32) * (1.0 / 2_147_483_648.0)) - 1.0
}

#[inline]
fn smooth_value_noise(fx: f32, fy: f32, seed: u32) -> f32 {
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let ux = tx * tx * (3.0 - 2.0 * tx);
    let uy = ty * ty * (3.0 - 2.0 * ty);
    let a = hash2d_f32(x0, y0, seed);
    let b = hash2d_f32(x0 + 1, y0, seed);
    let c = hash2d_f32(x0, y0 + 1, seed);
    let d = hash2d_f32(x0 + 1, y0 + 1, seed);
    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uy
}

/// Procedurally synthesizes the exact glass-bead-blasted anodized aluminum texture from the
/// original TBD-16 studio photo: multi-scale metallic mottle + top-left micro-dimple relief +
/// crisp specular silver bead-blast pinprick sparkle (zero copied background bitmap).
fn apply_beadblast_grain(pm: &mut Pixmap, x0: u32, y0: u32, w: u32, h: u32) {
    let pw = pm.width();
    let ph = pm.height();
    let data = pm.data_mut();
    let x1 = (x0 + w).min(pw);
    let y1 = (y0 + h).min(ph);
    // Scale noise coordinates to physical panel space so grain size stays physically consistent
    let scale = (w.max(1) as f32) / 900.0;

    for y in y0..y1 {
        let fy = (y - y0) as f32 / scale;
        let iy = y as i32;
        for x in x0..x1 {
            let fx = (x - x0) as f32 / scale;
            let ix = x as i32;

            // 1. Subtle low-frequency anodized sheen cloud (~16px & ~5.5px)
            let mottle = smooth_value_noise(fx * 0.062, fy * 0.062, 11) * 2.8
                + smooth_value_noise(fx * 0.18, fy * 0.18, 29) * 2.4;

            // 2. Micro-bead dimple relief (top-left light catching microscopic glass-bead craters)
            let g0 = hash2d_f32(ix, iy, 101);
            let g_br = hash2d_f32(ix + 1, iy + 1, 101);
            let g2 = hash2d_f32(ix, iy, 211);
            let dimple = (g0 * 0.72 - g_br * 0.34 + g2 * 0.42) * 8.6;

            // 3. Authentic anodized aluminum specular micro-glints & dark micro-pits
            let sparkle_u = hash2d_f32(ix, iy, 307);
            let glint = if sparkle_u > 0.87 {
                // Bright silver specular facet
                let t = (sparkle_u - 0.87) / 0.13;
                7.0 + t * 14.5
            } else if sparkle_u < -0.88 {
                // Tiny recessed dark bead-blast pit
                let t = (-0.88 - sparkle_u) / 0.12;
                -(6.5 + t * 11.5)
            } else {
                0.0
            };

            // Slight cool-silver chromatic micro-shift matching metallic reflection
            let delta = mottle + dimple + glint;
            let dr = delta.round() as i32;
            let dg = (delta + g2 * 0.6).round() as i32;
            let db = (delta + g2 * 1.0).round() as i32;

            let idx = ((y * pw + x) * 4) as usize;
            data[idx] = (data[idx] as i32 + dr).clamp(0, 255) as u8;
            data[idx + 1] = (data[idx + 1] as i32 + dg).clamp(0, 255) as u8;
            data[idx + 2] = (data[idx + 2] as i32 + db).clamp(0, 255) as u8;
        }
    }
}

/// Blits one of the 4 real alpha-masked Torx stainless-steel screws extracted from the original photo
/// Countersunk stainless hex-socket screw, drawn procedurally: a dark countersink ring,
/// a top-left-lit domed head, and a shaded hex socket.
fn draw_corner_screw(pm: &mut Pixmap, xf: PanelTransform, cx_mm: f32, cy_mm: f32) {
    let (cx, cy) = (xf.mm_x(cx_mm), xf.mm_y(cy_mm));
    let fill_radial = |pm: &mut Pixmap, r: f32, focus: (f32, f32), stops: Vec<GradientStop>| {
        let (Some(path), Some(shader)) = (
            circle_path(cx, cy, r),
            RadialGradient::new(
                Point::from_xy(cx + focus.0 * r, cy + focus.1 * r),
                Point::from_xy(cx, cy),
                r,
                stops,
                SpreadMode::Pad,
                Transform::identity(),
            ),
        ) else {
            return;
        };
        let p = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
    };

    // Countersink: darker toward the lower-right, where the light doesn't reach.
    fill_radial(
        pm,
        xf.mm(3.55),
        (-0.15, -0.15),
        vec![
            GradientStop::new(0.80, Color::from_rgba8(70, 76, 82, 255)),
            GradientStop::new(1.0, Color::from_rgba8(120, 128, 134, 255)),
        ],
    );
    // Domed head.
    fill_radial(
        pm,
        xf.mm(3.05),
        (-0.35, -0.4),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(238, 241, 243, 255)),
            GradientStop::new(0.55, Color::from_rgba8(184, 190, 195, 255)),
            GradientStop::new(1.0, Color::from_rgba8(112, 119, 125, 255)),
        ],
    );

    // Hex socket, lit from the bottom-right edge so it reads as a recess.
    let r = xf.mm(1.05);
    let mut pb = PathBuilder::new();
    for i in 0..6 {
        let a = std::f32::consts::FRAC_PI_3 * i as f32 + std::f32::consts::FRAC_PI_6;
        let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.close();
    if let (Some(hex), Some(shader)) = (
        pb.finish(),
        LinearGradient::new(
            Point::from_xy(cx - r, cy - r),
            Point::from_xy(cx + r, cy + r),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(28, 31, 34, 255)),
                GradientStop::new(1.0, Color::from_rgba8(96, 102, 108, 255)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ),
    ) {
        let p = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        pm.fill_path(&hex, &p, FillRule::Winding, Transform::identity(), None);
    }
}

fn draw_oled_bezel(pm: &mut Pixmap, xf: PanelTransform) {
    let bx = xf.mm_x(OLED_CX_MM - OLED_BODY_W_MM * 0.5);
    let by = xf.mm_y(OLED_CY_MM - OLED_BODY_H_MM * 0.5);
    let bw = xf.mm(OLED_BODY_W_MM);
    let bh = xf.mm(OLED_BODY_H_MM);
    let br = xf.mm(0.85);

    // Machined aluminum recessed cutout lip
    if let Some(lip_grad) = LinearGradient::new(
        Point::from_xy(bx, by),
        Point::from_xy(bx, by + bh),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(52, 57, 62, 255)),
            GradientStop::new(0.5, Color::from_rgba8(78, 84, 90, 240)),
            GradientStop::new(1.0, Color::from_rgba8(168, 176, 182, 235)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let p = Paint {
            shader: lip_grad,
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(path) = rounded_rect_path(
            bx - xf.mm(0.6),
            by - xf.mm(0.6),
            bw + xf.mm(1.2),
            bh + xf.mm(1.2),
            br + xf.mm(0.35),
        ) {
            pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    // Deep jet-black matte/gloss OLED glass substrate
    if let Some(glass_grad) = LinearGradient::new(
        Point::from_xy(bx, by),
        Point::from_xy(bx + bw, by + bh),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(14, 15, 17, 255)),
            GradientStop::new(0.5, Color::from_rgba8(8, 9, 10, 255)),
            GradientStop::new(1.0, Color::from_rgba8(12, 13, 15, 255)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let p = Paint {
            shader: glass_grad,
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(path) = rounded_rect_path(bx, by, bw, bh, br * 0.65) {
            pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        }
    }
}

fn draw_oled_pixels(pm: &mut Pixmap, xf: PanelTransform, oled: &OledFramebuffer) {
    let vx = xf.mm_x(OLED_CX_MM - OLED_VIEW_W_MM * 0.5);
    let vy = xf.mm_y(OLED_CY_MM - OLED_VIEW_H_MM * 0.5);
    let vw = xf.mm(OLED_VIEW_W_MM);
    let vh = xf.mm(OLED_VIEW_H_MM);

    let cell_w = vw / OLED_W as f32;
    let cell_h = vh / OLED_H as f32;

    let mut glow = Paint::default();
    glow.set_color_rgba8(210, 228, 255, 24);
    glow.anti_alias = false;

    let mut crisp = Paint::default();
    crisp.set_color_rgba8(248, 250, 252, 255);
    crisp.anti_alias = false;

    for py in 0..OLED_H {
        for px in 0..OLED_W {
            if oled.get(px, py) {
                let x = vx + px as f32 * cell_w;
                let y = vy + py as f32 * cell_h;
                if let Some(gr) = Rect::from_xywh(
                    x - cell_w * 0.38,
                    y - cell_h * 0.38,
                    cell_w * 1.76,
                    cell_h * 1.76,
                ) {
                    pm.fill_rect(gr, &glow, Transform::identity(), None);
                }
            }
        }
    }

    for py in 0..OLED_H {
        let y0 = (vy + py as f32 * cell_h).floor();
        let y1 = (vy + (py + 1) as f32 * cell_h).floor().max(y0 + 1.0);
        for px in 0..OLED_W {
            if oled.get(px, py) {
                let x0 = (vx + px as f32 * cell_w).floor();
                let x1 = (vx + (px + 1) as f32 * cell_w).floor().max(x0 + 1.0);
                if let Some(cr) = Rect::from_xywh(x0, y0, x1 - x0, y1 - y0) {
                    pm.fill_rect(cr, &crisp, Transform::identity(), None);
                }
            }
        }
    }
}

/// Dims the panel and draws each badge as a pill with the OLED pixel font inside.
fn draw_key_badges(pm: &mut Pixmap, xf: PanelTransform, badges: &[KeyBadge]) {
    let mut dim = Paint::default();
    dim.set_color_rgba8(8, 10, 14, 120);
    if let Some(r) = Rect::from_xywh(0.0, 0.0, pm.width() as f32, pm.height() as f32) {
        pm.fill_rect(r, &dim, Transform::identity(), None);
    }

    let dot = (xf.mm(0.34)).max(1.0);
    let pad = dot * 2.0;
    for b in badges {
        let chars = b.text.chars().count().max(1);
        let text_w = (chars * CHAR_ADVANCE - 1) as f32 * dot;
        let text_h = 7.0 * dot;
        let w = text_w + pad * 2.0;
        let h = text_h + pad * 2.0;
        let x = xf.mm_x(b.x_mm) - w * 0.5;
        let y = xf.mm_y(b.y_mm) - h * 0.5;

        let mut bg = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        let mut fg = Paint::default();
        if b.selected {
            bg.set_color_rgba8(250, 196, 60, 250);
            fg.set_color_rgba8(20, 20, 24, 255);
        } else if b.text.is_empty() || b.text == "-" {
            bg.set_color_rgba8(60, 64, 72, 230);
            fg.set_color_rgba8(170, 176, 186, 255);
        } else {
            bg.set_color_rgba8(240, 242, 245, 245);
            fg.set_color_rgba8(20, 22, 26, 255);
        }
        if let Some(path) = rounded_rect_path(x, y, w, h, h * 0.3) {
            pm.fill_path(&path, &bg, FillRule::Winding, Transform::identity(), None);
        }
        for (i, ch) in b.text.chars().enumerate() {
            let x0 = x + pad + (i * CHAR_ADVANCE) as f32 * dot;
            for (col, bits) in glyph_5x7(ch).iter().enumerate() {
                for row in 0..7 {
                    if (bits >> row) & 1 != 0 {
                        if let Some(r) = Rect::from_xywh(
                            x0 + col as f32 * dot,
                            y + pad + row as f32 * dot,
                            dot,
                            dot,
                        ) {
                            pm.fill_rect(r, &fg, Transform::identity(), None);
                        }
                    }
                }
            }
        }
    }
}

fn draw_button_pocket(pm: &mut Pixmap, xf: PanelTransform, cx_mm: f32, cy_mm: f32, d_mm: f32) {
    let cx = xf.mm_x(cx_mm);
    let cy = xf.mm_y(cy_mm);
    let r = xf.mm(d_mm * 0.5 + 0.42);

    // Subtle machined shadow pocket around each button
    let mut well = Paint::default();
    well.set_color_rgba8(32, 36, 40, 220);
    well.anti_alias = true;
    if let Some(c) = circle_path(cx, cy, r) {
        pm.fill_path(&c, &well, FillRule::Winding, Transform::identity(), None);
    }
}

fn draw_led_well(pm: &mut Pixmap, xf: PanelTransform, cx_mm: f32, cy_mm: f32) {
    let cx = xf.mm_x(cx_mm);
    let cy = xf.mm_y(cy_mm);
    let r = xf.mm(1.22);

    if let Some(grad) = LinearGradient::new(
        Point::from_xy(cx, cy - r),
        Point::from_xy(cx, cy + r),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(62, 68, 74, 210)),
            GradientStop::new(1.0, Color::from_rgba8(152, 160, 166, 200)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let p = Paint {
            shader: grad,
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(c) = circle_path(cx, cy, r) {
            pm.fill_path(&c, &p, FillRule::Winding, Transform::identity(), None);
        }
    }
}

fn draw_led(pm: &mut Pixmap, xf: PanelTransform, cx_mm: f32, cy_mm: f32, rgb: [u8; 3]) {
    let cx = xf.mm_x(cx_mm);
    let cy = xf.mm_y(cy_mm);
    let r = xf.mm(1.02);
    let max_c = rgb[0].max(rgb[1]).max(rgb[2]) as f32 / 255.0;
    let is_bright = max_c > 0.65;

    if is_bright {
        // Subtle, tight realistic glow right around the 2mm frosted lens (never a giant flat circle!)
        let halo_r = xf.mm(1.85 + max_c * 0.45);
        if let Some(halo) = RadialGradient::new(
            Point::from_xy(cx, cy),
            Point::from_xy(cx, cy),
            halo_r,
            vec![
                GradientStop::new(0.0, Color::from_rgba8(rgb[0], rgb[1], rgb[2], 95)),
                GradientStop::new(0.45, Color::from_rgba8(rgb[0], rgb[1], rgb[2], 24)),
                GradientStop::new(1.0, Color::from_rgba8(rgb[0], rgb[1], rgb[2], 0)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let p = Paint {
                shader: halo,
                anti_alias: true,
                ..Paint::default()
            };
            if let Some(c) = circle_path(cx, cy, halo_r) {
                pm.fill_path(&c, &p, FillRule::Winding, Transform::identity(), None);
            }
        }
    }

    // Translucent frosted domed LED lens matching the actual hardware photo
    let core_r = (rgb[0] as u16
        + ((255 - rgb[0]) as f32 * if is_bright { 0.5 } else { 0.12 }) as u16)
        .min(255) as u8;
    let core_g = (rgb[1] as u16
        + ((255 - rgb[1]) as f32 * if is_bright { 0.5 } else { 0.12 }) as u16)
        .min(255) as u8;
    let core_b = (rgb[2] as u16
        + ((255 - rgb[2]) as f32 * if is_bright { 0.5 } else { 0.12 }) as u16)
        .min(255) as u8;

    if let Some(grad) = RadialGradient::new(
        Point::from_xy(cx - r * 0.2, cy - r * 0.25),
        Point::from_xy(cx, cy),
        r,
        vec![
            GradientStop::new(0.0, Color::from_rgba8(core_r, core_g, core_b, 255)),
            GradientStop::new(0.72, Color::from_rgba8(rgb[0], rgb[1], rgb[2], 255)),
            GradientStop::new(
                1.0,
                Color::from_rgba8(
                    (rgb[0] as f32 * 0.65) as u8,
                    (rgb[1] as f32 * 0.65) as u8,
                    (rgb[2] as f32 * 0.65) as u8,
                    255,
                ),
            ),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let p = Paint {
            shader: grad,
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(c) = circle_path(cx, cy, r) {
            pm.fill_path(&c, &p, FillRule::Winding, Transform::identity(), None);
        }
    }
}

fn draw_button(pm: &mut Pixmap, xf: PanelTransform, btn: ButtonGeom, pressed: bool, hovered: bool) {
    let base_cx = xf.mm_x(btn.x);
    let base_cy = xf.mm_y(btn.y);
    let press_shift = if pressed { xf.mm(0.24) } else { 0.0 };
    let cx = base_cx;
    let cy = base_cy + press_shift;
    let r = xf.mm(btn.diameter * 0.5);

    // 1. Clean machined aluminum recess collar + smooth top-down studio ambient shadow (no stepped rings!)
    let shadow_y = if pressed { xf.mm(0.32) } else { xf.mm(0.75) };
    let shadow_r = r * if pressed { 1.08 } else { 1.19 };
    let shadow_alpha = if pressed { 78 } else { 112 };
    if let Some(sgrad) = RadialGradient::new(
        Point::from_xy(base_cx, base_cy + shadow_y * 0.55),
        Point::from_xy(base_cx, base_cy + shadow_y),
        shadow_r,
        vec![
            GradientStop::new(0.0, Color::from_rgba8(8, 10, 12, shadow_alpha)),
            GradientStop::new(
                0.68,
                Color::from_rgba8(8, 10, 12, (shadow_alpha as f32 * 0.45) as u8),
            ),
            GradientStop::new(
                0.88,
                Color::from_rgba8(8, 10, 12, (shadow_alpha as f32 * 0.12) as u8),
            ),
            GradientStop::new(1.0, Color::from_rgba8(8, 10, 12, 0)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let p = Paint {
            shader: sgrad,
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(c) = circle_path(base_cx, base_cy + shadow_y, shadow_r) {
            pm.fill_path(&c, &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    // Crisp recessed hole rim around the button
    if let Some(hole_grad) = LinearGradient::new(
        Point::from_xy(base_cx, base_cy - r * 1.06),
        Point::from_xy(base_cx, base_cy + r * 1.06),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(18, 22, 26, 150)),
            GradientStop::new(0.55, Color::from_rgba8(32, 36, 40, 75)),
            GradientStop::new(1.0, Color::from_rgba8(205, 212, 218, 95)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let p = Paint {
            shader: hole_grad,
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(c) = circle_path(base_cx, base_cy, r * 1.055) {
            pm.fill_path(&c, &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    let (top_hi, top_mid, top_lo, rim_hi) = match btn.style {
        ButtonStyle::LightGrayShift => (
            Color::from_rgba8(226, 228, 230, 255),
            Color::from_rgba8(212, 214, 217, 255),
            Color::from_rgba8(184, 187, 191, 255),
            Color::from_rgba8(248, 250, 252, 220),
        ),
        ButtonStyle::SlateBlueHyper => (
            Color::from_rgba8(62, 134, 198, 255),
            Color::from_rgba8(44, 114, 178, 255),
            Color::from_rgba8(32, 86, 140, 255),
            Color::from_rgba8(120, 182, 236, 190),
        ),
        _ => {
            let boost = if hovered { 8 } else { 0 };
            (
                Color::from_rgba8(42 + boost, 44 + boost, 47 + boost, 255),
                Color::from_rgba8(25 + boost, 27 + boost, 29 + boost, 255),
                Color::from_rgba8(14 + boost, 15 + boost, 17 + boost, 255),
                Color::from_rgba8(96 + boost, 100 + boost, 106 + boost, 155),
            )
        }
    };

    // Thin dark side wall / skirt
    let mut skirt = Paint::default();
    skirt.set_color_rgba8(10, 11, 13, 255);
    skirt.anti_alias = true;
    if let Some(c) = circle_path(cx, cy + xf.mm(0.22), r * 1.01) {
        pm.fill_path(&c, &skirt, FillRule::Winding, Transform::identity(), None);
    }

    // Matte tactile domed cap
    if let Some(cap_grad) = RadialGradient::new(
        Point::from_xy(cx - r * 0.25, cy - r * 0.35),
        Point::from_xy(cx, cy),
        r * 1.25,
        vec![
            GradientStop::new(0.0, top_hi),
            GradientStop::new(0.6, top_mid),
            GradientStop::new(1.0, top_lo),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let p = Paint {
            shader: cap_grad,
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(c) = circle_path(cx, cy, r * 0.96) {
            pm.fill_path(&c, &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    // Subtle crisp rim bevel
    if let Some(rim_grad) = LinearGradient::new(
        Point::from_xy(cx, cy - r),
        Point::from_xy(cx, cy + r),
        vec![
            GradientStop::new(0.0, rim_hi),
            GradientStop::new(0.45, Color::from_rgba8(80, 84, 90, 25)),
            GradientStop::new(1.0, Color::from_rgba8(0, 0, 0, 130)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let p = Paint {
            shader: rim_grad,
            anti_alias: true,
            ..Paint::default()
        };
        let st = Stroke {
            width: (xf.px_per_mm * 0.22).max(1.0),
            ..Stroke::default()
        };
        if let Some(c) = circle_path(cx, cy, r * 0.92) {
            pm.stroke_path(&c, &p, &st, Transform::identity(), None);
        }
    }

    draw_button_legend(pm, xf, cx, cy, r, btn.style);
}

fn draw_button_legend(
    pm: &mut Pixmap,
    xf: PanelTransform,
    cx: f32,
    cy: f32,
    r: f32,
    style: ButtonStyle,
) {
    let mut white = Paint::default();
    white.set_color_rgba8(240, 242, 245, 245);
    white.anti_alias = true;

    let stroke = Stroke {
        width: (xf.px_per_mm * 0.42).max(1.5),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };

    match style {
        ButtonStyle::DarkRecDot => {
            let mut p = Paint::default();
            p.set_color_rgba8(186, 36, 34, 255);
            p.anti_alias = true;
            if let Some(c) = circle_path(cx, cy, r * 0.27) {
                pm.fill_path(&c, &p, FillRule::Winding, Transform::identity(), None);
            }
        }
        ButtonStyle::DarkPlayTri => {
            let s = r * 0.30;
            let mut pb = PathBuilder::new();
            pb.move_to(cx - s * 0.6, cy - s * 0.85);
            pb.line_to(cx + s * 0.9, cy);
            pb.line_to(cx - s * 0.6, cy + s * 0.85);
            pb.close();
            if let Some(path) = pb.finish() {
                pm.fill_path(
                    &path,
                    &white,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        ButtonStyle::DarkArrowUp => {
            let s = r * 0.24;
            let mut pb = PathBuilder::new();
            pb.move_to(cx - s, cy + s * 0.4);
            pb.line_to(cx, cy - s * 0.55);
            pb.line_to(cx + s, cy + s * 0.4);
            if let Some(path) = pb.finish() {
                pm.stroke_path(&path, &white, &stroke, Transform::identity(), None);
            }
        }
        ButtonStyle::DarkArrowDown => {
            let s = r * 0.24;
            let mut pb = PathBuilder::new();
            pb.move_to(cx - s, cy - s * 0.4);
            pb.line_to(cx, cy + s * 0.55);
            pb.line_to(cx + s, cy - s * 0.4);
            if let Some(path) = pb.finish() {
                pm.stroke_path(&path, &white, &stroke, Transform::identity(), None);
            }
        }
        ButtonStyle::DarkArrowLeft => {
            let s = r * 0.24;
            let mut pb = PathBuilder::new();
            pb.move_to(cx + s * 0.4, cy - s);
            pb.line_to(cx - s * 0.55, cy);
            pb.line_to(cx + s * 0.4, cy + s);
            if let Some(path) = pb.finish() {
                pm.stroke_path(&path, &white, &stroke, Transform::identity(), None);
            }
        }
        ButtonStyle::DarkArrowRight => {
            let s = r * 0.24;
            let mut pb = PathBuilder::new();
            pb.move_to(cx - s * 0.4, cy - s);
            pb.line_to(cx + s * 0.55, cy);
            pb.line_to(cx - s * 0.4, cy + s);
            if let Some(path) = pb.finish() {
                pm.stroke_path(&path, &white, &stroke, Transform::identity(), None);
            }
        }
        ButtonStyle::StepBeatDash => {
            let w = r * 0.46;
            let dash_st = Stroke {
                width: (xf.px_per_mm * 0.26).max(1.1),
                line_cap: LineCap::Butt,
                ..Stroke::default()
            };
            let mut pb = PathBuilder::new();
            pb.move_to(cx - w, cy);
            pb.line_to(cx + w, cy);
            if let Some(path) = pb.finish() {
                pm.stroke_path(&path, &white, &dash_st, Transform::identity(), None);
            }
        }
        ButtonStyle::DarkLetter(ch) => {
            draw_bold_letter(pm, cx, cy, r * 0.32, ch, &white, &stroke);
        }
        _ => {}
    }
}

fn draw_bold_letter(
    pm: &mut Pixmap,
    cx: f32,
    cy: f32,
    s: f32,
    ch: char,
    paint: &Paint,
    stroke: &Stroke,
) {
    let mut pb = PathBuilder::new();
    match ch {
        'x' => {
            pb.move_to(cx - s * 0.72, cy - s * 0.72);
            pb.line_to(cx + s * 0.72, cy + s * 0.72);
            pb.move_to(cx + s * 0.72, cy - s * 0.72);
            pb.line_to(cx - s * 0.72, cy + s * 0.72);
        }
        'y' => {
            pb.move_to(cx - s * 0.7, cy - s * 0.72);
            pb.line_to(cx, cy + s * 0.16);
            pb.move_to(cx + s * 0.7, cy - s * 0.72);
            pb.line_to(cx - s * 0.42, cy + s * 0.96);
        }
        'a' => {
            let r = s * 0.62;
            pb.move_to(cx + r, cy - r * 0.9);
            pb.line_to(cx + r, cy + r * 0.95);
            if let Some(c) = circle_path(cx - r * 0.1, cy + r * 0.1, r * 0.85) {
                pm.stroke_path(&c, paint, stroke, Transform::identity(), None);
            }
        }
        'b' => {
            let r = s * 0.62;
            pb.move_to(cx - r * 0.9, cy - s * 1.15);
            pb.line_to(cx - r * 0.9, cy + r * 0.95);
            if let Some(c) = circle_path(cx + r * 0.05, cy + r * 0.15, r * 0.82) {
                pm.stroke_path(&c, paint, stroke, Transform::identity(), None);
            }
        }
        _ => {}
    }
    if let Some(path) = pb.finish() {
        pm.stroke_path(&path, paint, stroke, Transform::identity(), None);
    }
}

/// Renders the tall matte-black knurled rotary push-encoder matching the actual TBD-16 photo
fn draw_knurled_encoder(
    pm: &mut Pixmap,
    xf: PanelTransform,
    enc: EncoderGeom,
    angle: f32,
    hovered: bool,
    pressed: bool,
) {
    let base_cx = xf.mm_x(enc.x);
    let base_cy = xf.mm_y(enc.y);
    let press_shift = if pressed { xf.mm(0.48) } else { 0.0 };
    let cx = base_cx;
    let cy = base_cy + press_shift;
    let r = xf.mm(enc.diameter * 0.5) * if pressed { 0.972 } else { 1.0 };

    // 1a. Smooth, natural overhead studio ambient shadow directly beneath the knob
    //     (single radial gradient — zero stepped rings, centered so it never smudges over the pink LED)
    let amb_y = if pressed { xf.mm(0.75) } else { xf.mm(1.65) };
    let amb_r = r * if pressed { 1.15 } else { 1.28 };
    let amb_alpha = if pressed { 90 } else { 118 };
    if let Some(amb_grad) = RadialGradient::new(
        Point::from_xy(base_cx, base_cy + amb_y * 0.45),
        Point::from_xy(base_cx, base_cy + amb_y),
        amb_r,
        vec![
            GradientStop::new(0.0, Color::from_rgba8(6, 8, 10, amb_alpha)),
            GradientStop::new(
                0.62,
                Color::from_rgba8(6, 8, 10, (amb_alpha as f32 * 0.55) as u8),
            ),
            GradientStop::new(
                0.84,
                Color::from_rgba8(6, 8, 10, (amb_alpha as f32 * 0.16) as u8),
            ),
            GradientStop::new(1.0, Color::from_rgba8(6, 8, 10, 0)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let p = Paint {
            shader: amb_grad,
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(c) = circle_path(base_cx, base_cy + amb_y, amb_r) {
            pm.fill_path(&c, &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    // 1b. Tight, crisp contact-occlusion shadow right at the base where the cylinder meets the plate
    let ao_y = if pressed { xf.mm(0.22) } else { xf.mm(0.48) };
    let ao_r = r * 1.08;
    if let Some(ao_grad) = RadialGradient::new(
        Point::from_xy(base_cx, base_cy + ao_y * 0.4),
        Point::from_xy(base_cx, base_cy + ao_y),
        ao_r,
        vec![
            GradientStop::new(0.0, Color::from_rgba8(0, 0, 0, 175)),
            GradientStop::new(0.82, Color::from_rgba8(0, 0, 0, 95)),
            GradientStop::new(1.0, Color::from_rgba8(0, 0, 0, 0)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let p = Paint {
            shader: ao_grad,
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(c) = circle_path(base_cx, base_cy + ao_y, ao_r) {
            pm.fill_path(&c, &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    // 2. Fine scalloped vertical knurling teeth around the encoder circumference (56 micro-ridges!)
    let teeth = 56usize;
    let r_outer = r * 1.012;
    let r_inner = r * 0.982;
    let mut pb = PathBuilder::new();
    for i in 0..(teeth * 2) {
        let a = angle + (i as f32) * std::f32::consts::PI / (teeth as f32);
        let rr = if i % 2 == 0 { r_outer } else { r_inner };
        let px = cx + a.cos() * rr;
        let py = cy + a.sin() * rr;
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    pb.close();
    if let Some(knurl_path) = pb.finish() {
        if let Some(kgrad) = LinearGradient::new(
            Point::from_xy(cx, cy - r_outer),
            Point::from_xy(cx, cy + r_outer),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(64, 67, 72, 255)),
                GradientStop::new(0.35, Color::from_rgba8(28, 30, 33, 255)),
                GradientStop::new(1.0, Color::from_rgba8(12, 13, 15, 255)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let p = Paint {
                shader: kgrad,
                anti_alias: true,
                ..Paint::default()
            };
            pm.fill_path(
                &knurl_path,
                &p,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    // 3. Matte charcoal-black top cap with subtle bead texture & soft top-light falloff
    let boost = if hovered { 8 } else { 0 };
    if let Some(top_grad) = RadialGradient::new(
        Point::from_xy(cx - r * 0.25, cy - r * 0.35),
        Point::from_xy(cx, cy),
        r * 1.12,
        vec![
            GradientStop::new(
                0.0,
                Color::from_rgba8(44 + boost, 46 + boost, 49 + boost, 255),
            ),
            GradientStop::new(
                0.55,
                Color::from_rgba8(28 + boost, 30 + boost, 32 + boost, 255),
            ),
            GradientStop::new(
                1.0,
                Color::from_rgba8(16 + boost, 17 + boost, 19 + boost, 255),
            ),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let p = Paint {
            shader: top_grad,
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(c) = circle_path(cx, cy, r * 0.91) {
            pm.fill_path(&c, &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    // 4. Crisp top chamfer rim catchlight
    if let Some(rim_grad) = LinearGradient::new(
        Point::from_xy(cx, cy - r),
        Point::from_xy(cx, cy + r),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(102, 106, 112, 155)),
            GradientStop::new(0.45, Color::from_rgba8(45, 48, 52, 25)),
            GradientStop::new(1.0, Color::from_rgba8(0, 0, 0, 145)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let p = Paint {
            shader: rim_grad,
            anti_alias: true,
            ..Paint::default()
        };
        let st = Stroke {
            width: (xf.px_per_mm * 0.24).max(1.1),
            ..Stroke::default()
        };
        if let Some(c) = circle_path(cx, cy, r * 0.90) {
            pm.stroke_path(&c, &p, &st, Transform::identity(), None);
        }
    }
}

fn circle_path(cx: f32, cy: f32, r: f32) -> Option<Path> {
    PathBuilder::from_circle(cx, cy, r)
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}
