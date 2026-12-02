use imagequant::RGBA;
use png::{BitDepth, ColorType};
use std::{error::Error, io::Cursor};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const MARKER_TYPE: &[u8; 4] = b"pmOR";
const MARKER_PAYLOAD: &[u8] = b"pngmori\x01";
const CHUNK_OVERHEAD: usize = 12;

pub(crate) enum Outcome {
    Compressed(Vec<u8>),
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

fn inspect_chunks(mut chunks: &[u8]) -> Result<Option<&'static str>> {
    // Preserve metadata with rendering semantics we cannot reproduce in indexed color.
    let mut skip_reason = None;
    loop {
        let header = chunks.get(..8).ok_or("truncated PNG chunk header")?;
        let len = u32::from_be_bytes(header[..4].try_into()?) as usize;
        let end = len
            .checked_add(CHUNK_OVERHEAD)
            .ok_or("invalid PNG chunk length")?;
        let chunk = chunks.get(..end).ok_or("truncated PNG chunk")?;
        let kind = &header[4..];
        if kind == b"IEND" {
            return Ok(skip_reason);
        }
        if kind == MARKER_TYPE
            && chunk[8..end - 4] == *MARKER_PAYLOAD
            && chunk[end - 4..] == crc32fast::hash(&chunk[4..end - 4]).to_be_bytes()
        {
            skip_reason = Some("already compressed by pngmori");
        } else if !matches!(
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
            skip_reason.get_or_insert("protected metadata");
        }
        chunks = &chunks[end..];
    }
}

fn add_marker(data: &mut Vec<u8>) {
    // The encoder and optimizer both end the PNG with an empty IEND chunk.
    let iend_offset = data.len() - CHUNK_OVERHEAD;
    let mut iend = [0; CHUNK_OVERHEAD];
    iend.copy_from_slice(&data[iend_offset..]);
    data.truncate(iend_offset);
    data.extend_from_slice(&(MARKER_PAYLOAD.len() as u32).to_be_bytes());
    let crc_start = data.len();
    data.extend_from_slice(MARKER_TYPE);
    data.extend_from_slice(MARKER_PAYLOAD);
    let crc = crc32fast::hash(&data[crc_start..]);
    data.extend_from_slice(&crc.to_be_bytes());
    data.extend_from_slice(&iend);
}

pub(crate) fn compress(data: &[u8]) -> Result<Outcome> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info()?;
    let info = reader.info();
    if info.animation_control.is_some() || info.bit_depth == BitDepth::Sixteen {
        return Ok(Outcome::Unchanged("animation or 16-bit"));
    }
    if let Some(reason) = inspect_chunks(&data[8..])? {
        return Ok(Outcome::Unchanged(reason));
    }
    let (srgb, gamma, chroma, dims) =
        (info.srgb, info.gama_chunk, info.chrm_chunk, info.pixel_dims);
    let mut raw = vec![0; reader.output_buffer_size().ok_or("image too large")?];
    let frame = reader.next_frame(&mut raw)?;
    reader.finish()?;
    let pixels: Vec<_> = raw[..frame.buffer_size()]
        .chunks_exact(frame.color_type.samples())
        .map(|p| match p {
            [r, g, b, a] => RGBA::new(*r, *g, *b, *a),
            [r, g, b] => RGBA::new(*r, *g, *b, 255),
            [g, a] => RGBA::new(*g, *g, *g, *a),
            [g] => RGBA::new(*g, *g, *g, 255),
            _ => unreachable!(),
        })
        .collect();
    let mut attr = imagequant::new();
    attr.set_speed(1)?;
    attr.set_quality(60, 99)?;
    let mut image = attr.new_image_borrowed(
        &pixels,
        frame.width as usize,
        frame.height as usize,
        gamma.map_or(0., |g| f64::from(g.into_value())),
    )?;
    let mut quant = match attr.quantize(&mut image) {
        Err(imagequant::Error::QualityTooLow) => {
            return Ok(Outcome::Unchanged("quality floor"));
        }
        other => other?,
    };
    quant.set_dithering_level(0.44)?;
    let (palette, mut indices) = quant.remapped(&mut image)?;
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
    let size_limit = data.len() - data.len().div_ceil(10);
    if encoded.len() > size_limit {
        return Ok(Outcome::Unchanged("savings below 10%"));
    }
    let optimized = oxipng::optimize_from_memory(&encoded, &oxipng::Options::from_preset(4))?;
    if optimized.len() < encoded.len() {
        encoded = optimized;
    }
    if encoded.len() + CHUNK_OVERHEAD + MARKER_PAYLOAD.len() > size_limit {
        return Ok(Outcome::Unchanged("savings below 10%"));
    }
    add_marker(&mut encoded);
    Ok(Outcome::Compressed(encoded))
}
