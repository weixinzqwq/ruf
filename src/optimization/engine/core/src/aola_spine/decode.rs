use super::{DecodedAsset, ModelTransformMeta, LoadError, SpineAsset};
use crate::aola_h5_pet::{self, CpuReservation};
use image::{ColorType, DynamicImage, ImageDecoder, codecs::png::PngDecoder};
use std::collections::VecDeque;
use std::io::Cursor;

pub(super) struct DecodedPage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub _reservation: CpuReservation,
}

fn sections(atlas: &str) -> impl Iterator<Item = &str> {
    atlas
        .lines()
        .map(str::trim)
        .scan(true, |header, line| {
            let page = *header && !line.is_empty();
            *header = line.is_empty();
            Some(page.then_some(line))
        })
        .flatten()
}

pub fn parse_atlas_page_filenames(atlas: &str) -> Vec<String> {
    sections(atlas).map(str::to_owned).collect()
}

fn page_pma(atlas: &str) -> Vec<bool> {
    let mut result = Vec::new();
    let mut first = true;
    let mut header = false;
    for line in atlas.lines().map(str::trim) {
        if line.is_empty() {
            first = true;
        } else if first {
            result.push(false);
            first = false;
            header = true;
        } else if !line.contains(':') {
            header = false;
        } else if header
            && line
                .split_once(':')
                .is_some_and(|(k, v)| k.trim() == "pma" && v.trim() == "true")
        {
            *result.last_mut().unwrap() = true;
        }
    }
    result
}

fn invalid(error: impl std::fmt::Display) -> LoadError {
    LoadError::InvalidAsset(error.to_string())
}

fn decode_page(png: &[u8], pma: bool, edge: u32) -> Result<((u32, u32), DecodedPage), LoadError> {
    let decoder = PngDecoder::new(Cursor::new(png)).map_err(invalid)?;
    decode_pixels(decoder, pma, edge)
}

fn decode_pixels(decoder: impl ImageDecoder, pma: bool, edge: u32) -> Result<((u32, u32), DecodedPage), LoadError> {
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 {
        return Err(invalid("Empty PNG"));
    }
    let dim =
        |v: u32| (u64::from(v) * u64::from(edge.min(w.max(h))) / u64::from(w.max(h))).max(1) as u32;
    let (ow, oh) = (dim(w), dim(h));
    let bytes = |w, h| {
        u64::from(w)
            .checked_mul(u64::from(h))
            .and_then(|v| v.checked_mul(4))
            .ok_or(LoadError::CpuBudget)
    };
    let input = bytes(w, h)?;
    let output = bytes(ow, oh)?;
    let extra = if decoder.color_type() == ColorType::Rgba8 {
        0
    } else {
        decoder.total_bytes()
    };
    let peak = input
        .checked_add(extra.max(if ow == w && oh == h { 0 } else { output }))
        .ok_or(LoadError::CpuBudget)?;
    let mut guard = CpuReservation::acquire(peak).ok_or(LoadError::CpuBudget)?;
    let mut pixels = DynamicImage::from_decoder(decoder)
        .map_err(invalid)?
        .into_rgba8()
        .into_raw();
    if !pma {
        for pixel in pixels.chunks_exact_mut(4) {
            let a = u16::from(pixel[3]);
            for c in &mut pixel[..3] {
                *c = ((u16::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
    // Area-average in premultiplied space. Cover the entire source for odd and rectangular pages.
    if (w, h) != (ow, oh) {
        let mut reduced = Vec::with_capacity(output as usize);
        let boundary = |v: u32, source: u32, dest: u32| {
            (u64::from(v) * u64::from(source) / u64::from(dest)) as usize
        };
        for y in 0..oh {
            let (y0, y1) = (boundary(y, h, oh), boundary(y + 1, h, oh));
            for x in 0..ow {
                let (x0, x1) = (boundary(x, w, ow), boundary(x + 1, w, ow));
                let mut sum = [0u64; 4];
                for row in y0..y1 {
                    for px in pixels[(row * w as usize + x0) * 4..(row * w as usize + x1) * 4]
                        .chunks_exact(4)
                    {
                        for (total, c) in sum.iter_mut().zip(px) {
                            *total += u64::from(*c);
                        }
                    }
                }
                let count = ((x1 - x0) * (y1 - y0)) as u64;
                reduced.extend(sum.map(|v| ((v + count / 2) / count) as u8));
            }
        }
        pixels = reduced;
    }
    guard.shrink(output);
    Ok((
        (w, h),
        DecodedPage {
            width: ow,
            height: oh,
            rgba: pixels,
            _reservation: guard,
        },
    ))
}

pub fn decode_static_poster_with_meta(bytes: &[u8], meta: ModelTransformMeta) -> Result<DecodedAsset, LoadError> {
    let edge = aola_h5_pet::texture_edge();
    let ((w, h), page) = match image::guess_format(bytes).map_err(invalid)? {
        image::ImageFormat::Png => decode_page(bytes, false, edge)?,
        image::ImageFormat::Jpeg => decode_pixels(image::codecs::jpeg::JpegDecoder::new(Cursor::new(bytes)).map_err(invalid)?, false, edge)?,
        _ => return Err(invalid("Expected PNG or JPEG poster")),
    };
    let model = SpineAsset::static_poster(w, h)?;
    Ok(DecodedAsset { model, pages: VecDeque::from([page]), meta: meta.clamped() })
}

pub fn decode_spine(json: &[u8], atlas: &str, pngs: &[Vec<u8>]) -> Result<DecodedAsset, LoadError> {
    decode_spine_with_meta(json, atlas, pngs, ModelTransformMeta::default())
}

pub fn decode_spine_with_meta(json: &[u8], atlas: &str, pngs: &[Vec<u8>], meta: ModelTransformMeta) -> Result<DecodedAsset, LoadError> {
    let flags = page_pma(atlas);
    if flags.is_empty() || flags.len() != pngs.len() {
        return Err(invalid("Atlas page count mismatch"));
    }
    let mut dims = Vec::new();
    let mut pages = VecDeque::new();
    for (png, pma) in pngs.iter().zip(flags) {
        let (size, page) = decode_page(png, pma, aola_h5_pet::texture_edge())?;
        dims.push(size);
        pages.push_back(page);
    }
    Ok(DecodedAsset {
        meta: meta.clamped(),
        model: SpineAsset::parse_with_pages(json, atlas, &dims, Some(&pages))?,
        pages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rectangular_rgb_and_premultiplied_downscale() {
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(7, 5, image::Rgba([200, 100, 50, 128]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        for (pma, r) in [(false, 100), (true, 200)] {
            let (size, page) = decode_page(png.get_ref(), pma, 4).unwrap();
            assert_eq!(size, (7, 5));
            assert_eq!((page.width, page.height), (4, 2));
            assert!(page.rgba.chunks_exact(4).all(|p| p[0] == r && p[3] == 128));
        }
        let mut png = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(3, 2, image::Rgb([120, 80, 40]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        assert_eq!(
            &decode_page(png.get_ref(), false, 4).unwrap().1.rgba[..4],
            &[120, 80, 40, 255]
        );
    }
}
