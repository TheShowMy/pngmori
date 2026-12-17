use std::{
    fs,
    io::Cursor,
    path::Path,
    process::{Command, Output},
    time::{Duration, UNIX_EPOCH},
};

fn cli(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pngmori"))
        .current_dir(directory)
        .args(args)
        .output()
        .unwrap()
}

fn succeeds(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn fixture(path: &Path, color: png::ColorType) -> Vec<u8> {
    if color == png::ColorType::Indexed {
        write_fixture(path, color, &[0; 64 * 48], Some(&[50, 100, 150]))
    } else {
        write_fixture(path, color, &[50, 100, 150].repeat(64 * 48), None)
    }
}

fn write_fixture(
    path: &Path,
    color: png::ColorType,
    pixels: &[u8],
    palette: Option<&[u8]>,
) -> Vec<u8> {
    let mut image = Vec::new();
    let mut encoder = png::Encoder::new(&mut image, 64, 48);
    encoder.set_compression(png::Compression::NoCompression);
    encoder.set_color(color);
    if let Some(palette) = palette {
        encoder.set_palette(palette);
    }
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(pixels).unwrap();
    writer.finish().unwrap();
    fs::write(path, &image).unwrap();
    image
}

fn decode(data: &[u8]) -> Vec<[u8; 4]> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let frame = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((frame.width, frame.height), (64, 48));
    reader.finish().unwrap();
    pixels[..frame.buffer_size()]
        .chunks_exact(frame.color_type.samples())
        .map(|pixel| match pixel {
            [r, g, b, a] => [*r, *g, *b, *a],
            [r, g, b] => [*r, *g, *b, 255],
            [g, a] => [*g, *g, *g, *a],
            [g] => [*g, *g, *g, 255],
            _ => panic!("expected expanded PNG pixels"),
        })
        .collect()
}

#[test]
fn documents_help_and_version() {
    let dir = tempfile::tempdir().unwrap();
    let help = succeeds(cli(dir.path(), &["--help"]));
    for option in ["<INPUT>", "[OUTPUT]", "--in-place", "--output", "--version"] {
        assert!(help.contains(option), "missing {option} in {help}");
    }
    let version = succeeds(cli(dir.path(), &["--version"]));
    assert_eq!(
        version.trim(),
        concat!("pngmori ", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(cli(dir.path(), &[]).status.code(), Some(2));
}

#[test]
fn accepts_default_positional_and_named_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("image name.png");
    let original = fixture(&input, png::ColorType::Rgb);
    for (args, output) in [
        (&["image name.png"][..], "image name.min.png"),
        (&["image name.png", "positional.png"][..], "positional.png"),
        (&["image name.png", "-o", "short.png"][..], "short.png"),
        (&["--output", "long.png", "image name.png"][..], "long.png"),
    ] {
        succeeds(cli(dir.path(), args));
        let compressed = fs::read(dir.path().join(output)).unwrap();
        assert!(compressed.len() <= original.len() - original.len().div_ceil(10));
        assert_eq!(decode(&compressed), decode(&original));
    }
    assert_eq!(fs::read(input).unwrap(), original);
}

#[test]
fn rejects_conflicting_outputs() {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        &["-i", "input.png", "legacy.png"][..],
        &["input.png", "--in-place", "-o", "named.png"][..],
        &["input.png", "legacy.png", "--output", "named.png"][..],
    ] {
        let output = cli(dir.path(), args);
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("cannot be used with"));
    }
}

#[test]
fn keeps_existing_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.png");
    let original = fixture(&input, png::ColorType::Rgb);
    let output = dir.path().join("input.min.png");
    fs::write(&output, b"existing output").unwrap();
    for args in [
        &["input.png"][..],
        &["input.png", "input.png"][..],
        &["input.png", "-o", "input.min.png"][..],
    ] {
        let result = cli(dir.path(), args);
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&result.stderr).contains("output already exists"));
    }
    assert_eq!(fs::read(input).unwrap(), original);
    assert_eq!(fs::read(output).unwrap(), b"existing output");
}

#[test]
fn losslessly_compresses_an_indexed_png() {
    let dir = tempfile::tempdir().unwrap();
    let original = fixture(&dir.path().join("indexed.png"), png::ColorType::Indexed);
    let report = succeeds(cli(dir.path(), &["indexed.png", "first.png"]));
    assert!(report.contains("saved, lossless"));
    let first = fs::read(dir.path().join("first.png")).unwrap();
    assert!(first.len() <= original.len() - original.len().div_ceil(10));
    assert_eq!(decode(&first), decode(&original));
}

#[test]
fn preserves_all_256_rgba_colors_even_in_fully_transparent_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let colors: Vec<_> = (0..=255_u8)
        .flat_map(|alpha| {
            if alpha == 1 {
                [13, 101, 150, 0]
            } else {
                [50, 100, 150, alpha]
            }
        })
        .collect();
    let original = write_fixture(
        &dir.path().join("rgba.png"),
        png::ColorType::Rgba,
        &colors.repeat(12),
        None,
    );
    let report = succeeds(cli(dir.path(), &["rgba.png", "output.png"]));
    assert!(report.contains("saved, lossless"));
    let compressed = fs::read(dir.path().join("output.png")).unwrap();
    assert!(compressed.len() <= original.len() - original.len().div_ceil(10));
    assert_eq!(decode(&compressed), decode(&original));
}

fn quantize_rgba(dir: &Path, pixel: impl Fn(usize) -> [u8; 4]) -> Vec<[u8; 4]> {
    let pixels: Vec<_> = (0..64 * 48).flat_map(pixel).collect();
    write_fixture(&dir.join("input.png"), png::ColorType::Rgba, &pixels, None);
    let report = succeeds(cli(dir, &["input.png", "output.png"]));
    assert!(report.contains("saved, quantized"), "{report}");
    decode(&fs::read(dir.join("output.png")).unwrap())
}

fn check_gradient(pixel: impl Fn(u8, u8) -> [u8; 4]) {
    let dir = tempfile::tempdir().unwrap();
    let pixels: Vec<_> = (0..64 * 48)
        .flat_map(|i| pixel((i % 64) as u8, (i / 64) as u8))
        .collect();
    let input = dir.path().join("gradient.png");
    let original = write_fixture(&input, png::ColorType::Rgba, &pixels, None);
    let report = succeeds(cli(dir.path(), &["--in-place", "gradient.png"]));
    assert!(report.contains("saved, lossless"), "{report}");
    let compressed = fs::read(&input).unwrap();
    assert!(compressed.len() <= original.len() - original.len().div_ceil(10));
    assert_eq!(decode(&compressed), decode(&original));

    let report = succeeds(cli(dir.path(), &["gradient.png", "again.png"]));
    assert!(report.contains("lossless savings below 10%"), "{report}");
    assert_eq!(fs::read(dir.path().join("again.png")).unwrap(), compressed);
}

#[test]
fn protects_a_radial_glow() {
    check_gradient(|x, y| {
        let radius = (f32::from(x) - 32.25).hypot(f32::from(y) - 24.25);
        [255, 90 + x * 2, 35 + y * 4, (255. - 7.5 * radius) as u8]
    });
}

#[test]
fn protects_a_linear_alpha_gradient() {
    check_gradient(|x, y| [100 + x * 2, 50 + x, 180, x + y * 4]);
}

#[test]
fn protects_a_gradient_in_a_multicolor_atlas() {
    check_gradient(|x, y| match x {
        0..=23 => [255, 190, 60, x + y * 4],
        24..=27 => [0; 4],
        _ => [x * 3, y * 4, 160, 255],
    });
}

#[test]
fn protects_a_faint_beam_between_opaque_sprites() {
    check_gradient(|x, y| match y {
        18..=29 => [255, 140, 35, x + 1],
        _ => [x * 4, y * 4, 160, 255],
    });
}

#[test]
fn protects_a_premultiplied_gradient() {
    check_gradient(|x, y| {
        let a = x * 3 + y;
        [a, a.min(y * 5), a / 4, a]
    });
}

fn noise(i: usize) -> [u8; 4] {
    let seed = (i as u32).wrapping_mul(0x9e3779b9);
    (seed ^ (seed >> 16)).wrapping_mul(0x85ebca6b).to_le_bytes()
}

#[test]
fn still_quantizes_an_atlas_when_the_gradient_survives() {
    let dir = tempfile::tempdir().unwrap();
    let result = quantize_rgba(dir.path(), |i| {
        let (x, y) = ((i % 64) as u8, (i / 64) as u8);
        match x {
            0..=23 => [255, 190, 60, y * 5],
            24..=27 => [0; 4],
            // Textured sprites make indexed color smaller than a filtered RGBA ramp.
            _ => {
                let [r, g, b, _] = noise(i);
                [120 + r % 20, 100 + g % 20, 150 + b % 20, 255]
            }
        }
    });
    for (y, row) in result.chunks_exact(64).enumerate() {
        for &[r, _, _, a] in &row[..24] {
            let red_on_black = (u16::from(r) * u16::from(a) + 127) / 255;
            assert!(red_on_black.abs_diff(y as u16 * 5) <= 4);
        }
    }
}

#[test]
fn reduces_precision_with_bounded_error_and_no_second_lossy_pass() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.png");
    let pixels: Vec<_> = (0..64 * 48)
        .flat_map(|i| {
            let (x, y) = ((i % 64) as u8, (i / 64) as u8);
            if x < 2 {
                [0; 4]
            } else {
                let [r, g, b, a] = noise(i).map(|v| v % 2);
                [x * 4 + r, y * 5 + g, 144 + b, x + y * 4 + a]
            }
        })
        .collect();
    let original = write_fixture(&input, png::ColorType::Rgba, &pixels, None);
    let report = succeeds(cli(dir.path(), &["-i", "input.png"]));
    assert!(report.contains("saved, reduced precision"), "{report}");
    let first = fs::read(&input).unwrap();
    assert!(first.len() <= original.len() - original.len().div_ceil(10));
    for (p, q) in decode(&original).iter().zip(decode(&first)) {
        if p[3] == 0 {
            assert_eq!(q, [0; 4]);
        }
        assert!(q[3].abs_diff(p[3]) <= 2);
        for k in 0..3 {
            let black = |c: &[u8; 4]| (u16::from(c[k]) * u16::from(c[3]) + 127) / 255;
            let white = |c: &[u8; 4]| black(c) + 255 - u16::from(c[3]);
            assert!(black(p).abs_diff(black(&q)) <= 4);
            assert!(white(p).abs_diff(white(&q)) <= 4);
        }
    }
    succeeds(cli(dir.path(), &["-i", "input.png"]));
    assert_eq!(fs::read(input).unwrap(), first);
}

#[test]
fn does_not_merge_disconnected_low_contrast_regions() {
    let dir = tempfile::tempdir().unwrap();
    quantize_rgba(dir.path(), |i| {
        let (x, y) = ((i % 64) as u8, (i / 64) as u8);
        // Each band has eight levels, with a sharp jump between bands.
        [x * 4, y * 5, 100, (x / 8) * 32 + y % 8 + 1]
    });
}

#[test]
fn still_quantizes_an_antialiased_edge() {
    let dir = tempfile::tempdir().unwrap();
    quantize_rgba(dir.path(), |i| {
        let (x, y) = ((i % 64) as u8, (i / 64) as u8);
        let alpha = match x {
            0..=15 => 0,
            16 => y * 5,
            _ => 255,
        };
        [140 + x, 120 + y, 164, alpha]
    });
}

#[test]
fn preserves_transparent_black_without_clamping_straight_alpha() {
    let dir = tempfile::tempdir().unwrap();
    let first = quantize_rgba(dir.path(), |i| {
        if i < 768 {
            [0; 4]
        } else {
            [180 + (i % 18) as u8, 140 + (i / 18 % 16) as u8, 164, 96]
        }
    });
    assert!(first[..768].iter().all(|p| *p == [0; 4]));
    assert!(first[768..].iter().all(|p| p[0] > p[3]));

    let report = succeeds(cli(dir.path(), &["--in-place", "input.png"]));
    assert!(report.contains("saved, quantized"));
    let in_place = decode(&fs::read(dir.path().join("input.png")).unwrap());
    assert!(in_place[..768].iter().all(|p| *p == [0; 4]));
    assert!(in_place[768..].iter().all(|p| p[0] > p[3]));

    let report = succeeds(cli(dir.path(), &["--in-place", "output.png"]));
    assert!(report.contains("lossless"));
    assert_eq!(
        decode(&fs::read(dir.path().join("output.png")).unwrap()),
        first
    );
}

#[test]
fn preserves_a_single_transparent_pixel_among_near_transparent_colors() {
    let dir = tempfile::tempdir().unwrap();
    let result = quantize_rgba(dir.path(), |i| {
        let a = (i % 255 + 1) as u8;
        if i == 0 {
            [0; 4]
        } else {
            [a, (i / 255) as u8 % a, a, a]
        }
    });
    assert_eq!(result[0], [0; 4]);
}

#[test]
fn keeps_premultiplied_channels_within_alpha_after_quantization() {
    let dir = tempfile::tempdir().unwrap();
    let result = quantize_rgba(dir.path(), |i| {
        let a = i * 79 % 64 + 1;
        [a as u8, (i / 17 % a) as u8, (i / 29 % a) as u8, a as u8]
    });
    for [r, g, b, a] in result {
        assert!(r.max(g).max(b) <= a, "RGBA = {r}, {g}, {b}, {a}");
    }
}

#[test]
fn quantizes_a_high_color_image_once_and_preserves_its_pixels_on_repeat() {
    let dir = tempfile::tempdir().unwrap();
    let pixels: Vec<_> = (0..64 * 48)
        .flat_map(|pixel| {
            [
                140 + (pixel % 18) as u8,
                140 + (pixel / 18 % 16) as u8,
                164 + (pixel / 288) as u8,
            ]
        })
        .collect();
    let original = write_fixture(
        &dir.path().join("input.png"),
        png::ColorType::Rgb,
        &pixels,
        None,
    );
    let report = succeeds(cli(dir.path(), &["input.png", "first.png"]));
    assert!(report.contains("saved, quantized"));
    let first = fs::read(dir.path().join("first.png")).unwrap();
    assert!(first.len() <= original.len() - original.len().div_ceil(10));
    let first_pixels = decode(&first);
    assert_ne!(first_pixels, decode(&original));
    assert!(!first.windows(4).any(|chunk| chunk == b"pmOR"));

    let report = succeeds(cli(dir.path(), &["first.png", "second.png"]));
    assert!(report.contains("lossless"));
    let second = fs::read(dir.path().join("second.png")).unwrap();
    assert_eq!(decode(&second), first_pixels);
    if report.contains("lossless savings below 10%") {
        assert_eq!(second, first);
    }
}

#[test]
fn overwrites_once_and_preserves_permissions() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.png");
    let original = fixture(&input, png::ColorType::Rgb);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&input, fs::Permissions::from_mode(0o640)).unwrap();
    }
    let permissions = fs::metadata(&input).unwrap().permissions();
    succeeds(cli(dir.path(), &["-i", "input.png"]));
    let first = fs::read(&input).unwrap();
    assert!(first.len() < original.len());
    assert_eq!(fs::metadata(&input).unwrap().permissions(), permissions);
    assert!(!dir.path().join("input.min.png").exists());

    fs::OpenOptions::new()
        .write(true)
        .open(&input)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000))
        .unwrap();
    let modified = fs::metadata(&input).unwrap().modified().unwrap();
    let report = succeeds(cli(dir.path(), &["input.png", "--in-place"]));
    assert!(report.contains("lossless savings below 10%"));
    assert_eq!(fs::metadata(&input).unwrap().modified().unwrap(), modified);
    assert_eq!(fs::read(&input).unwrap(), first);
}

#[test]
fn in_place_preserves_truncated_input_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("broken.png");
    let mut truncated = fixture(&input, png::ColorType::Rgb);
    truncated.truncate(truncated.len() - 4);
    fs::write(&input, &truncated).unwrap();

    let result = cli(dir.path(), &["--in-place", "broken.png"]);
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("broken.png"));
    assert_eq!(fs::read(input).unwrap(), truncated);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn in_place_rejects_symlinks() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.png");
    let original = fixture(&input, png::ColorType::Rgb);
    let link = dir.path().join("link.png");
    symlink("input.png", &link).unwrap();

    let result = cli(dir.path(), &["-i", "link.png"]);
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("symlink"));
    assert_eq!(fs::read_link(link).unwrap(), Path::new("input.png"));
    assert_eq!(fs::read(input).unwrap(), original);
}
