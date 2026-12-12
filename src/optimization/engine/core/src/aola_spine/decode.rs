use super::{DecodedAsset, ModelTransformMeta, LoadError, SpineAsset};
use crate::aola_h5_pet::{self, CpuReservation};
use image::{ColorType, DynamicImage, ImageDecoder, codecs::png::PngDecoder};
use std::collections::VecDeque;
use std::io::{self, BufRead, Cursor, Read, Seek, SeekFrom};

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

fn next_chunk<'a>(rest: &mut &'a [u8]) -> Result<&'a [u8], LoadError> {
    let length = rest.get(..4).ok_or_else(|| invalid("Missing PNG chunk"))?;
    let size = u32::from_be_bytes(length.try_into().unwrap()) as usize;
    let (chunk, tail) = size.checked_add(12).and_then(|n| rest.split_at_checked(n))
        .ok_or_else(|| invalid("Truncated PNG chunk"))?;
    *rest = tail;
    Ok(chunk)
}

fn pixel_chunk(kind: &[u8]) -> bool {
    matches!(kind, b"IHDR" | b"PLTE" | b"IDAT" | b"IEND" | b"tRNS")
}

// The slice index is allocated only after reservation. IDAT and skipped metadata are never copied.
struct FilteredPng<'a> {
    parts: Vec<&'a [u8]>,
    index: usize,
    start: u64,
    position: u64,
}

impl<'a> FilteredPng<'a> {
    fn new(png: &'a [u8], count: usize) -> Result<Self, LoadError> {
        let mut parts = Vec::with_capacity(count);
        parts.push(&png[..8]);
        let mut rest = &png[8..];
        loop {
            let chunk = next_chunk(&mut rest)?;
            let kind = &chunk[4..8];
            if pixel_chunk(kind) { parts.push(chunk); }
            if kind == b"IEND" { break; }
        }
        debug_assert_eq!(parts.len(), count);
        Ok(Self { parts, index: 0, start: 0, position: 0 })
    }
}

impl BufRead for FilteredPng<'_> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        while let Some(part) = self.parts.get(self.index) {
            let offset = self.position - self.start;
            if offset < part.len() as u64 { return Ok(&part[offset as usize..]); }
            self.start += part.len() as u64;
            self.index += 1;
        }
        Ok(&[])
    }

    fn consume(&mut self, amount: usize) { self.position += amount as u64; }
}

impl Read for FilteredPng<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = self.fill_buf()?.read(out)?;
        self.consume(n);
        Ok(n)
    }
}

impl Seek for FilteredPng<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let position = match to {
            SeekFrom::Start(pos) => Some(pos),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
            SeekFrom::End(delta) => self.parts.iter().map(|p| p.len() as u64).sum::<u64>().checked_add_signed(delta),
        }.ok_or(io::ErrorKind::InvalidInput)?;
        if position < self.start {
            self.index = 0;
            self.start = 0;
        }
        self.position = position;
        Ok(position)
    }
}

struct PngPlan {
    layout: PageLayout,
    parts: usize,
}

fn png_header(png: &[u8], edge: u32, available: u64) -> Result<PngPlan, LoadError> {
    if png.len() < 33 || !png.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return Err(invalid("Invalid PNG header"));
    }
    let mut crc = flate2::Crc::new();
    crc.update(&png[12..29]);
    if crc.sum().to_be_bytes() != png[29..33] || png[26] != 0 || png[27] != 0 || png[28] > 1 {
        return Err(invalid("Corrupted PNG IHDR"));
    }
    let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
    let (depth, kind) = (png[24], png[25]);
    let mut chunks = &png[33..];
    let mut parts = 2usize; // Signature and IHDR.
    let (mut palette, mut trns) = (0, 0);
    let mut idat = false;
    loop {
        let chunk = next_chunk(&mut chunks)?;
        let len = chunk.len() - 12;
        match &chunk[4..8] {
            b"IDAT" if kind == 3 && palette == 0 => return Err(invalid("Missing PNG PLTE")),
            b"IDAT" => idat = true,
            b"PLTE" if !idat && palette == 0 && (3..=768).contains(&len) && len % 3 == 0 => palette = len,
            b"tRNS" if !idat && trns == 0 && match kind {
                0 => len == 2, 2 => len == 6, 3 => (1..=palette / 3).contains(&len), _ => false,
            } => trns = len,
            b"IEND" if idat && len == 0 => { parts += 1; break; }
            kind if !pixel_chunk(kind) && kind[0] & 0x20 != 0 => continue,
            _ => return Err(invalid("Invalid PNG pixel chunk")),
        }
        parts += 1;
    }

    // image's PNG decoder uses EXPAND: unpack low bit depths and palettes, preserve 16 bits.
    let color = match (kind, depth, trns != 0) {
        (0, 1 | 2 | 4 | 8, false) => ColorType::L8,
        (0, 16, false) => ColorType::L16,
        (0, 1 | 2 | 4 | 8, true) | (4, 8, _) => ColorType::La8,
        (0, 16, true) | (4, 16, _) => ColorType::La16,
        (2, 8, false) | (3, 1 | 2 | 4 | 8, false) => ColorType::Rgb8,
        (2, 16, false) => ColorType::Rgb16,
        (2, 8, true) | (3, 1 | 2 | 4 | 8, true) | (6, 8, _) => ColorType::Rgba8,
        (2, 16, true) | (6, 16, _) => ColorType::Rgba16,
        _ => return Err(invalid("Invalid PNG color type or bit depth")),
    };
    let samples = match kind { 0 | 3 => 1, 2 => 3, 4 => 2, 6 => 4, _ => unreachable!() };
    let row = 1 + (u64::from(width) * samples * u64::from(depth)).div_ceil(8);
    // png 0.18.1 UnfilteringBuffer starts at <=128 KiB, grows in 8 KiB steps,
    // and shifts after max(128 KiB, four rows). Bound live data by the shift
    // threshold, previous/current rows and the 32 KiB inflate lookback.
    let initial = (row * u64::from(height.min(128))).next_multiple_of(256).min(128 * 1024);
    let shift = (4 * row).next_multiple_of(64).max(128 * 1024);
    let window = shift + 2 * row + 32768 + 8192;
    // Adam7 may split one source row across four passes, each with filter/padding.
    let frame = (row + if png[28] == 1 { 7 } else { 0 }).saturating_mul(u64::from(height));
    let request = window.min(frame).saturating_add(8192);
    // Vec doubling, including old and new allocations during growth.
    let stream = 3 * request.max(initial);
    let output_row = u64::from(width) * u64::from(color.bytes_per_pixel());
    // fdeflate 0.3.7: boxed state (header and scalar fields), u32 primary
    // tables, and u16 secondary tables. Each of <=288/32 symbols can start
    // at most one 8/64-entry subtable (15-bit codes, 12/9-bit primaries).
    let inflate = 2048 + 4 * (4096 + 512) + 3 * 2 * (288 * 8 + 32 * 64);
    let tables = palette.max(trns).max(128).next_power_of_two() * 2 + palette + trns
        + if kind == 3 { 1024 } else { 0 };
    let index = parts.checked_mul(size_of::<&[u8]>()).ok_or(LoadError::ExceedsCpuBudget)?;
    let workspace = stream + 6 * row.max(8) + output_row.max(8) + inflate + tables as u64;
    let workspace = workspace.checked_add(index as u64).ok_or(LoadError::ExceedsCpuBudget)?;
    let layout = page_layout(((width, height), color), workspace, edge, available)?;
    Ok(PngPlan { layout, parts })
}

struct PageLayout {
    source: (u32, u32),
    color: ColorType,
    width: u32,
    height: u32,
    output: u64,
    peak: u64,
}

fn decode_page(png: &[u8], pma: bool, edge: u32) -> Result<((u32, u32), DecodedPage), LoadError> {
    let layout = png_header(png, edge, aola_h5_pet::cpu_budget())?;
    decode_png(png, pma, layout, CpuReservation::acquire)
}

fn decode_png(
    png: &[u8], pma: bool, plan: PngPlan, acquire: impl FnOnce(u64) -> Option<CpuReservation>,
) -> Result<((u32, u32), DecodedPage), LoadError> {
    let layout = plan.layout;
    let guard = acquire(layout.peak).ok_or(LoadError::CpuBudget)?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(layout.peak);
    let decoder = PngDecoder::with_limits(FilteredPng::new(png, plan.parts)?, limits).map_err(invalid)?;
    // The decoder may discard a malformed transparency chunk. Never use the wrong pixel budget.
    if decoder.color_type() != layout.color {
        return Err(invalid("PNG transparency differs from header"));
    }
    decode_planned(decoder, pma, layout, guard)
}

fn page_layout(
    ((w, h), color): ((u32, u32), ColorType), workspace: u64, edge: u32, available: u64,
) -> Result<PageLayout, LoadError> {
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
            .ok_or(LoadError::ExceedsCpuBudget)
    };
    let input = bytes(w, h)?;
    let output = bytes(ow, oh)?;
    let raw = (u64::from(w) * u64::from(h)).checked_mul(u64::from(color.bytes_per_pixel()))
        .ok_or(LoadError::ExceedsCpuBudget)?;
    let decode = raw.checked_add(workspace).ok_or(LoadError::ExceedsCpuBudget)?;
    let extra = if color == ColorType::Rgba8 { 0 } else { raw };
    let peak = input
        .checked_add(extra.max(if ow == w && oh == h { 0 } else { output }))
        .map(|conversion| conversion.max(decode))
        .filter(|peak| *peak <= available)
        .ok_or(LoadError::ExceedsCpuBudget)?;
    Ok(PageLayout { source: (w, h), color, width: ow, height: oh, output, peak })
}

fn decode_planned(
    decoder: impl ImageDecoder, pma: bool, layout: PageLayout,
    mut guard: CpuReservation,
) -> Result<((u32, u32), DecodedPage), LoadError> {
    let (w, h) = decoder.dimensions();
    let PageLayout { width: ow, height: oh, output, .. } = layout;
    let mut pixels = if layout.color == ColorType::Rgba8 {
        let len = usize::try_from(decoder.total_bytes()).map_err(|_| LoadError::ExceedsCpuBudget)?;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(len).map_err(|_| LoadError::CpuBudget)?;
        pixels.resize(len, 0);
        decoder.read_image(&mut pixels).map_err(invalid)?;
        pixels
    } else {
        DynamicImage::from_decoder(decoder).map_err(invalid)?.into_rgba8().into_raw()
    };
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
        let mut reduced = Vec::new();
        reduced.try_reserve_exact(output as usize).map_err(|_| LoadError::CpuBudget)?;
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

// Heap allocations in zune-jpeg 0.5.15, in addition to image's decoded pixel buffer.
fn jpeg_frame_workspace(sof: &[u8], progressive: bool, ns: usize) -> Result<u64, LoadError> {
    let width = u64::from(u16::from_be_bytes([sof[3], sof[4]]));
    let height = u64::from(u16::from_be_bytes([sof[1], sof[2]]));
    let components = sof[6..].chunks_exact(3);
    let n = components.len();
    let mut factors = [(1u64, 1u64); 4];
    let (mut h_max, mut v_max) = (1, 1);
    for ((h, v), component) in factors.iter_mut().zip(components) {
        *h = u64::from(component[1] >> 4);
        *v = u64::from(component[1] & 15);
        if !matches!(*h, 1 | 2 | 4) || !(1..=4).contains(v) {
            return Err(invalid("Invalid JPEG sampling factor"));
        }
        h_max = h_max.max(*h);
        v_max = v_max.max(*v);
    }

    let interleaved = h_max > 1 || v_max > 1;
    let mut samples = 0;
    let mut max_stride = 0;
    let mut first_stride = 0;
    let mut running_h = 1;
    for (i, &(h, v)) in factors[..n].iter().enumerate() {
        // setup_component_params computes each stride with the maximum seen so far.
        running_h = running_h.max(h);
        let stride = width.div_ceil(8 * running_h) * h * 8;
        max_stride = max_stride.max(stride);
        if i == 0 { first_stride = stride; }
        if interleaved && (n > 1 || !progressive) {
            // Baseline sets up scanlines before resetting subsampled grayscale.
            let (hs, vs) = (h_max / h, v_max / v);
            let ratio = hs * vs;
            let fix = i != 0 && (h != 1 || v != 1) && (factors[0].0 == 2 || factors[0].1 == 2);
            let dest = stride * ratio * if fix { 16 } else { 8 };
            samples += stride * v * (2 + ratio) + dest; // row, row_up, first_row, upsample_dest
            if (hs, vs) == (2, 1) && stride * v * 16 > dest {
                // worker::upsample resizes the horizontal destination. Include old and new capacity.
                samples += (stride * v * 16).max(2 * dest);
            }
        }
        samples += if n == 1 { width.div_ceil(8) * 64 } else { stride * v * 8 }; // raw_coeff
    }
    if interleaved && n > 1 {
        if !progressive { samples += max_stride * 8; } // decode_mcu_ycbcr_baseline
        if progressive || ns < n { samples += first_stride; } // final IDCT / split baseline
    }
    if progressive || ns < n {
        let blocks: u64 = factors[..n].iter().map(|(h, v)| h * v).sum();
        let mcus = if n == 1 { width.div_ceil(8) * height.div_ceil(8) }
            else { width.div_ceil(8 * h_max) * height.div_ceil(8 * v_max) * blocks };
        samples += mcus * 64;
    }
    // Components owns an inline i32 quantization table, five Vecs and scalar state.
    // 640 bytes bounds each record on both supported pointer widths. Huffman tables,
    // IDCT blocks and worker::color_convert_ycbcr's narrow-row scratch are on the stack.
    Ok(samples * 2 + n as u64 * 640)
}

fn jpeg_layout(bytes: &[u8], edge: u32, budget: u64) -> Result<PageLayout, LoadError> {
    let bad = || invalid("Invalid JPEG frame header");
    let mut rest = bytes.strip_prefix(&[0xff, 0xd8]).ok_or_else(bad)?;
    let mut frame = None;
    let mut first_scan = None;
    let mut entropy = false;
    let mut metadata = 0u64;
    let mut peek = 0;
    loop {
        if entropy {
            // APP segments may occur between scans. Skip stuffed FFs and restart markers.
            let Some(pos) = rest.iter().position(|&b| b == 0xff) else { break };
            rest = &rest[pos..];
        }
        rest = rest.strip_prefix(&[0xff]).ok_or_else(bad)?;
        while rest.first() == Some(&0xff) { rest = &rest[1..]; }
        let (&marker, segment) = rest.split_first().ok_or_else(bad)?;
        rest = segment;
        if entropy && matches!(marker, 0 | 0xd0..=0xd7) { continue; }
        entropy = false;
        if marker == 0xd9 { break; }
        if marker == 0x01 { continue; }
        if matches!(marker, 0 | 0xd0..=0xd8) { return Err(bad()); }
        let length = segment.get(..2).ok_or_else(bad)?;
        let length = usize::from(u16::from_be_bytes(length.try_into().unwrap()));
        let data = segment.get(2..length).ok_or_else(bad)?;
        rest = &segment[length..];
        match marker {
            0xc0..=0xc2 => {
                if frame.is_some() || data.len() < 6 || !matches!(data[5], 1 | 3 | 4)
                    || data.len() != 6 + 3 * usize::from(data[5]) { return Err(bad()); }
                frame = Some((data, marker == 0xc2));
            }
            0xda => {
                let (sof, _) = frame.ok_or_else(bad)?;
                let ns = *data.first().ok_or_else(bad)?;
                if !(1..=sof[5]).contains(&ns) || length != 6 + 2 * usize::from(ns) { return Err(bad()); }
                first_scan.get_or_insert(usize::from(ns));
                entropy = true;
            }
            0xe1 | 0xe2 | 0xed => {
                // Bound retained EXIF/XMP, ICC/MPF/gain-map and IPTC payloads. Extended
                // XMP can coexist with its assembled copy. Four 64-byte records per
                // segment bound chunk-vector growth/reallocation and sorting scratch.
                let len = data.len() as u64;
                metadata = metadata.saturating_add(2 * len + 256);
                peek = peek.max(len.max(8));
            }
            0xee => peek = peek.max(8), // Adobe signature
            _ => {}
        }
    }
    let (sof, progressive) = frame.ok_or_else(bad)?;
    let ns = first_scan.ok_or_else(bad)?;
    let buffers = jpeg_frame_workspace(sof, progressive, ns)?;
    // Cursor::read_to_end copies the compressed file. ZReader::peek_at retains its
    // largest scratch buffer (allow old + doubled capacity on growth). read_image
    // drops both decoders before the RGB -> RGBA conversion in decode_planned.
    let workspace = (bytes.len() as u64).saturating_add(metadata)
        .saturating_add(3 * peek).saturating_add(buffers);
    let height = u32::from(u16::from_be_bytes([sof[1], sof[2]]));
    let width = u32::from(u16::from_be_bytes([sof[3], sof[4]]));
    let color = if sof[5] == 1 { ColorType::L8 } else { ColorType::Rgb8 };
    page_layout(((width, height), color), workspace, edge, budget)
}

fn decode_jpeg(bytes: &[u8], edge: u32, budget: u64) -> Result<((u32, u32), DecodedPage), LoadError> {
    let layout = jpeg_layout(bytes, edge, budget)?;
    let guard = CpuReservation::acquire(layout.peak).ok_or(LoadError::CpuBudget)?;
    let decoder = image::codecs::jpeg::JpegDecoder::new(Cursor::new(bytes)).map_err(invalid)?;
    if (decoder.dimensions(), decoder.color_type()) != (layout.source, layout.color) {
        return Err(invalid("JPEG decoder disagrees with frame header"));
    }
    decode_planned(decoder, false, layout, guard)
}

pub fn decode_static_poster_with_meta(bytes: &[u8], meta: ModelTransformMeta) -> Result<DecodedAsset, LoadError> {
    let edge = aola_h5_pet::texture_edge();
    let ((w, h), page) = match image::guess_format(bytes).map_err(invalid)? {
        image::ImageFormat::Png => decode_page(bytes, false, edge)?,
        image::ImageFormat::Jpeg => decode_jpeg(bytes, edge, aola_h5_pet::cpu_budget())?,
        _ => return Err(invalid("Expected PNG or JPEG poster")),
    };
    let model = SpineAsset::static_poster(w, h)?;
    Ok(DecodedAsset { model, pages: VecDeque::from([page]), meta: meta.clamped() })
}

pub fn decode_spine(json: &[u8], atlas: &str, pngs: &[Vec<u8>]) -> Result<DecodedAsset, LoadError> {
    decode_spine_with_meta(json, atlas, pngs, ModelTransformMeta::default())
}

pub fn decode_spine_with_meta(json: &[u8], atlas: &str, pngs: &[Vec<u8>], meta: ModelTransformMeta) -> Result<DecodedAsset, LoadError> {
    decode_spine_with_budget(json, atlas, pngs, meta, aola_h5_pet::texture_edge(), aola_h5_pet::cpu_budget(), CpuReservation::acquire)
}

pub(super) fn decode_spine_with_budget(
    json: &[u8], atlas: &str, pngs: &[Vec<u8>], meta: ModelTransformMeta, edge: u32, budget: u64,
    acquire: impl Fn(u64) -> Option<CpuReservation>,
) -> Result<DecodedAsset, LoadError> {
    let flags = page_pma(atlas);
    if flags.is_empty() || flags.len() != pngs.len() {
        return Err(invalid("Atlas page count mismatch"));
    }
    // Previous RGBA outputs stay reserved while the next page is converted or downscaled.
    let mut available = budget;
    let mut layouts = Vec::with_capacity(pngs.len());
    for png in pngs {
        let plan = png_header(png, edge, available)?;
        available -= plan.layout.output;
        layouts.push(plan);
    }
    let mut dims = Vec::new();
    let mut pages = VecDeque::new();
    for ((png, pma), layout) in pngs.iter().zip(flags).zip(layouts) {
        let (size, page) = decode_png(png, pma, layout, &acquire)?;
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
    fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(data);
        png.extend((data.len() as u32).to_be_bytes());
        png.extend(kind);
        png.extend(data);
        png.extend(crc.sum().to_be_bytes());
    }

    fn compressed(data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn one_pixel_png(kind: u8, depth: u8, transparency: bool, profile: &[u8]) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        chunk(&mut png, b"IHDR", &[0,0,0,1, 0,0,0,1, depth,kind,0,0,0]);
        if !profile.is_empty() {
            let mut iccp = b"profile\0\0".to_vec();
            iccp.extend(compressed(profile));
            chunk(&mut png, b"iCCP", &iccp);
        }
        if kind == 3 {
            chunk(&mut png, b"PLTE", &[0, 0, 0]);
        }
        if transparency {
            let len = match kind { 0 => 2, 2 => 6, 3 => 1, _ => unreachable!() };
            chunk(&mut png, b"tRNS", &vec![0; len]);
        }
        let channels = match kind { 0 | 3 => 1, 2 => 3, 4 => 2, 6 => 4, _ => unreachable!() };
        let row_bytes = (channels * usize::from(depth)).div_ceil(8);
        chunk(&mut png, b"IDAT", &compressed(&vec![0; 1 + row_bytes]));
        chunk(&mut png, b"IEND", &[]);
        png
    }

    #[test]
    fn png_preflight_matches_decoder_expansion() {
        for (kind, depths) in [(0, &[1, 2, 4, 8, 16][..]), (2, &[8, 16]),
                               (3, &[1, 2, 4, 8]), (4, &[8, 16]), (6, &[8, 16])] {
            for &depth in depths {
                for &trns in if kind <= 3 { &[false, true][..] } else { &[false] } {
                    let png = one_pixel_png(kind, depth, trns, &[]);
                    let decoder = PngDecoder::new(Cursor::new(&png)).unwrap();
                    let plan = png_header(&png, 4096, u64::MAX).unwrap();
                    assert_eq!((plan.layout.source, plan.layout.color), (decoder.dimensions(), decoder.color_type()));
                    assert_eq!(plan.layout.output, 4);
                    assert!(plan.layout.peak > decoder.total_bytes());
                    let page = decode_png(&png, false, plan, CpuReservation::acquire).unwrap().1;
                    assert_eq!(page.rgba, [0, 0, 0, if trns || kind == 4 || kind == 6 { 0 } else { 255 }]);
                }
            }
        }
    }

    #[test]
    fn large_png_metadata_is_skipped_at_the_reserved_peak() {
        let plain = one_pixel_png(6, 8, false, &[]);
        let mut png = one_pixel_png(6, 8, false, &vec![0; 9 * 1024 * 1024]);
        let pixels = png.split_off(33);
        let mut text = vec![b'A'; 9 * 1024 * 1024];
        text[..4].copy_from_slice(b"key\0");
        chunk(&mut png, b"tEXt", &text);
        png.extend(pixels);
        let peak = png_header(&plain, 4096, u64::MAX).unwrap().layout.peak;
        assert!(peak < 128 * 1024);
        for budget in [0, peak - 1] {
            let result = decode_spine_with_budget(&[], "page.png", std::slice::from_ref(&png),
                ModelTransformMeta::default(), 1, budget, |_| panic!("preflight must reject before reservation"));
            assert!(matches!(result, Err(LoadError::ExceedsCpuBudget)));
        }
        let plan = png_header(&png, 4096, peak).unwrap();
        let mut stream = FilteredPng::new(&png, plan.parts).unwrap();
        let mut visible = Vec::new();
        stream.read_to_end(&mut visible).unwrap();
        assert_eq!(visible, plain);
        assert_eq!(stream.seek(SeekFrom::End(-12)).unwrap(), (plain.len() - 12) as u64);
        assert_eq!(stream.fill_buf().unwrap(), &plain[plain.len() - 12..]);
        stream.seek(SeekFrom::Start(8)).unwrap();
        assert_eq!(stream.fill_buf().unwrap(), &plain[8..33]);
        let page = decode_png(&png, false, plan, |bytes| {
            assert_eq!(bytes, peak);
            CpuReservation::acquire(bytes)
        }).unwrap().1;
        assert_eq!(page.rgba, [0; 4]);
    }

    #[test]
    fn corrupt_ihdr_precedes_even_a_zero_budget() {
        for index in [16, 29, 26, 27, 28] {
            let mut png = one_pixel_png(6, 8, false, &[]);
            png[index] ^= 0x40;
            if (26..=28).contains(&index) {
                let mut crc = flate2::Crc::new();
                crc.update(&png[12..29]);
                png[29..33].copy_from_slice(&crc.sum().to_be_bytes());
            }
            let result = decode_spine_with_budget(&[], "page.png", &[png],
                ModelTransformMeta::default(), 1, 0, |_| panic!("unexpected reservation"));
            assert!(matches!(result, Err(LoadError::InvalidAsset(message)) if message == "Corrupted PNG IHDR"));
        }
    }

    #[test]
    fn invalid_indexed_palette_precedes_even_a_zero_budget() {
        let indexed = one_pixel_png(3, 8, false, &[]);
        for len in [None, Some(0), Some(2), Some(771)] {
            let mut png = indexed[..33].to_vec();
            if let Some(len) = len { chunk(&mut png, b"PLTE", &vec![0; len]); }
            png.extend_from_slice(&indexed[48..]); // skip original three-byte PLTE
            assert!(matches!(png_header(&png, 1, 0), Err(LoadError::InvalidAsset(_))));
        }
    }

    #[test]
    fn split_sequential_jpeg_reserves_the_full_frame_until_final_idct() {
        let jpeg = include_bytes!("sequential-split-420.jpg");
        let sof = jpeg.windows(2).position(|m| m == [0xff, 0xc0]).unwrap();
        let sos = jpeg.windows(2).position(|m| m == [0xff, 0xda]).unwrap();
        assert_eq!((jpeg[sof + 9], jpeg[sos + 4]), (3, 1));
        // Same component buffers as the progressive fixture plus the baseline 8-stride scratch.
        let peak = 459 + 1536 + 4864 + 64 + 512 + 3 * 640 + jpeg.len() as u64;
        for marker in [0xc0, 0xc1] {
            let mut sequential = jpeg.to_vec();
            sequential[sof + 1] = marker;
            assert!(matches!(decode_jpeg(&sequential, 4096, peak - 1), Err(LoadError::ExceedsCpuBudget)));
            assert_eq!(jpeg_layout(&sequential, 4096, peak).unwrap().peak, peak);
            let (_, page) = decode_jpeg(&sequential, 4096, peak).unwrap();
            let reference = image::load_from_memory(&sequential).unwrap().into_rgba8();
            assert_eq!(page.rgba, reference.into_raw());
        }
        // The same coefficients in a single baseline scan use only one MCU row.
        let single = include_bytes!("sequential-420.jpg");
        let single_peak = 459 + 4864 + 512 + 3 * 640 + single.len() as u64;
        assert_eq!(jpeg_layout(single, 4096, single_peak).unwrap().peak, single_peak);
        assert!(matches!(decode_jpeg(single, 4096, single_peak - 1), Err(LoadError::ExceedsCpuBudget)));
        let page = decode_jpeg(single, 4096, single_peak).unwrap().1;
        assert!(page.rgba.chunks_exact(4).all(|pixel| pixel == [42, 79, 121, 255]));

        for (length, ns) in [(8, 0), (8, 4), (7, 1), (10, 1)] {
            let mut corrupt = jpeg.to_vec();
            corrupt[sos + 3] = length;
            corrupt[sos + 4] = ns;
            assert!(matches!(decode_jpeg(&corrupt, 4096, 0), Err(LoadError::InvalidAsset(_))));
        }
    }

    #[test]
    fn jpeg_copy_and_metadata_participate_in_decode_reservation() {
        let jpeg = include_bytes!("progressive-420.jpg");
        let plain = jpeg_layout(jpeg, 4096, u64::MAX).unwrap().peak;
        let mut payload = b"Exif\0\0II\x2a\0\x08\0\0\0\0\0\0\0\0\0".to_vec();
        payload.resize(16 * 1024, 0);
        let len = payload.len() as u64;
        // COM only enlarges the compressed copy. APP1 also needs retained and peek buffers,
        // including when placed just before the second SOS.
        let second_sos = jpeg.windows(2).enumerate().filter(|(_, b)| *b == [0xff, 0xda])
            .nth(1).unwrap().0;
        for (marker, at, extra) in [(0xfe, 2, 0), (0xe1, 2, 5 * len + 256),
                                    (0xe1, second_sos, 5 * len + 256)] {
            let mut annotated = jpeg[..at].to_vec();
            annotated.extend_from_slice(&[0xff, marker]);
            annotated.extend_from_slice(&((len + 2) as u16).to_be_bytes());
            annotated.extend_from_slice(&payload);
            annotated.extend_from_slice(&jpeg[at..]);
            let peak = plain + len + 4 + extra;
            assert_eq!(jpeg_layout(&annotated, 4096, peak).unwrap().peak, peak);
            assert!(matches!(decode_jpeg(&annotated, 4096, peak - 1), Err(LoadError::ExceedsCpuBudget)));
            let (_, expected) = decode_jpeg(jpeg, 4096, plain).unwrap();
            assert_eq!(decode_jpeg(&annotated, 4096, peak).unwrap().1.rgba, expected.rgba);
        }
    }

    #[test]
    fn progressive_jpeg_reserves_padded_coefficients_during_decode() {
        let jpeg = include_bytes!("progressive-420.jpg");
        // 17x9, 4:2:0: two 16x16 MCUs, each with 4 Y, 1 Cb and 1 Cr blocks.
        // RGB output, coefficients, raw MCU row, upsampling rows/destinations, scratch,
        // component records and image's compressed copy, respectively.
        let peak = 459 + 1536 + 1536 + 3328 + 64 + 3 * 640 + jpeg.len() as u64;
        for edge in [2, 4096] {
            assert!(matches!(decode_jpeg(jpeg, edge, peak - 1), Err(LoadError::ExceedsCpuBudget)));
            assert_eq!(jpeg_layout(jpeg, edge, peak).unwrap().peak, peak);
            let (size, page) = decode_jpeg(jpeg, edge, peak).unwrap();
            assert_eq!(size, (17, 9));
            assert!(page.rgba.chunks_exact(4).all(|p| p[3] == 255 && p[0] < p[1] && p[1] < p[2]));
        }
        // Change only the SOF for a header-only 4096-square 4:4:4 boundary test.
        let mut large = jpeg.to_vec();
        let sof = large.windows(2).position(|m| m == [0xff, 0xc2]).unwrap();
        large[sof + 5..sof + 9].copy_from_slice(&[16, 0, 16, 0]);
        large[sof + 11] = 0x11;
        assert_eq!(jpeg_layout(&large, 4096, u64::MAX).unwrap().peak, (144 << 20) + 3 * 4096 * 8 * 2 + 3 * 640 + jpeg.len() as u64);
    }

    #[test]
    fn cumulative_peak_is_checked_before_decoding_and_contention_can_retry() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static POOL: AtomicU64 = AtomicU64::new(0);
        // Put the larger decoding workspace second so the retained first output sets the boundary.
        let mut rgba = Cursor::new(Vec::new());
        image::RgbaImage::new(1, 1).write_to(&mut rgba, image::ImageFormat::Png).unwrap();
        let mut rgb = Cursor::new(Vec::new());
        image::RgbImage::new(1, 1).write_to(&mut rgb, image::ImageFormat::Png).unwrap();
        let pages = [rgb.into_inner(), rgba.into_inner()];
        let budget = 4 + png_header(&pages[1], 1, u64::MAX).unwrap().layout.peak;
        let atlas = super::super::tests::ATLAS;
        let json = super::super::tests::skeleton("3.8.99");
        let result = decode_spine_with_budget(&json, atlas, &pages, ModelTransformMeta::default(),
            aola_h5_pet::texture_edge(), budget - 1, |_| panic!("no page should be reserved before the entire group fits"));
        assert!(matches!(result, Err(LoadError::ExceedsCpuBudget)));

        let decode = || decode_spine_with_budget(&json, atlas, &pages, ModelTransformMeta::default(),
            aola_h5_pet::texture_edge(), budget, |bytes| CpuReservation::from_pool(&POOL, bytes, budget));
        let competitor = CpuReservation::from_pool(&POOL, 1, budget).unwrap();
        assert!(matches!(decode(), Err(LoadError::CpuBudget)));
        assert_eq!(POOL.load(Ordering::Acquire), 1);
        drop(competitor);
        assert_eq!(decode().unwrap().pages.len(), 2);
    }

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
