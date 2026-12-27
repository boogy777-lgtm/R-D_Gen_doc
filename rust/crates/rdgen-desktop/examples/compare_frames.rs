//! Strict comparison against a separately acquired, hash-pinned sRGB PNG.
use rune::image::{RgbaImage, png_rgba8};
#[path = "../src/checksum.rs"]
mod checksum;
use std::{env, fs, io::Write};

fn difference(reference: RgbaImage, actual: RgbaImage) -> Result<(usize, Vec<u8>), String> {
    let (w, h) = reference.dimensions();
    if actual.dimensions() != (w, h) {
        return Err(format!(
            "Dimensions differ. Expected {w}x{h}, got {:?}",
            actual.dimensions()
        ));
    }
    let mut buffer = actual.into_raw();
    let expected = reference.into_raw();
    let mut count = 0;
    for (after, before) in buffer
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(expected.as_chunks::<4>().0)
    {
        if after == before {
            after.fill(0);
        } else {
            count += 1;
            after.copy_from_slice(&[255, 0, 0, 255]);
        }
    }
    Ok((
        count,
        rune::encode_png_rgba8(w, h, &buffer).map_err(|e| e.0)?,
    ))
}

fn main() -> Result<(), String> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let [reference, sha256, actual, output] = args.as_slice() else {
        return Err("Usage: compare_frames reference.png SHA256 actual.png new-diff.png".into());
    };
    if fs::canonicalize(reference).map_err(|e| e.to_string())?
        == fs::canonicalize(actual).map_err(|e| e.to_string())?
    {
        return Err("Reference and actual must be separate files".into());
    }
    let bytes = fs::read(reference).map_err(|e| e.to_string())?;
    if checksum::sha256(&bytes) != sha256.to_string_lossy() {
        return Err("Reference SHA-256 mismatch".into());
    }
    let a = png_rgba8(&bytes).map_err(|e| e.0)?;
    let b = png_rgba8(&fs::read(actual).map_err(|e| e.to_string())?).map_err(|e| e.0)?;
    let (count, map) = difference(a, b)?;
    fs::File::create_new(output)
        .and_then(|mut file| file.write_all(&map))
        .map_err(|e| e.to_string())?;
    if count != 0 {
        return Err(format!("{count} different pixels"));
    }
    println!("0 different pixels");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn image(w: u32, pixels: &[u8]) -> RgbaImage {
        png_rgba8(&rune::encode_png_rgba8(w, 1, pixels).unwrap()).unwrap()
    }
    #[test]
    fn compares_size_color_and_opacity_without_tolerance() {
        let a = || image(1, &[3, 4, 5, 255]);
        assert_eq!(difference(a(), a()).unwrap().0, 0);
        for bytes in [[3, 4, 5, 254], [3, 4, 6, 255]] {
            let (n, diff) = difference(a(), image(1, &bytes)).unwrap();
            assert_eq!(n, 1);
            assert_eq!(png_rgba8(&diff).unwrap().into_raw(), [255, 0, 0, 255]);
        }
        assert!(difference(a(), image(2, &[1; 8])).is_err());
    }
}
