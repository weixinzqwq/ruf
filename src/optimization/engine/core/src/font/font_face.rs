use crate::drawing::Drawing;
use crate::font::{FontMetrics, Glyph};
use crate::prelude::*;
use ruffle_render::shape_utils::{DrawCommand, FillRule};

use std::cell::{OnceCell, RefCell};
use std::sync::Arc;
use swf::FillStyle;

struct GlyphToDrawing<'a>(&'a mut Drawing);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::glyph::GlyphRenderData;
    use crate::tessellation_cache::GPU_CACHE_IDLE;
    use ruffle_render::backend::{ViewportDimensions, null::NullRenderer};
    use std::io::Read;
    use web_time::Instant;

    #[test]
    fn font_face_sweeps_only_loaded_indices_and_rebuilds_the_outline() {
        let mut data = Vec::new();
        let font = &include_bytes!("../../assets/notosans.subset.ttf.gz")[..];
        flate2::read::DeflateDecoder::new(font).read_to_end(&mut data).unwrap();
        let face = FontFace::new(FontFileData::new(data), 0).unwrap();
        let mut renderer = NullRenderer::new(ViewportDimensions { width: 32, height: 32, scale_factor: 1.0 });
        let mut cursor = 0;
        assert_eq!(face.expire_gpu_cache_step(&mut cursor, 8, Instant::now()), (0, 0));
        let glyph = face.get_glyph('A').unwrap();
        assert!(std::ptr::eq(glyph, face.get_glyph('A').unwrap()));
        let Some(GlyphRenderData::Shape(first)) = glyph.glyph_render_data(&mut renderer) else { panic!() };
        let weak = Arc::downgrade(&first.0);
        let space = face.get_glyph(' ').unwrap();
        assert!(space.glyph_render_data(&mut renderer).is_none());
        assert_eq!(face.loaded_glyphs.borrow().len(), 2);
        let idle = Instant::now() + GPU_CACHE_IDLE;
        assert_eq!(face.expire_gpu_cache_step(&mut cursor, 1, idle), (1, 0));
        assert_eq!(cursor, 1);
        drop(first);
        assert_eq!(face.expire_gpu_cache_step(&mut cursor, 8, idle), (1, 0));
        assert_eq!(cursor, 0);
        assert_eq!(face.expire_gpu_cache_step(&mut cursor, 8, idle), (2, 1));
        assert!(weak.upgrade().is_none());
        assert!(std::ptr::eq(glyph, face.get_glyph('A').unwrap()));
        assert!(glyph.glyph_render_data(&mut renderer).is_some());
        assert_eq!(face.expire_gpu_cache_step(&mut cursor, 8, Instant::now()), (2, 0));
    }
}

/// Convert from a TTF outline, to a flash Drawing.
///
/// Note that the Y axis is flipped. I do not know why, but Flash does this.
impl ttf_parser::OutlineBuilder for GlyphToDrawing<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.draw_command(DrawCommand::MoveTo(Point::new(
            Twips::new(x as i32),
            Twips::new(-y as i32),
        )));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.draw_command(DrawCommand::LineTo(Point::new(
            Twips::new(x as i32),
            Twips::new(-y as i32),
        )));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.draw_command(DrawCommand::QuadraticCurveTo {
            control: Point::new(Twips::new(x1 as i32), Twips::new(-y1 as i32)),
            anchor: Point::new(Twips::new(x as i32), Twips::new(-y as i32)),
        });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.draw_command(DrawCommand::CubicCurveTo {
            control_a: Point::new(Twips::new(x1 as i32), Twips::new(-y1 as i32)),
            control_b: Point::new(Twips::new(x2 as i32), Twips::new(-y2 as i32)),
            anchor: Point::new(Twips::new(x as i32), Twips::new(-y as i32)),
        });
    }

    fn close(&mut self) {
        self.0.close_path();
    }
}

pub struct FontFileData(Arc<dyn AsRef<[u8]>>);

impl FontFileData {
    pub fn new(data: impl AsRef<[u8]> + 'static) -> Self {
        Self(Arc::new(data))
    }

    pub fn new_shared(data: Arc<dyn AsRef<[u8]>>) -> Self {
        Self(data)
    }
}

impl std::ops::Deref for FontFileData {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        self.0.as_ref().as_ref()
    }
}

impl std::fmt::Debug for FontFileData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("FontFileData").field(&"<data>").finish()
    }
}

/// Represents a raw font file (ie .ttf).
///
/// This should be shared and reused where possible, and it's reparsed every
/// time a new glyph is required.
///
/// Parsing of a font is near-free (according to [ttf_parser::Face::parse]),
/// but the storage isn't.
///
/// Font files may contain multiple individual font faces, but those font faces
/// may reuse the same Glyph from the same file. For this reason, glyphs are
/// reused where possible.
#[derive(Debug)]
pub struct FontFace {
    data: FontFileData,
    glyphs: Vec<OnceCell<Option<Glyph>>>,
    loaded_glyphs: RefCell<Vec<usize>>,
    font_index: u32,

    ascender: i32,
    descender: i32,
    leading: i16,
    scale: f32,
    might_have_kerning: bool,
}

impl FontFace {
    pub fn new(data: FontFileData, font_index: u32) -> Result<Self, ttf_parser::FaceParsingError> {
        // TODO: Support font collections

        // We validate that the font is good here, so we can just `.expect()` it later
        let face = ttf_parser::Face::parse(&data, font_index)?;

        let ascender = face.ascender() as i32;
        let descender = -face.descender() as i32;
        let leading = face.line_gap();
        let scale = face.units_per_em() as f32;
        let glyphs = vec![OnceCell::new(); face.number_of_glyphs() as usize];

        // [NA] TODO: This is technically correct for just Kerning, but in practice kerning comes in many forms.
        // We need to support GPOS to do better at this, but that's a bigger change to font rendering as a whole.
        let might_have_kerning = face
            .tables()
            .kern
            .map(|k| {
                k.subtables
                    .into_iter()
                    .any(|sub| sub.horizontal && !sub.has_state_machine)
            })
            .unwrap_or_default();

        Ok(Self {
            data,
            font_index,
            glyphs,
            loaded_glyphs: RefCell::new(Vec::new()),
            ascender,
            descender,
            leading,
            scale,
            might_have_kerning,
        })
    }

    pub fn font_index(&self) -> u32 {
        self.font_index
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn metrics(&self) -> FontMetrics {
        FontMetrics {
            scale: self.scale,
            ascent: self.ascender,
            descent: self.descender,
            leading: self.leading,
        }
    }

    pub fn get_glyph(&self, character: char) -> Option<&Glyph> {
        let face = ttf_parser::Face::parse(&self.data, self.font_index)
            .expect("Font was already checked to be valid");
        if let Some(glyph_id) = face.glyph_index(character) {
            return self.glyphs[glyph_id.0 as usize]
                .get_or_init(|| {
                    let mut drawing = Drawing::new();
                    // TTF uses NonZero
                    drawing.new_fill(
                        Some(FillStyle::Color(Color::WHITE)),
                        Some(FillRule::NonZero),
                    );
                    let glyph = if face
                        .outline_glyph(glyph_id, &mut GlyphToDrawing(&mut drawing))
                        .is_some()
                    {
                        let advance = face.glyph_hor_advance(glyph_id).map_or_else(
                            || drawing.self_bounds(true).width(),
                            |a| Twips::new(a as i32),
                        );
                        Glyph::from_drawing(character, advance, drawing)
                    } else {
                        let advance = Twips::new(face.glyph_hor_advance(glyph_id)? as i32);
                        // If we have advance, then this is either an image, SVG or simply missing (ie whitespace)
                        Glyph::whitespace(character, advance)
                    };
                    self.loaded_glyphs.borrow_mut().push(glyph_id.0 as usize);
                    Some(glyph)
                })
                .as_ref();
        }
        None
    }

    pub(crate) fn expire_gpu_cache_step(
        &self, cursor: &mut usize, budget: usize, now: web_time::Instant,
    ) -> (usize, usize) {
        let loaded = self.loaded_glyphs.borrow();
        let indices = super::glyph_sweep_range(cursor, budget, loaded.len());
        let checked = indices.len();
        let released = loaded[indices].iter().filter(|&&i| {
            self.glyphs[i].get().and_then(Option::as_ref).is_some_and(|g| g.expire_gpu_cache(now))
        }).count();
        (checked, released)
    }

    pub fn has_kerning_info(&self) -> bool {
        self.might_have_kerning
    }

    pub fn get_kerning_offset(&self, left: char, right: char) -> Twips {
        let face = ttf_parser::Face::parse(&self.data, self.font_index)
            .expect("Font was already checked to be valid");

        if let Some(kern) = face.tables().kern
            && let (Some(left_glyph), Some(right_glyph)) =
                (face.glyph_index(left), face.glyph_index(right))
        {
            for subtable in kern.subtables {
                if subtable.horizontal
                    && let Some(value) = subtable.glyphs_kerning(left_glyph, right_glyph)
                {
                    return Twips::new(value as i32);
                }
            }
        }

        Twips::ZERO
    }
}
