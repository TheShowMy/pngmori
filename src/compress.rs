use imagequant::RGBA;
use png::{BitDepth, ColorType};
use std::{collections::HashSet, error::Error, io::Cursor};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const CHUNK_OVERHEAD: usize = 12;
const MAX_PALETTE_COLORS: usize = 256;

pub(crate) enum Outcome {
    Compressed(Vec<u8>, &'static str),
    Unchanged(&'static str),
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
    // EXPAND resolves palettes and transparency, so each distinct sample is a distinct color.
    let mut colors = HashSet::with_capacity(MAX_PALETTE_COLORS);
    if samples.clone().all(|pixel| {
        colors.insert(pixel);
        colors.len() <= MAX_PALETTE_COLORS
    }) {
        let optimized = oxipng::optimize_from_memory(data, &options)?;
        return Ok(if optimized.len() <= size_limit {
            Outcome::Compressed(optimized, "lossless")
        } else {
            Outcome::Unchanged("lossless savings below 10%")
        });
    }
    let transparent_black = RGBA::new(0, 0, 0, 0);
    let mut has_transparent = false;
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
            }
            within_alpha &= p.r.max(p.g).max(p.b) <= p.a;
        })
        .collect();
    let protect_black = has_transparent && all_transparent_black;
    let mut attr = imagequant::new();
    attr.set_speed(1)?;
    attr.set_quality(60, 99)?;
    let mut image = attr.new_image_borrowed(
        &pixels,
        frame.width as usize,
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
    soften_isolated_dots(&pixels, frame.width as usize, &palette, &mut indices);
    let mut encoded = Vec::new();
    let mut enc = png::Encoder::new(&mut encoded, frame.width, frame.height);
    enc.set_color(ColorType::Indexed);
    enc.set_depth(BitDepth::Eight);
    enc.set_compression(png::Compression::High);
    enc.set_filter(png::Filter::NoFilter);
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
    enc.set_palette(
        palette
            .iter()
            .flat_map(|p| [p.r, p.g, p.b])
            .collect::<Vec<_>>(),
    );
    if let Some(last) = palette.iter().rposition(|p| p.a != 255) {
        enc.set_trns(palette[..=last].iter().map(|p| p.a).collect::<Vec<_>>());
    }
    let mut writer = enc.write_header()?;
    writer.write_image_data(&indices)?;
    writer.finish()?;
    // A minor size win is rarely worth a lossy rewrite of an already efficient PNG.
    if encoded.len() > size_limit {
        return Ok(Outcome::Unchanged("savings below 10%"));
    }
    let optimized = oxipng::optimize_from_memory(&encoded, &options)?;
    if optimized.len() < encoded.len() {
        encoded = optimized;
    }
    Ok(Outcome::Compressed(encoded, "quantized"))
}
