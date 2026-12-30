//! Flatten every page. Only scrubbed pixel buffers ever reach the PDF writer.
use crate::engine::{EngineClient, PageSize};
use cairo::{Context, PdfSurface};
use finn_ui::{gtk::prelude::*, media};
use image::{Rgba, RgbaImage};
use std::path::Path;

pub type Mark = (usize, (f64, f64, f64, f64));

fn erase(
    image: &mut RgbaImage,
    size: &PageSize,
    (x, y, w, h): (f64, f64, f64, f64),
) -> Result<(), String> {
    let (width, height) = image.dimensions();
    let sx = width as f64 / size.width;
    let sy = height as f64 / size.height;
    if ![x, y, w, h, sx, sy].iter().all(|v| v.is_finite())
        || w <= 0.
        || h <= 0.
        || x < 0.
        || y < 0.
        || x + w > size.width + 0.01
        || y + h > size.height + 0.01
    {
        return Err("A mark is outside this page. Select the area again.".into());
    }
    // Round outward and add one pixel to include antialiased edges.
    let left = ((x * sx).floor() as u32).saturating_sub(1);
    let top = ((y * sy).floor() as u32).saturating_sub(1);
    let right = (((x + w) * sx).ceil() as u32).saturating_add(1).min(width);
    let bottom = (((y + h) * sy).ceil() as u32).saturating_add(1).min(height);
    if left >= right || top >= bottom {
        return Err("Empty redaction".into());
    }
    for row in top..bottom {
        for col in left..right {
            image.put_pixel(col, row, Rgba([0, 0, 0, 255]));
        }
    }
    Ok(())
}

pub fn export(engine: &mut EngineClient, marks: &[Mark], path: &Path) -> Result<(), String> {
    let pages = engine.pages.clone();
    if marks.is_empty() || marks.iter().any(|(page, _)| *page >= pages.len()) {
        return Err("Select an area on an existing page.".into());
    }
    let err = |e: cairo::Error| e.to_string();
    let surface = PdfSurface::new(pages[0].width, pages[0].height, path).map_err(err)?;
    for (page, size) in pages.iter().enumerate() {
        if ![size.width, size.height]
            .iter()
            .all(|d| d.is_finite() && *d > 0. && *d <= 14400.)
        {
            return Err("Unsupported page dimensions".into());
        }
        let scale = (5000. / size.width.max(size.height)).min(2.);
        let rendered = engine.render(page, scale)?;
        let source = media::load_image_file(&rendered.path)?;
        let mut image =
            crate::image_edit::pixbuf_to_rgba(&source).ok_or("Cannot read rendered pixels")?;
        if (image.width() as f64 - size.width * scale).abs() > 2.
            || (image.height() as f64 - size.height * scale).abs() > 2.
        {
            return Err("Page dimensions changed. Export stopped.".into());
        }
        for (_, rect) in marks.iter().filter(|(p, _)| *p == page) {
            erase(&mut image, size, *rect)?;
        }
        let pixels = crate::image_edit::rgba_to_pixbuf(&image).ok_or("Cannot prepare redaction")?;
        surface.set_size(size.width, size.height).map_err(err)?;
        let cr = Context::new(&surface).map_err(err)?;
        cr.scale(
            size.width / image.width() as f64,
            size.height / image.height() as f64,
        );
        cr.set_source_pixbuf(&pixels, 0., 0.);
        cr.paint().map_err(err)?;
        cr.show_page().map_err(err)?;
    }
    surface.finish();
    surface.status().map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn erase_covers_fractional_edges_and_rejects_stale_marks() {
        let mut image = RgbaImage::from_pixel(200, 100, Rgba([255; 4]));
        let size = PageSize {
            width: 100.,
            height: 50.,
        };
        erase(&mut image, &size, (2.3, 10.1, 4., 7.)).unwrap();
        assert_eq!(image[(4, 20)], Rgba([0, 0, 0, 255]));
        assert_eq!(image[(12, 34)], Rgba([0, 0, 0, 255]));
        assert_eq!(image[(15, 35)], Rgba([255; 4]));
        assert!(erase(&mut image, &size, (99., 10., 10., 1.)).is_err());
        assert!(erase(&mut image, &size, (f64::NAN, 10., 10., 1.)).is_err());
    }
}
