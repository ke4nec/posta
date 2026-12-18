//! The Posta logo for the title bar, window and tray.

mod drawing;
pub use drawing::draw;

#[cfg(test)]
mod raster;

#[cfg(test)]
mod tests {
    use super::raster::{Mark, render_logo};
    use cpui::{Context, Offscreen, Theme};

    #[test]
    fn logo_edges_stay_symmetric_at_high_dpi() {
        let mut target = Offscreen::new(26.0, 26.0, 2.0).unwrap();
        let mut context = Context::new(Theme::light());
        let mut app = Mark(26.0);
        context.frame(&mut target, &mut app);
        context.frame(&mut target, &mut app);
        let snapshot = target.snapshot();
        assert_eq!((snapshot.width, snapshot.height), (52, 52));
        let pixel = |x: u32, y: u32| snapshot.pixels[(y * snapshot.width + x) as usize];
        let top = pixel(26, 2);
        assert!(
            (top >> 24) & 0xff == 0xff
                && (top >> 16) & 0xff < 100
                && (top >> 8) & 0xff > 120
                && top & 0xff > 200,
            "top center should be the blue gradient: {top:#010x}"
        );
        let center = pixel(26, 26);
        assert!(
            (center >> 16) & 0xff >= 250 && (center >> 8) & 0xff >= 250 && center & 0xff >= 250,
            "center should be the white envelope: {center:#010x}"
        );
        let mut worst = 0u32;
        for y in 0..snapshot.height {
            for x in 0..snapshot.width / 2 {
                let left = pixel(x, y);
                let right = pixel(snapshot.width - 1 - x, y);
                for shift in [0, 8, 16] {
                    let difference = ((left >> shift) & 0xff).abs_diff((right >> shift) & 0xff);
                    worst = worst.max(difference);
                }
            }
        }
        // Gradient dithering and path coverage rounding differ by at most a few levels;
        // the old 96px bitmap differed by up to 24 here.
        assert!(
            worst <= 4,
            "logo edge is not symmetric: max channel difference {worst}"
        );
    }

    #[test]
    fn embedded_logo_asset_matches_vector_render() {
        let rendered = render_logo(256);
        let logo = crate::platform::logo();
        assert_eq!(logo.size(), (256, 256));
        let asset = logo.rgba();
        let mut worst = 0u32;
        for (&left, &right) in asset.iter().zip(&rendered) {
            worst = worst.max(left.abs_diff(right) as u32);
        }
        assert!(
            worst <= 1,
            "assets/logo.png is out of date: run `cargo run --locked --example regenerate_logo` ({worst})"
        );
        let mut asymmetry = 0u32;
        let premultiplied = |offset: usize, channel: usize| {
            let value = u32::from(asset[offset + channel]);
            let alpha = u32::from(asset[offset + 3]);
            if channel == 3 {
                value
            } else {
                (value * alpha + 127) / 255
            }
        };
        for y in 0..256 {
            for x in 0..128 {
                let left = ((y * 256 + x) * 4) as usize;
                let right = ((y * 256 + 255 - x) * 4) as usize;
                for channel in 0..4 {
                    asymmetry = asymmetry
                        .max(premultiplied(left, channel).abs_diff(premultiplied(right, channel)));
                }
            }
        }
        assert!(
            asymmetry <= 2,
            "embedded logo is not symmetric: {asymmetry}"
        );
    }
}
