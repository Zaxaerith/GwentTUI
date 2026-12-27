// SPDX-License-Identifier: GPL-3.0-only

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

fn section_lines<'a>(contents: &'a str, marker: &str) -> Vec<&'a str> {
    let mut lines = contents.lines();
    while let Some(line) = lines.next() {
        if line == marker {
            let mut section = Vec::new();
            for line in lines {
                if line.starts_with("---") {
                    break;
                }
                if !line.is_empty() {
                    section.push(line);
                }
            }
            return section;
        }
    }
    panic!("missing sprite section {marker}");
}

fn parse_palette(contents: &str) -> Vec<(char, [u8; 3])> {
    section_lines(contents, "---palette---")
        .into_iter()
        .map(|line| {
            let (symbol, color) = line.split_once('=').expect("palette entry");
            let mut symbols = symbol.chars();
            let symbol = symbols.next().expect("palette symbol");
            assert!(
                symbols.next().is_none(),
                "palette symbol must be one character"
            );
            let hex = color.strip_prefix('#').expect("palette RGB color");
            assert_eq!(hex.len(), 6, "palette RGB color must have six digits");
            let channels = [
                u8::from_str_radix(&hex[0..2], 16).expect("palette red channel"),
                u8::from_str_radix(&hex[2..4], 16).expect("palette green channel"),
                u8::from_str_radix(&hex[4..6], 16).expect("palette blue channel"),
            ];
            (symbol, channels)
        })
        .collect()
}

fn palette_rgba(symbol: char, palette: &[(char, [u8; 3])]) -> [u8; 4] {
    if symbol == '.' {
        return [0, 0, 0, 0];
    }
    let [red, green, blue] = palette
        .iter()
        .find_map(|(key, color)| (*key == symbol).then_some(*color))
        .expect("sprite pixel missing from palette");
    [red, green, blue, 255]
}

fn crop_rgba(
    contents: &str,
    marker: &str,
    source_width: usize,
    source_height: usize,
    top: usize,
    size: usize,
    palette: &[(char, [u8; 3])],
) -> Vec<[u8; 4]> {
    let rows = section_lines(contents, marker);
    assert_eq!(rows.len(), source_height, "unexpected sprite height");
    let mut pixels = Vec::with_capacity(size * size);
    for row in &rows[top..top + size] {
        let symbols = row.chars().collect::<Vec<_>>();
        assert_eq!(symbols.len(), source_width, "unexpected sprite width");
        for symbol in &symbols[..size] {
            pixels.push(palette_rgba(*symbol, palette));
        }
    }
    pixels
}

fn scale_nearest_2x(pixels: &[[u8; 4]], source_size: usize) -> Vec<[u8; 4]> {
    let size = source_size * 2;
    (0..size)
        .flat_map(|y| (0..size).map(move |x| pixels[(y / 2) * source_size + (x / 2)]))
        .collect()
}

fn push_u16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn icon_image_data(width: usize, pixels: &[[u8; 4]]) -> Vec<u8> {
    assert_eq!(pixels.len(), width * width, "unexpected icon pixel count");
    let and_stride = (width.div_ceil(32)) * 4;
    let image_size = width * width * 4 + and_stride * width;
    let mut data = Vec::with_capacity(40 + image_size);

    push_u32(&mut data, 40);
    push_u32(&mut data, width as u32);
    push_u32(&mut data, (width * 2) as u32);
    push_u16(&mut data, 1);
    push_u16(&mut data, 32);
    push_u32(&mut data, 0);
    push_u32(&mut data, image_size as u32);
    push_u32(&mut data, 0);
    push_u32(&mut data, 0);
    push_u32(&mut data, 0);
    push_u32(&mut data, 0);

    for y in (0..width).rev() {
        for [red, green, blue, alpha] in &pixels[y * width..(y + 1) * width] {
            data.extend_from_slice(&[*blue, *green, *red, *alpha]);
        }
    }

    for y in (0..width).rev() {
        let mut mask_row = vec![0; and_stride];
        for (x, pixel) in pixels[y * width..(y + 1) * width].iter().enumerate() {
            if pixel[3] == 0 {
                mask_row[x / 8] |= 0x80 >> (x % 8);
            }
        }
        data.extend_from_slice(&mask_row);
    }
    data
}

fn append_resource(
    resources: &mut Vec<u8>,
    resource_type: u16,
    name: u16,
    memory_flags: u16,
    language_id: u16,
    data: &[u8],
) {
    push_u32(resources, data.len() as u32);
    push_u32(resources, 32);
    push_u16(resources, 0xffff);
    push_u16(resources, resource_type);
    push_u16(resources, 0xffff);
    push_u16(resources, name);
    push_u32(resources, 0);
    push_u16(resources, memory_flags);
    push_u16(resources, language_id);
    push_u32(resources, 0);
    push_u32(resources, 0);
    resources.extend_from_slice(data);
    let padding = (4 - resources.len() % 4) % 4;
    resources.resize(resources.len() + padding, 0);
}

fn write_windows_icon(manifest_dir: &str, out_dir: &str) {
    let sprites_ui = Path::new(manifest_dir).join("../../assets/sprites/ui");
    let app_icon = sprites_ui.join("app_icon.px");
    let title_crest = sprites_ui.join("title_crest.px");
    println!("cargo:rerun-if-changed={}", app_icon.display());
    println!("cargo:rerun-if-changed={}", title_crest.display());

    let Some(icon_path) = [app_icon, title_crest]
        .into_iter()
        .find(|path| path.is_file())
    else {
        return;
    };
    let contents = fs::read_to_string(icon_path).expect("read Windows app icon sprite");
    let palette = parse_palette(&contents);
    let pixels_32 = crop_rgba(&contents, "---32x40---", 32, 40, 4, 32, &palette);
    let pixels_64 = scale_nearest_2x(&pixels_32, 32);
    let pixels_16 = crop_rgba(&contents, "---16x20---", 16, 20, 2, 16, &palette);

    let mut resources = Vec::new();
    push_u32(&mut resources, 0);
    push_u32(&mut resources, 32);
    push_u32(&mut resources, 0x0000_ffff);
    push_u32(&mut resources, 0x0000_ffff);
    push_u32(&mut resources, 0);
    push_u32(&mut resources, 0);
    push_u32(&mut resources, 0);
    push_u32(&mut resources, 0);

    let images = [
        (1u16, 32usize, pixels_32),
        (2, 64, pixels_64),
        (3, 16, pixels_16),
    ];
    let mut group_entries = Vec::with_capacity(3);
    for (id, width, pixels) in images {
        let data = icon_image_data(width, &pixels);
        group_entries.push((width as u8, data.len() as u32, id));
        append_resource(&mut resources, 3, id, 0x1030, 0x0409, &data);
    }

    let mut group_icon = Vec::with_capacity(48);
    push_u16(&mut group_icon, 0);
    push_u16(&mut group_icon, 1);
    push_u16(&mut group_icon, 3);
    for (width, bytes_in_resource, id) in group_entries {
        group_icon.extend_from_slice(&[width, width, 0, 0]);
        push_u16(&mut group_icon, 1);
        push_u16(&mut group_icon, 32);
        push_u32(&mut group_icon, bytes_in_resource);
        push_u16(&mut group_icon, id);
    }
    append_resource(&mut resources, 14, 1, 0x1030, 0x0409, &group_icon);

    let res_path = Path::new(out_dir).join("gwt_app_icon.res");
    fs::write(&res_path, resources).expect("write Windows app icon resource");
    println!("cargo:rustc-link-arg-bin=gwt={}", res_path.display());
}

fn collect_px_files(dir: &Path, out: &mut Vec<PathBuf>) {
    if !dir.try_exists().expect("check sprite directory") || !dir.is_dir() {
        return;
    }
    for entry in fs::read_dir(dir).expect("read sprite directory") {
        let entry = entry.expect("read sprite entry");
        let path = entry.path();
        if path.is_dir() {
            println!("cargo:rerun-if-changed={}", path.display());
            collect_px_files(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("px") {
            out.push(path);
        }
    }
}

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let sprites_root = Path::new(&manifest_dir).join("../../assets/sprites");
    println!("cargo:rerun-if-changed={}", sprites_root.display());

    let mut files = Vec::new();
    collect_px_files(&sprites_root, &mut files);
    files.sort();

    let mut generated = String::from(
        "// SPDX-License-Identifier: GPL-3.0-only\npub const EMBEDDED_PX3: &[(&str, &str)] = &[\n",
    );
    for path in files {
        println!("cargo:rerun-if-changed={}", path.display());
        let rel = path
            .strip_prefix(&sprites_root)
            .expect("sprite under sprites_root")
            .to_string_lossy()
            .replace('\\', "/");
        let abs = path.to_string_lossy().replace('\\', "/");
        writeln!(generated, "    ({rel:?}, include_str!({abs:?})),").expect("write sprite entry");
    }
    generated.push_str("];\n");

    let out_dir = env::var("OUT_DIR").expect("OUT_DIR");
    let out_file = Path::new(&out_dir).join("embedded_px3.rs");
    fs::write(out_file, generated).expect("write embedded_px3.rs");

    if env::var("CARGO_CFG_TARGET_OS").ok().as_deref() == Some("windows")
        && env::var("CARGO_CFG_TARGET_ENV").ok().as_deref() == Some("msvc")
    {
        write_windows_icon(&manifest_dir, &out_dir);
    }
}
