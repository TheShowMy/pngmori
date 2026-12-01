use imagequant::RGBA;
use png::{BitDepth, ColorType};
use std::{
    env,
    error::Error,
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const HELP: &str = "pngmori INPUT.png [OUTPUT.png]\nCompress one PNG offline. Default: INPUT.min.png. Output must be a new file.";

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

fn compress(data: &[u8]) -> Result<(Vec<u8>, &'static str)> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info()?;
    let info = reader.info();
    if info.animation_control.is_some() || info.bit_depth == BitDepth::Sixteen {
        return Ok((data.to_vec(), "original (animation or 16-bit)"));
    }
    // Preserve metadata with rendering semantics we cannot reproduce in indexed color.
    let mut pos = 8;
    while pos + 12 <= data.len() {
        let len = u32::from_be_bytes(data[pos..pos + 4].try_into()?) as usize;
        let kind = &data[pos + 4..pos + 8];
        if !matches!(
            kind,
            b"IHDR"
                | b"PLTE"
                | b"tRNS"
                | b"IDAT"
                | b"IEND"
                | b"gAMA"
                | b"cHRM"
                | b"sRGB"
                | b"pHYs"
                | b"tEXt"
                | b"iTXt"
                | b"zTXt"
        ) {
            return Ok((data.to_vec(), "original (protected metadata)"));
        }
        pos = pos.checked_add(12 + len).ok_or("invalid chunk length")?;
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
            return Ok((data.to_vec(), "original (quality floor)"));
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
    if encoded.len() <= data.len() - data.len().div_ceil(10) {
        let optimized = oxipng::optimize_from_memory(&encoded, &oxipng::Options::from_preset(4))?;
        Ok((
            if optimized.len() < encoded.len() {
                optimized
            } else {
                encoded
            },
            "indexed",
        ))
    } else {
        Ok((data.to_vec(), "original (savings below 10%)"))
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{HELP}");
        return Ok(());
    }
    if !(1..=2).contains(&args.len()) {
        return Err(HELP.into());
    }
    let input = Path::new(&args[0]);
    let output = args
        .get(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| input.with_extension("min.png"));
    if output.try_exists()? {
        return Err(format!("output already exists: {}", output.display()).into());
    }
    let data = fs::read(input)?;
    let (compressed, mode) = compress(&data)?;
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(&compressed)?;
    tmp.persist_noclobber(&output)?;
    println!(
        "{} -> {} bytes ({:.1}% saved, {mode})  {}",
        data.len(),
        compressed.len(),
        100. * (1. - compressed.len() as f64 / data.len() as f64),
        output.display()
    );
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pngmori: {e}");
            ExitCode::FAILURE
        }
    }
}
