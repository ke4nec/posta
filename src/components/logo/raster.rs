use super::drawing::draw;
use cpui::{App, Context, Offscreen, Theme, Ui};

pub(super) struct Mark(pub(super) f32);

impl App for Mark {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        draw(ui, self.0);
    }
}

/// Renders the logo at `size` × `size` with straight RGBA, as a PNG stores it.
///
/// It draws at four times the size and averages the premultiplied pixels, so low-alpha
/// edge pixels keep accurate colors after converting back to straight alpha.
pub(super) fn render_logo(size: u32) -> Vec<u8> {
    const FACTOR: u32 = 4;
    let large = size * FACTOR;
    let mut target = Offscreen::new_transparent(large as f32, large as f32, 1.0).unwrap();
    let mut context = Context::new(Theme::light());
    let mut app = Mark(large as f32);
    context.frame(&mut target, &mut app);
    context.frame(&mut target, &mut app);
    let snapshot = target.snapshot();
    assert_eq!((snapshot.width, snapshot.height), (large, large));
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    let samples = FACTOR * FACTOR;
    for y in 0..size {
        for x in 0..size {
            let mut sums = [0u32; 4];
            for sy in 0..FACTOR {
                let row = (y * FACTOR + sy) * large;
                for sx in 0..FACTOR {
                    let pixel = snapshot.pixels[(row + x * FACTOR + sx) as usize];
                    sums[0] += (pixel >> 16) & 0xff;
                    sums[1] += (pixel >> 8) & 0xff;
                    sums[2] += pixel & 0xff;
                    sums[3] += (pixel >> 24) & 0xff;
                }
            }
            let alpha = ((sums[3] + samples / 2) / samples).min(255) as u8;
            let straight =
                |channel: u32| ((channel * 255 + sums[3] / 2) / sums[3].max(1)).min(255) as u8;
            rgba.extend([
                straight(sums[0]),
                straight(sums[1]),
                straight(sums[2]),
                alpha,
            ]);
        }
    }
    rgba
}
