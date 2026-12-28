//! Decoding is confined to the export adapter. The caller resolves workspace
//! paths, snapshots the original bytes and controls access to the filesystem.
use crate::{DocxExporter, blocks, split_frontmatter};
use docx_rs::Pic;
use pulldown_cmark::{Event, Parser, Tag};
use std::io::Cursor;
use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

const MAX_PIXELS: u64 = 16_000_000;
const MAX_EMBEDDED: usize = 32 * 1024 * 1024;
const INVALID: &str = "Проверьте изображение. Нужен PNG или JPEG до 16 мегапикселей.";

pub(crate) struct Picture {
    pub(crate) png: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Picture {
    fn decode(bytes: Vec<u8>) -> Result<Self, String> {
        let valid = |width: u32, height: u32| {
            (1..=32768).contains(&width)
                && (1..=32768).contains(&height)
                && u64::from(width) * u64::from(height) <= MAX_PIXELS
        };
        if bytes.starts_with(PNG) {
            // Validate the raster row by row. Keep the original PNG, including its palette.
            let mut reader = png::Decoder::new(Cursor::new(&bytes))
                .read_info()
                .map_err(|_| INVALID)?;
            let (width, height) = reader.info().size();
            if !valid(width, height) || reader.info().animation_control.is_some() {
                return Err(INVALID.into());
            }
            while reader.next_row().map_err(|_| INVALID)?.is_some() {}
            reader.finish().map_err(|_| INVALID)?;
            return Ok(Self {
                png: bytes,
                width,
                height,
            });
        }
        let options = DecoderOptions::default()
            .set_max_width(32768)
            .set_max_height(32768)
            .jpeg_set_out_colorspace(ColorSpace::RGB)
            .set_strict_mode(true);
        let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(&bytes), options);
        decoder.decode_headers().map_err(|_| INVALID)?;
        let (width, height) = decoder.dimensions().ok_or(INVALID)?;
        let (width, height) = (width as u32, height as u32);
        if !valid(width, height) {
            return Err(INVALID.into());
        }
        let pixels = decoder.decode().map_err(|_| INVALID)?;
        let color = match decoder.output_colorspace() {
            Some(ColorSpace::RGB) => png::ColorType::Rgb,
            Some(ColorSpace::Luma) => png::ColorType::Grayscale,
            _ => return Err(INVALID.into()),
        };
        // docx-rs emits .png targets. Convert only JPEG, once per distinct source.
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, width, height);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|_| INVALID)?;
        writer.write_image_data(&pixels).map_err(|_| INVALID)?;
        writer.finish().map_err(|_| INVALID)?;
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

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

pub fn is_raster(bytes: &[u8]) -> bool {
    bytes.starts_with(PNG) || bytes.starts_with(&[0xff, 0xd8, 0xff])
}

/// Validate an incoming attachment with the same decoder and pixel budget as Word.
/// Import preserves the original JPEG or PNG bytes, including its original name.
pub fn validate_raster(bytes: &[u8]) -> Result<(), String> {
    Picture::decode(bytes.to_vec()).map(|_| ())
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

#[cfg(test)]
mod tests {
    use super::Picture;

    #[test]
    fn fit_large_rasters_to_the_page_or_column_without_distorting_small_ones() {
        for (width, height, columns, expected_width, expected_height) in [
            (2480, 620, 0, 620, 155),
            (620, 310, 2, 310, 155),
            (410, 1640, 1, 205, 820),
            (32, 24, 1, 32, 24),
        ] {
            let image = Picture {
                png: vec![],
                width,
                height,
            };
            let drawing = image.inline(1, columns);
            assert_eq!(
                drawing.size,
                (expected_width * 9525, expected_height * 9525)
            );
        }
    }
}
