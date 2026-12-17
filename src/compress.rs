use imagequant::RGBA;
use png::{BitDepth, ColorType};
use std::{collections::HashSet, error::Error, io::Cursor};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const CHUNK_OVERHEAD: usize = 12;
const MAX_PALETTE_COLORS: usize = 256;
const MAX_ALPHA_STEP: u8 = 8;

pub(crate) enum Outcome {
    Compressed(Vec<u8>, &'static str),
    Unchanged(&'static str),
}

// Over black, the visible RGB is the premultiplied color. Over white, add 255 - alpha.
// For each channel, these endpoints bound the error on all solid backgrounds.
fn composite(p: RGBA, premultiplied: bool) -> [i16; 6] {
    let channel = |v: u8| {
        if premultiplied {
            i16::from(v)
        } else {
            ((u16::from(v) * u16::from(p.a) + 127) / 255) as i16
        }
    };
    let [r, g, b] = [p.r, p.g, p.b].map(channel);
    let white = 255 - i16::from(p.a);
    [r, g, b, r + white, g + white, b + white]
}

// Follow smooth runs in both directions so separate sprites cannot form one
// gradient, and slow fades can extend past a single error-measurement tile.
fn has_alpha_gradient(source: &[RGBA], width: usize) -> bool {
    let height = source.len() / width;
    for (lines, length, stride, across) in [(height, width, 1, width), (width, height, width, 1)] {
        let mut area = 0;
        for line in 0..lines {
            let (mut run, mut low, mut high) = (0, 255, 0);
            for pos in 0..length {
                let i = line * across + pos * stride;
                let a = source[i].a;
                // A thin antialiased edge may be smooth along one axis only.
                let sharp = |j: usize| a.abs_diff(source[j].a) > MAX_ALPHA_STEP;
                let smooth = (1..255).contains(&a)
                    && (line == 0 || !sharp(i - across))
                    && (line + 1 == lines || !sharp(i + across));
                if !smooth || (run > 0 && sharp(i - stride)) {
                    (run, low, high) = (0, 255, 0);
                }
                if !smooth {
                    continue;
                }
                let counted = run >= 8 && high - low >= 8;
                run += 1;
                low = low.min(a);
                high = high.max(a);
                if run >= 8 && high - low >= 8 {
                    area += if counted { 1 } else { run };
                    if area >= 256 {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn damages_gradient(
    source: &[RGBA],
    width: usize,
    palette: &[RGBA],
    indices: &[u8],
    premultiplied: bool,
) -> bool {
    const TILE: usize = 16;
    let height = source.len() / width;
    let original = |i: usize| composite(source[i], premultiplied);
    let error = |i: usize| {
        let a = original(i);
        let b = composite(palette[indices[i] as usize], premultiplied);
        std::array::from_fn::<_, 6, _>(|k| a[k] - b[k])
    };
    let distance = |a: [i16; 6], b: [i16; 6]| {
        (0..6)
            .map(|k| i32::from(a[k].abs_diff(b[k])))
            .max()
            .unwrap()
    };
    // Test locally so unrelated sprites cannot dilute the error of a small glow.
    for y in (0..height).step_by(TILE) {
        for x in (0..width).step_by(TILE) {
            let (mut count, mut energy, mut steps, mut jumps) = (0, 0, 0, 0);
            for row in y..(y + TILE).min(height) {
                for col in x..(x + TILE).min(width) {
                    let i = row * width + col;
                    let a = source[i].a;
                    if a == 0 {
                        continue;
                    }
                    let left = if col > 0 { i - 1 } else { i };
                    let up = if row > 0 { i - width } else { i };
                    let right = if col + 1 < width { i + 1 } else { i };
                    let down = if row + 1 < height { i + width } else { i };
                    // Exclude sharp details and antialiased outlines.
                    let pixel = original(i);
                    if [left, up, right, down].iter().any(|&j| {
                        a.abs_diff(source[j].a) > MAX_ALPHA_STEP
                            || distance(pixel, original(j)) > 12
                    }) {
                        continue;
                    }
                    let delta = error(i);
                    energy += distance(delta, [0; 6]).pow(2);
                    for j in [left, up] {
                        let step = distance(delta, error(j));
                        steps += step * step;
                        jumps += i32::from(step > 12);
                    }
                    count += 1;
                }
            }
            // Opaque centers of flares can also band. Limit RMS color error to
            // 5 and RMS change in adjacent steps to 6 on the 8-bit scale.
            // A single contour crossing a tile can be visible even with low RMS.
            if count >= 64
                && (energy > count * 5 * 5 || steps > count * 2 * 6 * 6 || jumps * 16 >= count)
            {
                return true;
            }
        }
    }
    false
}

// For straight alpha, halving opacity halves the visible RGB error.
fn reduce_precision(p: RGBA, premultiplied: bool) -> [u8; 4] {
    let round = |v: u8, step: u16| ((u16::from(v) + step / 2) / step * step).min(255) as u8;
    let a = match p.a {
        0 => return [p.r, p.g, p.b, 0],
        255 => 255,
        a => round(a, 4).clamp(1, 254),
    };
    let step = match a {
        _ if premultiplied => 4,
        0..=31 => 32,
        32..=63 => 16,
        64..=127 => 8,
        _ => 4,
    };
    let channel = |c| {
        let v = round(c, step);
        if premultiplied { v.min(a) } else { v }
    };
    [channel(p.r), channel(p.g), channel(p.b), a]
}

fn soften_isolated_dots(source: &[RGBA], width: usize, palette: &[RGBA], indices: &mut [u8]) {
    let height = indices.len() / width;
    if width < 3 || height < 3 {
        return;
    }
    let before = indices.to_vec();
    let rgb_error = |a: RGBA, b: RGBA| {
        i32::from(a.r.abs_diff(b.r)).pow(2)
            + i32::from(a.g.abs_diff(b.g)).pow(2)
            + i32::from(a.b.abs_diff(b.b)).pow(2)
    };
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let i = y * width + x;
            let original = source[i];
            if original.a != 255 || palette[before[i] as usize].a != 255 {
                continue;
            }
            let around = [i - width, i - 1, i + 1, i + width];
            let neighbors = around.map(|j| before[j]);
            // A three-of-four majority must include either of the first two neighbors.
            let Some(candidate) = neighbors[..2]
                .iter()
                .copied()
                .find(|&n| n != before[i] && neighbors.iter().filter(|&&v| v == n).count() >= 3)
            else {
                continue;
            };
            let color = palette[candidate as usize];
            if color.a != 255
                || rgb_error(original, color) > rgb_error(original, palette[before[i] as usize])
            {
                continue;
            }
            let smooth = around.iter().all(|&j| {
                let p = source[j];
                p.a == 255
                    && p.r
                        .abs_diff(original.r)
                        .max(p.g.abs_diff(original.g))
                        .max(p.b.abs_diff(original.b))
                        <= 8
            });
            if smooth {
                indices[i] = candidate;
            }
        }
    }
}

fn has_protected_metadata(mut chunks: &[u8]) -> Result<bool> {
    // Preserve metadata with rendering semantics we cannot reproduce in indexed color.
    loop {
        let header = chunks.get(..8).ok_or("truncated PNG chunk header")?;
        let len = u32::from_be_bytes(header[..4].try_into()?) as usize;
        let end = len
            .checked_add(CHUNK_OVERHEAD)
            .ok_or("invalid PNG chunk length")?;
        let remaining = chunks.get(end..).ok_or("truncated PNG chunk")?;
        let kind = &header[4..];
        if kind == b"IEND" {
            return Ok(false);
        }
        if !matches!(
            kind,
            b"IHDR"
                | b"PLTE"
                | b"tRNS"
                | b"IDAT"
                | b"gAMA"
                | b"cHRM"
                | b"sRGB"
                | b"pHYs"
                | b"tEXt"
                | b"iTXt"
                | b"zTXt"
        ) {
            return Ok(true);
        }
        chunks = remaining;
    }
}

pub(crate) fn compress(data: &[u8]) -> Result<Outcome> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info()?;
    let info = reader.info();
    if info.animation_control.is_some() || info.bit_depth == BitDepth::Sixteen {
        return Ok(Outcome::Unchanged("animation or 16-bit"));
    }
    if has_protected_metadata(&data[8..])? {
        return Ok(Outcome::Unchanged("protected metadata"));
    }
    let (srgb, gamma, chroma, dims) =
        (info.srgb, info.gama_chunk, info.chrm_chunk, info.pixel_dims);
    let mut raw = vec![0; reader.output_buffer_size().ok_or("image too large")?];
    let frame = reader.next_frame(&mut raw)?;
    reader.finish()?;
    let samples = raw[..frame.buffer_size()].chunks_exact(frame.color_type.samples());
    let size_limit = data.len() - data.len().div_ceil(10);
    let options = oxipng::Options {
        optimize_alpha: false,
        ..oxipng::Options::from_preset(4)
    };
    let lossless = || -> Result<Outcome> {
        let optimized = oxipng::optimize_from_memory(data, &options)?;
        Ok(if optimized.len() <= size_limit {
            Outcome::Compressed(optimized, "lossless")
        } else {
            Outcome::Unchanged("lossless savings below 10%")
        })
    };
    // EXPAND resolves palettes and transparency, so each distinct sample is a distinct color.
    let mut colors = HashSet::with_capacity(MAX_PALETTE_COLORS);
    if samples.clone().all(|pixel| {
        colors.insert(pixel);
        colors.len() <= MAX_PALETTE_COLORS
    }) {
        return lossless();
    }
    let transparent_black = RGBA::new(0, 0, 0, 0);
    let mut has_transparent = false;
    let mut has_semitransparent = false;
    let mut all_transparent_black = true;
    let mut within_alpha = true;
    let pixels: Vec<_> = samples
        .map(|p| match p {
            [r, g, b, a] => RGBA::new(*r, *g, *b, *a),
            [r, g, b] => RGBA::new(*r, *g, *b, 255),
            [g, a] => RGBA::new(*g, *g, *g, *a),
            [g] => RGBA::new(*g, *g, *g, 255),
            _ => unreachable!(),
        })
        .inspect(|p| {
            if p.a == 0 {
                has_transparent = true;
                all_transparent_black &= *p == transparent_black;
            } else if p.a != 255 {
                has_semitransparent = true;
            }
            within_alpha &= p.r.max(p.g).max(p.b) <= p.a;
        })
        .collect();
    let width = frame.width as usize;
    let gradient = has_semitransparent && has_alpha_gradient(&pixels, width);
    // A second palette pass on a reduced-precision image can compound the loss.
    if gradient
        && pixels
            .iter()
            .all(|&p| reduce_precision(p, within_alpha) == [p.r, p.g, p.b, p.a])
    {
        return lossless();
    }
    let protect_black = has_transparent && all_transparent_black;
    let mut attr = imagequant::new();
    attr.set_speed(1)?;
    attr.set_quality(60, 99)?;
    let mut image = attr.new_image_borrowed(
        &pixels,
        width,
        frame.height as usize,
        gamma.map_or(0., |g| f64::from(g.into_value())),
    )?;
    if protect_black {
        image.add_fixed_color(transparent_black)?;
    }
    let mut quant = match attr.quantize(&mut image) {
        Err(imagequant::Error::QualityTooLow) => {
            return Ok(Outcome::Unchanged("quality floor"));
        }
        other => other?,
    };
    quant.set_dithering_level(0.44)?;
    let (mut palette, mut indices) = quant.remapped(&mut image)?;
    // imagequant may assign nonzero RGB to transparent entries and dither away rare zeros.
    for p in &mut palette {
        if protect_black && p.a == 0 {
            *p = transparent_black;
        } else if within_alpha {
            p.r = p.r.min(p.a);
            p.g = p.g.min(p.a);
            p.b = p.b.min(p.a);
        }
    }
    if protect_black {
        let Some(black_index) = palette.iter().position(|p| p.a == 0) else {
            return Ok(Outcome::Unchanged("no transparent palette entry"));
        };
        for (p, index) in pixels.iter().zip(&mut indices) {
            if p.a == 0 {
                *index = black_index as u8;
            }
        }
    }
    soften_isolated_dots(&pixels, width, &palette, &mut indices);
    let reduce = gradient && damages_gradient(&pixels, width, &palette, &indices, within_alpha);
    let mut encoded = Vec::new();
    let mut enc = png::Encoder::new(&mut encoded, frame.width, frame.height);
    enc.set_depth(BitDepth::Eight);
    enc.set_compression(png::Compression::High);
    if let Some(s) = srgb {
        enc.set_source_srgb(s)
    } else {
        if let Some(g) = gamma {
            enc.set_source_gamma(g)
        }
        if let Some(c) = chroma {
            enc.set_source_chromaticities(c)
        }
    }
    enc.set_pixel_dims(dims);
    let (samples, mode) = if reduce {
        enc.set_color(ColorType::Rgba);
        let rgba: Vec<_> = pixels
            .iter()
            .flat_map(|&p| reduce_precision(p, within_alpha))
            .collect();
        (rgba, "reduced precision")
    } else {
        enc.set_color(ColorType::Indexed);
        enc.set_filter(png::Filter::NoFilter);
        enc.set_palette(
            palette
                .iter()
                .flat_map(|p| [p.r, p.g, p.b])
                .collect::<Vec<_>>(),
        );
        if let Some(last) = palette.iter().rposition(|p| p.a != 255) {
            enc.set_trns(palette[..=last].iter().map(|p| p.a).collect::<Vec<_>>());
        }
        (indices, "quantized")
    };
    let mut writer = enc.write_header()?;
    writer.write_image_data(&samples)?;
    writer.finish()?;
    // A minor size win is rarely worth a lossy rewrite of an already efficient PNG.
    if !gradient && encoded.len() > size_limit {
        return Ok(Outcome::Unchanged("savings below 10%"));
    }
    let optimized = oxipng::optimize_from_memory(&encoded, &options)?;
    if optimized.len() < encoded.len() {
        encoded = optimized;
    }
    // A smooth ramp may compress better with lossless PNG filters than with dithering.
    if gradient {
        let exact = lossless()?;
        let size = match &exact {
            Outcome::Compressed(bytes, _) => bytes.len(),
            Outcome::Unchanged(_) => data.len(),
        };
        if encoded.len() > size - size.div_ceil(10) {
            return Ok(exact);
        }
    }
    Ok(Outcome::Compressed(encoded, mode))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn judges_the_visible_result_of_a_slow_fade_on_white() {
        // Black pixels hide all alpha errors on a black background.
        let palette: Vec<_> = (0..=255).map(|a| RGBA::new(0, 0, 0, a)).collect();
        let slow: Vec<_> = (0..256 * 16).map(|i| palette[32 + i % 256 / 4]).collect();
        assert!(has_alpha_gradient(&slow, 256));
        let source: Vec<_> = (0..64 * 16).map(|i| palette[32 + i % 64]).collect();
        let damaged = |map: fn(usize, u8) -> u8| {
            let indices: Vec<_> = source
                .iter()
                .enumerate()
                .map(|(i, p)| map(i, p.a))
                .collect();
            damages_gradient(&source, 64, &palette, &indices, true)
        };
        // Fewer levels can preserve the appearance. A bias, fine checkerboard
        // noise or a sharp step in a long ramp must still be caught.
        assert!(!damaged(|_, a| (a + 2) / 4 * 4));
        assert!(damaged(|_, a| a + 7));
        assert!(damaged(|i, a| if (i + i / 64) % 2 == 0 {
            a - 4
        } else {
            a + 4
        }));
        assert!(damaged(|_, a| (a + 8) / 16 * 16));
    }

    #[test]
    fn detects_damage_in_a_small_part_of_an_atlas() {
        let palette: Vec<_> = (0..=255).map(|a| RGBA::new(255, 255, 255, a)).collect();
        let mut indices: Vec<_> = (0..64 * 48).map(|i| (i % 64 + 16) as u8).collect();
        let source: Vec<_> = indices.iter().map(|&i| palette[i as usize]).collect();
        for row in indices.chunks_exact_mut(64).take(8) {
            for index in &mut row[..12] {
                *index += 12;
            }
        }
        assert!(damages_gradient(&source, 64, &palette, &indices, false));
    }

    #[test]
    fn rounding_preserves_alpha_endpoints_and_premultiplication() {
        for a in 0..=255 {
            let [r, g, b, alpha] = reduce_precision(RGBA::new(a, a / 2, a / 3, a), true);
            assert!(r.max(g).max(b) <= alpha);
            assert_eq!(a == 0, alpha == 0);
            assert_eq!(a == 255, alpha == 255);
            assert!(a.abs_diff(alpha) <= 2);
        }
        assert_eq!(
            reduce_precision(RGBA::new(12, 21, 103, 0), false),
            [12, 21, 103, 0]
        );
    }
}
