use rune::{El, Pixels, SurfaceFit, el};

const MARK: &[u8] = include_bytes!("../../../../Assets/Burservis_B.png");
const LOGO: &[u8] = include_bytes!("../../../../Assets/Burservis_logo_cyr_red.png");

pub struct Brand {
    mark: Pixels,
    logo: Pixels,
}

fn decode(bytes: &[u8]) -> Pixels {
    let image = rune::image::png_rgba8(bytes).expect("embedded PNG must decode");
    let (w, h) = image.dimensions();
    let rgba = image.into_raw();
    Pixels::from_rgba(w, h, rgba)
}

impl Default for Brand {
    fn default() -> Self {
        Self {
            mark: decode(MARK),
            logo: decode(LOGO),
        }
    }
}

impl Brand {
    pub fn logo(&self, width: f32) -> El {
        el().key("logo")
            .role("img")
            .label("БурСервис")
            .size(width, width * 101.0 / 1293.0)
            .pixels_fit(&self.logo, SurfaceFit::Fit)
    }

    pub fn mark(&self) -> El {
        el().key("mark")
            .size(52.0, 40.4)
            .pixels_fit(&self.mark, SurfaceFit::Fit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checksum::sha256;

    #[test]
    fn embedded_assets_match_originals() {
        let brand = Brand::default();
        for (src, sha) in [
            (
                MARK,
                "1faa2fde5ef7656c107bcecb1bd824d00cd04ec5394d588bdc9d1a463deb8a32",
            ),
            (
                LOGO,
                "1357fd2808b4ae7528b1987e1bbca4e4f5cf97bb531774238c5592a7c581afca",
            ),
            (
                &include_bytes!("../../../../Assets/Burservis_B.ico")[..],
                "c432fa849af50632d0533b81d66a9c36a27ab2e801ada90609d2ee4a13246239",
            ),
        ] {
            assert_eq!(sha256(src), sha);
        }
        assert_eq!(brand.mark.with_rgba(|w, h, _| (w, h)), Some((130, 101)));
        assert_eq!(brand.logo.with_rgba(|w, h, _| (w, h)), Some((1293, 101)));
    }
}
