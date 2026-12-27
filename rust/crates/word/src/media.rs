//! Decoding is confined to the export adapter. The caller resolves workspace
//! paths, snapshots the original bytes and controls access to the filesystem.
use crate::{DocxExporter, blocks, split_frontmatter};
use docx_rs::Pic;
use image::{ImageFormat, ImageReader, Limits};
use pulldown_cmark::{Event, Parser, Tag};
use std::io::Cursor;

const MAX_PIXELS: u64 = 16_000_000;
const MAX_EMBEDDED: usize = 32 * 1024 * 1024;
const INVALID: &str = "Проверьте изображение. Нужен PNG или JPEG до 16 мегапикселей.";

pub(crate) struct Picture {
    png: Vec<u8>,
    width: u32,
    height: u32,
}

impl Picture {
    fn decode(bytes: Vec<u8>) -> Result<Self, String> {
        let format = image::guess_format(&bytes).map_err(|_| INVALID)?;
        if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg) {
            return Err(INVALID.into());
        }
        let reader = || ImageReader::with_format(Cursor::new(&bytes), format);
        let (width, height) = reader().into_dimensions().map_err(|_| INVALID)?;
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_PIXELS {
            return Err(INVALID.into());
        }
        let mut limits = Limits::default();
        limits.max_alloc = Some(128 * 1024 * 1024);
        limits.max_image_width = Some(32768);
        limits.max_image_height = Some(32768);
        let mut decoder = reader();
        decoder.limits(limits);
        let decoded = decoder.decode().map_err(|_| INVALID)?;
        // docx-rs emits .png targets. Never re-encode an original PNG.
        let png = if format == ImageFormat::Png {
            bytes
        } else {
            let mut out = Cursor::new(Vec::new());
            decoded
                .write_to(&mut out, ImageFormat::Png)
                .map_err(|_| INVALID)?;
            out.into_inner()
        };
        Ok(Self { png, width, height })
    }

    pub(crate) fn inline(&self, id: usize, columns: usize) -> Pic {
        // A4 minus the two margins, with room for cell padding. At 96 dpi
        // one pixel is 9525 EMU. Scale down proportionally, never upscale.
        let max_width = 620.0 / columns.max(1) as f64;
        let scale = (max_width / f64::from(self.width))
            .min(820.0 / f64::from(self.height))
            .min(1.0);
        let emu = |pixels| (f64::from(pixels) * scale * 9525.0).round().max(1.0) as u32;
        Pic::new_with_dimensions(self.png.clone(), self.width, self.height)
            .id(format!("rIdImage{id}"))
            .size(emu(self.width), emu(self.height))
    }
}

/// Collect real image references only, never examples in fenced code or YAML.
/// Drafts use the same path discovery as Word without requiring a valid profile.
pub fn visit_images(
    markdown: &str,
    mut visit: impl FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    if !markdown.contains("![") {
        return Ok(());
    }
    let (_, body) = split_frontmatter(markdown)?;
    let normalized = crate::grid::normalize(body);
    for event in Parser::new_ext(&normalized.body, blocks::options()) {
        if let Event::Start(Tag::Image { dest_url, .. }) = event {
            visit(&dest_url)?;
        }
    }
    Ok(())
}

pub fn is_raster(bytes: &[u8]) -> bool {
    matches!(
        image::guess_format(bytes),
        Ok(ImageFormat::Png | ImageFormat::Jpeg)
    )
}

impl DocxExporter {
    pub fn load_images(
        &mut self,
        markdown: &str,
        mut load: impl FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Result<(), String> {
        self.images.clear();
        let mut remaining = MAX_EMBEDDED;
        let mut count = 0;
        visit_images(markdown, |url| {
            count += 1;
            if count > 128 {
                return Err("В одном выпуске допускается до 128 изображений.".into());
            }
            let image = match self.images.entry(url.to_owned()) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let decoded = Picture::decode(load(e.key())?)?;
                    e.insert(decoded)
                }
            };
            remaining = remaining
                .checked_sub(image.png.len())
                .ok_or("Уменьшите суммарный объём изображений до 32 МиБ.")?;
            Ok(())
        })
    }
}
