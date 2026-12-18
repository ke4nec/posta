//! The Posta logo, drawn as vector art so its edges stay clean at every DPI.

use std::f32::consts::PI;

use cpui::{Color, ColorStop, FillRule, GradientShape, Painter, Path, Rect, Ui};

// The design's logo uses a 32-unit viewBox, an 8-unit corner radius and a vertical gradient.
const VIEW: f32 = 32.0;
const RADIUS: f32 = 8.0;

/// Draws the logo in a `size` × `size` logical-pixel box at the current position.
///
/// Pointer events pass through so the surrounding title bar stays draggable. The bundled
/// `assets/logo.png` for native window and tray icons is rendered from this drawing by the
/// `cargo run --locked --example regenerate_logo` command.
pub fn draw(ui: &mut Ui<'_>, size: f32) {
    ui.canvas(size, size)
        .pointer_events_none()
        .paint(|painter| {
            paint(painter, size);
        });
}

fn paint(painter: &mut Painter<'_>, size: f32) {
    let scale = size / VIEW;
    let stops = [
        ColorStop::new(Color::hex(0x42a5ff), 0.0),
        ColorStop::new(Color::hex(0x0075f2), 0.56),
        ColorStop::new(Color::hex(0x055ed0), 1.0),
    ];
    painter.fill_gradient(
        Rect::new(0.0, 0.0, size, size),
        RADIUS * scale,
        GradientShape::Linear(180.0),
        &stops,
    );
    let mut envelope = Path::new();
    // The white envelope path from design/posta.html (viewBox 0 0 32 32).
    envelope
        .move_to(5.0 * scale, 9.5 * scale)
        .line_to(14.6 * scale, 17.0 * scale);
    arc_below(&mut envelope, 14.6, 17.4, 17.0, 2.3, scale, true);
    envelope
        .line_to(27.0 * scale, 9.5 * scale)
        .quad_to(26.4 * scale, 8.0 * scale, 24.5 * scale, 8.0 * scale)
        .line_to(7.5 * scale, 8.0 * scale)
        .quad_to(5.6 * scale, 8.0 * scale, 5.0 * scale, 9.5 * scale)
        .close()
        .move_to(4.5 * scale, 11.0 * scale)
        .line_to(4.5 * scale, 21.0 * scale)
        .line_to(11.1 * scale, 16.0 * scale)
        .close()
        .move_to(27.5 * scale, 11.0 * scale)
        .line_to(20.9 * scale, 16.0 * scale)
        .line_to(27.5 * scale, 21.0 * scale)
        .close()
        .move_to(5.0 * scale, 22.4 * scale)
        .quad_to(5.6 * scale, 24.0 * scale, 7.5 * scale, 24.0 * scale)
        .line_to(24.5 * scale, 24.0 * scale)
        .quad_to(26.4 * scale, 24.0 * scale, 27.0 * scale, 22.4 * scale)
        .line_to(19.7 * scale, 16.9 * scale)
        .line_to(18.2 * scale, 18.1 * scale);
    arc_below(&mut envelope, 13.8, 18.2, 18.1, 3.6, scale, false);
    envelope.line_to(12.3 * scale, 16.9 * scale).close();
    painter.fill_path(&envelope, FillRule::NonZero, Color::hex(0xffffff));
}

/// Adds the downward-bulging circular arc between `(x0, y)` and `(x1, y)` in design units.
///
/// `from_left` follows the SVG path direction: the first arc runs left to right, the second
/// right to left. Both arcs in the envelope have their centers above the chord.
fn arc_below(path: &mut Path, x0: f32, x1: f32, y: f32, radius: f32, scale: f32, from_left: bool) {
    let half = (x1 - x0).abs() / 2.0;
    let center = (
        (x0 + x1) / 2.0 * scale,
        (y - (radius * radius - half * half).sqrt()) * scale,
    );
    let angle = (half / radius).acos();
    let (from, to) = if from_left {
        (PI - angle, angle)
    } else {
        (angle, PI - angle)
    };
    path.arc(center, radius * scale, from, to);
}
