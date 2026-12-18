//! Regenerate the native icon with `cargo run --locked --example regenerate_logo`.

#[path = "../src/components/logo/drawing.rs"]
mod drawing;
#[path = "../src/components/logo/raster.rs"]
mod raster;

use std::error::Error;
use std::path::Path;

fn main() -> Result<(), Box<dyn Error>> {
    const SIZE: u32 = 256;
    let rgba = raster::render_logo(SIZE);
    let assets = Path::new("assets");
    let mut file = tempfile::NamedTempFile::new_in(assets)?;
    let mut encoder = png::Encoder::new(&mut file, SIZE, SIZE);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&rgba)?;
    writer.finish()?;
    file.persist(assets.join("logo.png"))?;
    Ok(())
}
