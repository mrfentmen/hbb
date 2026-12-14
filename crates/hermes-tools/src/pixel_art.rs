//! Pixel art converter: Floyd-Steinberg dithering with preset or named palette.
//!
//! PARITY: optional-skills/creative/pixel-art/scripts/pixel_art.py @ a6d60ed
//! (162 LOC, ported 1:1). Palette RGB values from sibling
//! scripts/palettes.py @ a6d60ed (same pin).
//!
//! SEAM (documented): upstream decodes/encodes PNG files with PIL
//! (`Image.open(...).convert("RGB")` / `result.save(output_path, "PNG")`).
//! No image codec exists in the workspace dependencies and no new dependency
//! may be added, so file IO stays with the caller. This module owns the full
//! upstream pipeline on in-memory RGB buffers in upstream order
//! (contrast -> color -> sharpness -> posterize -> NEAREST downscale ->
//! Floyd-Steinberg quantize -> NEAREST upscale): preset table, palette
//! tables, config resolution, CLI override parsing, enhance math, posterize,
//! size math, NEAREST resampling, named-palette Floyd-Steinberg diffusion,
//! and median-cut adaptive palettes (PIL `quantize(colors=N)` equivalent).

/// Palette selector: adaptive N colors or a named hardware/artistic palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteSpec {
    Adaptive(u32),
    Named(&'static str),
}

/// Resolved converter config: one row of `PRESETS` plus caller overrides.
#[derive(Debug, Clone, PartialEq)]
pub struct PixelConfig {
    pub contrast: f64,
    pub color: f64,
    pub sharpness: f64,
    pub posterize_bits: u8,
    pub block: u32,
    pub palette: PaletteSpec,
}

/// Field overrides mirroring upstream `pixel_art(**overrides)`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PixelOverrides {
    pub contrast: Option<f64>,
    pub color: Option<f64>,
    pub sharpness: Option<f64>,
    pub posterize_bits: Option<u8>,
    pub block: Option<u32>,
    pub palette: Option<PaletteSpec>,
}

/// Sorted preset names (upstream `sorted(PRESETS)`).
pub const PRESET_NAMES: &[&str] = &[
    "apple2",
    "arcade",
    "c64",
    "gameboy",
    "gameboy_pocket",
    "mono_amber",
    "mono_green",
    "mspaint",
    "neon",
    "nes",
    "pastel",
    "pico8",
    "snes",
    "teletext",
];

/// Sorted palette names (upstream `sorted(PALETTES)`).
pub const PALETTE_NAMES: &[&str] = &[
    "APPLE_II_HI",
    "APPLE_II_LO",
    "ARCTIC_ICE",
    "C64",
    "CGA_MODE4_PAL1",
    "COMMODORE_64",
    "EARTH_CLAY",
    "ELECTRIC_VIOLET",
    "FOREST_MOSS",
    "GAMEBOY_ORIGINAL",
    "GAMEBOY_POCKET",
    "GAMEBOY_VIRTUALBOY",
    "MICROSOFT_WINDOWS_16",
    "MICROSOFT_WINDOWS_PAINT",
    "MONO_AMBER",
    "MONO_BW",
    "MONO_GREEN",
    "MSX",
    "NEON_CYBER",
    "NES",
    "OCEAN_DEEP",
    "PASTEL_DREAM",
    "PICO_8",
    "RETRO_WARM",
    "SUNSET_FIRE",
    "TELETEXT",
    "VINTAGE_ROSE",
    "ZX_SPECTRUM",
];

const NES_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 0), (124, 124, 124), (0, 0, 252), (0, 0, 188), (68, 40, 188),
    (148, 0, 132), (168, 0, 32), (168, 16, 0), (136, 20, 0), (0, 116, 0),
    (0, 148, 0), (0, 120, 0), (0, 88, 0), (0, 64, 88), (188, 188, 188),
    (0, 120, 248), (0, 88, 248), (104, 68, 252), (216, 0, 204), (228, 0, 88),
    (248, 56, 0), (228, 92, 16), (172, 124, 0), (0, 184, 0), (0, 168, 0),
    (0, 168, 68), (0, 136, 136), (248, 248, 248), (60, 188, 252), (104, 136, 252),
    (152, 120, 248), (248, 120, 248), (248, 88, 152), (248, 120, 88), (252, 160, 68),
    (248, 184, 0), (184, 248, 24), (88, 216, 84), (88, 248, 152), (0, 232, 216),
    (120, 120, 120), (252, 252, 252), (164, 228, 252), (184, 184, 248), (216, 184, 248),
    (248, 184, 248), (248, 164, 192), (240, 208, 176), (252, 224, 168), (248, 216, 120),
    (216, 248, 120), (184, 248, 184), (184, 248, 216), (0, 252, 252), (216, 216, 216),
];

const C64_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 0), (255, 255, 255), (161, 77, 67), (106, 191, 199),
    (161, 87, 164), (92, 172, 95), (64, 64, 223), (191, 206, 137),
    (161, 104, 60), (108, 80, 21), (203, 126, 117), (98, 98, 98),
    (137, 137, 137), (154, 226, 155), (124, 124, 255), (173, 173, 173),
];

const COMMODORE_64_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 0), (255, 255, 255), (161, 77, 67), (106, 192, 200),
    (161, 87, 165), (92, 172, 95), (64, 68, 227), (203, 214, 137),
    (163, 104, 58), (110, 84, 11), (204, 127, 118), (99, 99, 99),
    (139, 139, 139), (154, 227, 157), (139, 127, 205), (175, 175, 175),
];

const ZX_SPECTRUM_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 0), (0, 39, 251), (252, 48, 22), (255, 63, 252),
    (0, 249, 44), (0, 252, 254), (255, 253, 51), (255, 255, 255),
];

const APPLE_II_LO_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 0), (133, 59, 81), (80, 71, 137), (234, 93, 240),
    (0, 104, 82), (146, 146, 146), (0, 168, 241), (202, 195, 248),
    (81, 92, 15), (235, 127, 35), (146, 146, 146), (246, 185, 202),
    (0, 202, 41), (203, 211, 155), (155, 220, 203), (255, 255, 255),
];

const APPLE_II_HI_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 0), (255, 0, 255), (0, 255, 0), (255, 255, 255),
    (0, 175, 255), (255, 80, 0),
];

const GAMEBOY_ORIGINAL_PALETTE: &[(u8, u8, u8)] = &[
    (0, 63, 0), (46, 115, 32), (140, 191, 10), (160, 207, 10),
];

const GAMEBOY_POCKET_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 0), (85, 85, 85), (170, 170, 170), (255, 255, 255),
];

const GAMEBOY_VIRTUALBOY_PALETTE: &[(u8, u8, u8)] = &[
    (239, 0, 0), (164, 0, 0), (85, 0, 0), (0, 0, 0),
];

const PICO_8_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 0), (29, 43, 83), (126, 37, 83), (0, 135, 81),
    (171, 82, 54), (95, 87, 79), (194, 195, 199), (255, 241, 232),
    (255, 0, 77), (255, 163, 0), (255, 236, 39), (0, 228, 54),
    (41, 173, 255), (131, 118, 156), (255, 119, 168), (255, 204, 170),
];

const TELETEXT_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 0), (255, 0, 0), (0, 128, 0), (255, 255, 0),
    (0, 0, 255), (255, 0, 255), (0, 255, 255), (255, 255, 255),
];

const CGA_MODE4_PAL1_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 0), (255, 255, 255), (0, 255, 255), (255, 0, 255),
];

const MSX_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 0), (62, 184, 73), (116, 208, 125), (89, 85, 224),
    (128, 118, 241), (185, 94, 81), (101, 219, 239), (219, 101, 89),
    (255, 137, 125), (204, 195, 94), (222, 208, 135), (58, 162, 65),
    (183, 102, 181), (204, 204, 204), (255, 255, 255),
];

const MICROSOFT_WINDOWS_16_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 0), (128, 0, 0), (0, 128, 0), (128, 128, 0),
    (0, 0, 128), (128, 0, 128), (0, 128, 128), (192, 192, 192),
    (128, 128, 128), (255, 0, 0), (0, 255, 0), (255, 255, 0),
    (0, 0, 255), (255, 0, 255), (0, 255, 255), (255, 255, 255),
];

const MICROSOFT_WINDOWS_PAINT_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 0), (255, 255, 255), (123, 123, 123), (189, 189, 189),
    (123, 12, 2), (255, 37, 0), (123, 123, 2), (255, 251, 2),
    (0, 123, 2), (2, 249, 2), (0, 123, 122), (2, 253, 254),
    (2, 19, 122), (5, 50, 255), (123, 25, 122), (255, 64, 254),
    (122, 57, 2), (255, 122, 57), (123, 123, 56), (255, 252, 122),
    (2, 57, 57), (5, 250, 123), (0, 123, 255), (255, 44, 123),
];

const MONO_BW_PALETTE: &[(u8, u8, u8)] = &[(0, 0, 0), (255, 255, 255)];
const MONO_AMBER_PALETTE: &[(u8, u8, u8)] = &[(40, 40, 40), (255, 176, 0)];
const MONO_GREEN_PALETTE: &[(u8, u8, u8)] = &[(40, 40, 40), (51, 255, 51)];

const PASTEL_DREAM_PALETTE: &[(u8, u8, u8)] = &[
    (255, 218, 233), (255, 229, 204), (255, 255, 204), (204, 255, 229),
    (204, 229, 255), (229, 204, 255), (255, 204, 229), (204, 255, 255),
    (255, 245, 220), (230, 230, 250),
];

const NEON_CYBER_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 0), (255, 0, 128), (0, 255, 255), (255, 0, 255),
    (0, 255, 128), (255, 255, 0), (128, 0, 255), (255, 128, 0),
    (0, 128, 255), (255, 255, 255),
];

const RETRO_WARM_PALETTE: &[(u8, u8, u8)] = &[
    (62, 39, 35), (139, 69, 19), (210, 105, 30), (244, 164, 96),
    (255, 218, 185), (255, 245, 238), (178, 34, 34), (205, 92, 92),
    (255, 99, 71), (255, 160, 122),
];

const OCEAN_DEEP_PALETTE: &[(u8, u8, u8)] = &[
    (0, 25, 51), (0, 51, 102), (0, 76, 153), (0, 102, 178),
    (0, 128, 204), (51, 153, 204), (102, 178, 204), (153, 204, 229),
    (204, 229, 255), (229, 245, 255),
];

const FOREST_MOSS_PALETTE: &[(u8, u8, u8)] = &[
    (34, 51, 34), (51, 76, 51), (68, 102, 51), (85, 128, 68),
    (102, 153, 85), (136, 170, 102), (170, 196, 136), (204, 221, 170),
    (238, 238, 204), (245, 245, 220),
];

const SUNSET_FIRE_PALETTE: &[(u8, u8, u8)] = &[
    (51, 0, 0), (102, 0, 0), (153, 0, 0), (204, 0, 0),
    (255, 0, 0), (255, 51, 0), (255, 102, 0), (255, 153, 0),
    (255, 204, 0), (255, 255, 51),
];

const ARCTIC_ICE_PALETTE: &[(u8, u8, u8)] = &[
    (0, 0, 51), (0, 0, 102), (0, 51, 153), (0, 102, 153),
    (51, 153, 204), (102, 204, 255), (153, 229, 255), (204, 242, 255),
    (229, 247, 255), (255, 255, 255),
];

const VINTAGE_ROSE_PALETTE: &[(u8, u8, u8)] = &[
    (103, 58, 63), (137, 72, 81), (170, 91, 102), (196, 113, 122),
    (219, 139, 147), (232, 168, 175), (240, 196, 199), (245, 215, 217),
    (249, 232, 233), (255, 245, 245),
];

const EARTH_CLAY_PALETTE: &[(u8, u8, u8)] = &[
    (62, 39, 35), (89, 56, 47), (116, 73, 59), (143, 90, 71),
    (170, 107, 83), (197, 124, 95), (210, 155, 126), (222, 186, 160),
    (235, 217, 196), (248, 248, 232),
];

const ELECTRIC_VIOLET_PALETTE: &[(u8, u8, u8)] = &[
    (26, 0, 51), (51, 0, 102), (76, 0, 153), (102, 0, 204),
    (128, 0, 255), (153, 51, 255), (178, 102, 255), (204, 153, 255),
    (229, 204, 255), (245, 229, 255),
];

/// Look up a named palette's RGB entries.
pub fn palette_colors(name: &str) -> Option<&'static [(u8, u8, u8)]> {
    match name {
        "NES" => Some(NES_PALETTE),
        "C64" => Some(C64_PALETTE),
        "COMMODORE_64" => Some(COMMODORE_64_PALETTE),
        "ZX_SPECTRUM" => Some(ZX_SPECTRUM_PALETTE),
        "APPLE_II_LO" => Some(APPLE_II_LO_PALETTE),
        "APPLE_II_HI" => Some(APPLE_II_HI_PALETTE),
        "GAMEBOY_ORIGINAL" => Some(GAMEBOY_ORIGINAL_PALETTE),
        "GAMEBOY_POCKET" => Some(GAMEBOY_POCKET_PALETTE),
        "GAMEBOY_VIRTUALBOY" => Some(GAMEBOY_VIRTUALBOY_PALETTE),
        "PICO_8" => Some(PICO_8_PALETTE),
        "TELETEXT" => Some(TELETEXT_PALETTE),
        "CGA_MODE4_PAL1" => Some(CGA_MODE4_PAL1_PALETTE),
        "MSX" => Some(MSX_PALETTE),
        "MICROSOFT_WINDOWS_16" => Some(MICROSOFT_WINDOWS_16_PALETTE),
        "MICROSOFT_WINDOWS_PAINT" => Some(MICROSOFT_WINDOWS_PAINT_PALETTE),
        "MONO_BW" => Some(MONO_BW_PALETTE),
        "MONO_AMBER" => Some(MONO_AMBER_PALETTE),
        "MONO_GREEN" => Some(MONO_GREEN_PALETTE),
        "PASTEL_DREAM" => Some(PASTEL_DREAM_PALETTE),
        "NEON_CYBER" => Some(NEON_CYBER_PALETTE),
        "RETRO_WARM" => Some(RETRO_WARM_PALETTE),
        "OCEAN_DEEP" => Some(OCEAN_DEEP_PALETTE),
        "FOREST_MOSS" => Some(FOREST_MOSS_PALETTE),
        "SUNSET_FIRE" => Some(SUNSET_FIRE_PALETTE),
        "ARCTIC_ICE" => Some(ARCTIC_ICE_PALETTE),
        "VINTAGE_ROSE" => Some(VINTAGE_ROSE_PALETTE),
        "EARTH_CLAY" => Some(EARTH_CLAY_PALETTE),
        "ELECTRIC_VIOLET" => Some(ELECTRIC_VIOLET_PALETTE),
        _ => None,
    }
}

fn python_str_list(names: &[&str]) -> String {
    let mut out = String::from("[");
    for (i, name) in names.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push('\'');
        out.push_str(name);
        out.push('\'');
    }
    out.push(']');
    out
}

/// Upstream `f"Unknown preset {preset!r}. Choose from: {sorted(PRESETS)}"`.
pub fn unknown_preset_error(preset: &str) -> String {
    format!("Unknown preset '{preset}'. Choose from: {}", python_str_list(PRESET_NAMES))
}

/// Upstream `f"Unknown palette {name!r}. Choose from: {sorted(PALETTES)}"`.
pub fn unknown_palette_error(name: &str) -> String {
    format!("Unknown palette '{name}'. Choose from: {}", python_str_list(PALETTE_NAMES))
}

/// Resolve a preset name with no overrides.
pub fn preset_config(name: &str) -> Result<PixelConfig, String> {
    resolve_pixel_config(name, &PixelOverrides::default())
}

/// Resolve a preset plus upstream `**overrides` merge.
pub fn resolve_pixel_config(name: &str, overrides: &PixelOverrides) -> Result<PixelConfig, String> {
    let base = match name {
        "arcade" => PixelConfig {
            contrast: 1.8, color: 1.5, sharpness: 1.2,
            posterize_bits: 5, block: 8, palette: PaletteSpec::Adaptive(16),
        },
        "snes" => PixelConfig {
            contrast: 1.6, color: 1.4, sharpness: 1.2,
            posterize_bits: 6, block: 4, palette: PaletteSpec::Adaptive(32),
        },
        "nes" => PixelConfig {
            contrast: 1.5, color: 1.4, sharpness: 1.2,
            posterize_bits: 6, block: 8, palette: PaletteSpec::Named("NES"),
        },
        "gameboy" => PixelConfig {
            contrast: 1.5, color: 1.0, sharpness: 1.2,
            posterize_bits: 6, block: 8, palette: PaletteSpec::Named("GAMEBOY_ORIGINAL"),
        },
        "gameboy_pocket" => PixelConfig {
            contrast: 1.5, color: 1.0, sharpness: 1.2,
            posterize_bits: 6, block: 8, palette: PaletteSpec::Named("GAMEBOY_POCKET"),
        },
        "pico8" => PixelConfig {
            contrast: 1.6, color: 1.3, sharpness: 1.2,
            posterize_bits: 6, block: 6, palette: PaletteSpec::Named("PICO_8"),
        },
        "c64" => PixelConfig {
            contrast: 1.6, color: 1.3, sharpness: 1.2,
            posterize_bits: 6, block: 8, palette: PaletteSpec::Named("C64"),
        },
        "apple2" => PixelConfig {
            contrast: 1.8, color: 1.4, sharpness: 1.2,
            posterize_bits: 5, block: 10, palette: PaletteSpec::Named("APPLE_II_HI"),
        },
        "teletext" => PixelConfig {
            contrast: 1.8, color: 1.5, sharpness: 1.2,
            posterize_bits: 5, block: 10, palette: PaletteSpec::Named("TELETEXT"),
        },
        "mspaint" => PixelConfig {
            contrast: 1.6, color: 1.4, sharpness: 1.2,
            posterize_bits: 6, block: 8, palette: PaletteSpec::Named("MICROSOFT_WINDOWS_PAINT"),
        },
        "mono_green" => PixelConfig {
            contrast: 1.8, color: 0.0, sharpness: 1.2,
            posterize_bits: 5, block: 6, palette: PaletteSpec::Named("MONO_GREEN"),
        },
        "mono_amber" => PixelConfig {
            contrast: 1.8, color: 0.0, sharpness: 1.2,
            posterize_bits: 5, block: 6, palette: PaletteSpec::Named("MONO_AMBER"),
        },
        "neon" => PixelConfig {
            contrast: 1.8, color: 1.6, sharpness: 1.2,
            posterize_bits: 5, block: 6, palette: PaletteSpec::Named("NEON_CYBER"),
        },
        "pastel" => PixelConfig {
            contrast: 1.2, color: 1.3, sharpness: 1.1,
            posterize_bits: 6, block: 6, palette: PaletteSpec::Named("PASTEL_DREAM"),
        },
        _ => return Err(unknown_preset_error(name)),
    };
    let mut cfg = base;
    if let Some(v) = overrides.contrast {
        cfg.contrast = v;
    }
    if let Some(v) = overrides.color {
        cfg.color = v;
    }
    if let Some(v) = overrides.sharpness {
        cfg.sharpness = v;
    }
    if let Some(v) = overrides.posterize_bits {
        cfg.posterize_bits = v;
    }
    if let Some(v) = overrides.block {
        cfg.block = v;
    }
    if let Some(ref v) = overrides.palette {
        cfg.palette = v.clone();
    }
    if cfg.block == 0 {
        return Err("block must be >= 1".to_string());
    }
    if cfg.posterize_bits == 0 || cfg.posterize_bits > 8 {
        return Err("posterize_bits must be in 1..=8".to_string());
    }
    match &cfg.palette {
        PaletteSpec::Adaptive(n) => {
            if *n == 0 || *n > 256 {
                return Err("palette colors must be in 1..=256".to_string());
            }
        }
        PaletteSpec::Named(n) => {
            if palette_colors(n).is_none() {
                return Err(unknown_palette_error(n));
            }
        }
    }
    Ok(cfg)
}

/// Upstream CLI `--palette`: `int(value)` wins, otherwise a palette name.
pub fn parse_palette_override(raw: &str) -> Result<PaletteSpec, String> {
    if let Ok(n) = raw.parse::<i64>() {
        if n <= 0 || n > 256 {
            return Err("palette colors must be in 1..=256".to_string());
        }
        return Ok(PaletteSpec::Adaptive(n as u32));
    }
    match palette_colors(raw) {
        Some(_) => {
            let canonical = PALETTE_NAMES
                .iter()
                .copied()
                .find(|n| *n == raw)
                .expect("palette_colors and PALETTE_NAMES agree");
            Ok(PaletteSpec::Named(canonical))
        }
        None => Err(unknown_palette_error(raw)),
    }
}

/// Port of `build_palette_image`: flat 768-byte `P`-mode palette, zero-padded.
pub fn build_palette_flat(name: &str) -> Result<[u8; 768], String> {
    let colors = palette_colors(name).ok_or_else(|| unknown_palette_error(name))?;
    let mut flat = [0u8; 768];
    for (i, (r, g, b)) in colors.iter().enumerate() {
        flat[i * 3] = *r;
        flat[i * 3 + 1] = *g;
        flat[i * 3 + 2] = *b;
    }
    Ok(flat)
}

fn clamp_u8(v: f64) -> u8 {
    if v <= 0.0 {
        0
    } else if v >= 255.0 {
        255
    } else {
        v.round() as u8
    }
}

/// Keep the top `bits` of each channel (upstream `ImageOps.posterize`).
pub fn posterize_value(value: u8, bits: u8) -> u8 {
    if bits >= 8 {
        return value;
    }
    if bits == 0 {
        return 0;
    }
    let mask: u8 = 0xFFu8 << (8 - bits);
    value & mask
}

/// In-place posterize of an RGB buffer.
pub fn posterize_in_place(buf: &mut [u8], bits: u8) {
    for v in buf.iter_mut() {
        *v = posterize_value(*v, bits);
    }
}

/// PIL `ImageEnhance.Contrast` equivalent around mid-grey 128.
pub fn apply_contrast_in_place(buf: &mut [u8], factor: f64) {
    if factor == 1.0 {
        return;
    }
    for v in buf.iter_mut() {
        *v = clamp_u8((*v as f64 - 128.0) * factor + 128.0);
    }
}

/// PIL `ImageEnhance.Color` equivalent via ITU-R 601 luma.
pub fn apply_color_in_place(buf: &mut [u8], factor: f64) {
    if factor == 1.0 {
        return;
    }
    assert!(buf.len() % 3 == 0, "RGB buffer length must be a multiple of 3");
    for px in buf.chunks_exact_mut(3) {
        let (r, g, b) = (px[0] as f64, px[1] as f64, px[2] as f64);
        let grey = 0.299 * r + 0.587 * g + 0.114 * b;
        px[0] = clamp_u8(grey + factor * (r - grey));
        px[1] = clamp_u8(grey + factor * (g - grey));
        px[2] = clamp_u8(grey + factor * (b - grey));
    }
}

fn box_blur(src: &[u8], w: u32, h: u32) -> Vec<u8> {
    let (w, h) = (w as usize, h as usize);
    let mut out = vec![0u8; src.len()];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u32; 3];
            for dy in 0..3 {
                for dx in 0..3 {
                    let sx = (x + dx).saturating_sub(1).min(w - 1);
                    let sy = (y + dy).saturating_sub(1).min(h - 1);
                    let off = (sy * w + sx) * 3;
                    acc[0] += src[off] as u32;
                    acc[1] += src[off + 1] as u32;
                    acc[2] += src[off + 2] as u32;
                }
            }
            let off = (y * w + x) * 3;
            out[off] = (acc[0] / 9) as u8;
            out[off + 1] = (acc[1] / 9) as u8;
            out[off + 2] = (acc[2] / 9) as u8;
        }
    }
    out
}

/// PIL `ImageEnhance.Sharpness` equivalent: unsharp blend against a 3x3 blur.
pub fn apply_sharpness_in_place(buf: &mut [u8], w: u32, h: u32, factor: f64) {
    if factor == 1.0 {
        return;
    }
    assert!(buf.len() == w as usize * h as usize * 3, "RGB dims must match buffer");
    let blurred = box_blur(buf, w, h);
    for (px, bl) in buf.chunks_exact_mut(3).zip(blurred.chunks_exact(3)) {
        for i in 0..3 {
            let v = px[i] as f64 + (factor - 1.0) * (px[i] as f64 - bl[i] as f64);
            px[i] = clamp_u8(v);
        }
    }
}

/// Upstream `(max(1, w // block), max(1, h // block))`.
pub fn downscale_size(w: u32, h: u32, block: u32) -> (u32, u32) {
    assert!(block >= 1, "block must be >= 1");
    (core::cmp::max(1, w / block), core::cmp::max(1, h / block))
}

/// NEAREST resampling on RGB buffers (upstream `Image.NEAREST`).
pub fn resize_nearest(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Result<Vec<u8>, String> {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return Err("width and height must be >= 1".to_string());
    }
    if src.len() != src_w as usize * src_h as usize * 3 {
        return Err("RGB buffer length must equal w*h*3".to_string());
    }
    let mut out = vec![0u8; dst_w as usize * dst_h as usize * 3];
    for dy in 0..dst_h as usize {
        let sy = dy * src_h as usize / dst_h as usize;
        for dx in 0..dst_w as usize {
            let sx = dx * src_w as usize / dst_w as usize;
            let s_off = (sy * src_w as usize + sx) * 3;
            let d_off = (dy * dst_w as usize + dx) * 3;
            out[d_off..d_off + 3].copy_from_slice(&src[s_off..s_off + 3]);
        }
    }
    Ok(out)
}

fn color_distance_sq(a: (f64, f64, f64), b: (u8, u8, u8)) -> f64 {
    let dr = a.0 - b.0 as f64;
    let dg = a.1 - b.1 as f64;
    let db = a.2 - b.2 as f64;
    dr * dr + dg * dg + db * db
}

/// Nearest palette entry by squared RGB Euclidean distance.
pub fn nearest_color(pixel: (f64, f64, f64), palette: &[(u8, u8, u8)]) -> (u8, u8, u8) {
    assert!(!palette.is_empty(), "palette must not be empty");
    let mut best = palette[0];
    let mut best_d = color_distance_sq(pixel, best);
    for &c in &palette[1..] {
        let d = color_distance_sq(pixel, c);
        if d < best_d {
            best_d = d;
            best = c;
        }
    }
    best
}

/// Floyd-Steinberg diffusion against a fixed palette.
pub fn floyd_steinberg_quantize(
    src: &[u8],
    w: u32,
    h: u32,
    palette: &[(u8, u8, u8)],
) -> Result<Vec<u8>, String> {
    if palette.is_empty() {
        return Err("palette must not be empty".to_string());
    }
    if w == 0 || h == 0 {
        return Err("width and height must be >= 1".to_string());
    }
    if src.len() != w as usize * h as usize * 3 {
        return Err("RGB buffer length must equal w*h*3".to_string());
    }
    let (w, h) = (w as usize, h as usize);
    let mut work = vec![0.0f64; src.len()];
    for (i, b) in src.iter().enumerate() {
        work[i] = *b as f64;
    }
    let mut out = vec![0u8; src.len()];
    let at = |x: usize, y: usize| (y * w + x) * 3;
    for y in 0..h {
        for x in 0..w {
            let o = at(x, y);
            let old = (work[o], work[o + 1], work[o + 2]);
            let q = nearest_color(old, palette);
            out[o] = q.0;
            out[o + 1] = q.1;
            out[o + 2] = q.2;
            let (er, eg, eb) = (old.0 - q.0 as f64, old.1 - q.1 as f64, old.2 - q.2 as f64);
            // Right 7/16.
            if x + 1 < w {
                let n = at(x + 1, y);
                work[n] += er * 7.0 / 16.0;
                work[n + 1] += eg * 7.0 / 16.0;
                work[n + 2] += eb * 7.0 / 16.0;
            }
            if y + 1 < h {
                // Bottom-left 3/16.
                if x > 0 {
                    let n = at(x - 1, y + 1);
                    work[n] += er * 3.0 / 16.0;
                    work[n + 1] += eg * 3.0 / 16.0;
                    work[n + 2] += eb * 3.0 / 16.0;
                }
                // Bottom 5/16.
                let n = at(x, y + 1);
                work[n] += er * 5.0 / 16.0;
                work[n + 1] += eg * 5.0 / 16.0;
                work[n + 2] += eb * 5.0 / 16.0;
                // Bottom-right 1/16.
                if x + 1 < w {
                    let n = at(x + 1, y + 1);
                    work[n] += er / 16.0;
                    work[n + 1] += eg / 16.0;
                    work[n + 2] += eb / 16.0;
                }
            }
        }
    }
    Ok(out)
}

/// Median-cut adaptive palette (PIL `quantize(colors=N)` equivalent).
pub fn build_adaptive_palette(pixels: &[(u8, u8, u8)], max_colors: usize) -> Vec<(u8, u8, u8)> {
    assert!(!pixels.is_empty(), "pixels must not be empty");
    assert!(max_colors >= 1 && max_colors <= 256, "colors must be in 1..=256");
    let mut boxes: Vec<Vec<(u8, u8, u8)>> = vec![pixels.to_vec()];
    while boxes.len() < max_colors {
        let mut split_at: Option<usize> = None;
        let mut split_ch: usize = 0;
        let mut split_range: u16 = 0;
        for (i, bx) in boxes.iter().enumerate() {
            if bx.len() < 2 {
                continue;
            }
            let (mut rmin, mut rmax) = (u8::MAX, u8::MIN);
            let (mut gmin, mut gmax) = (u8::MAX, u8::MIN);
            let (mut bmin, mut bmax) = (u8::MAX, u8::MIN);
            for &(r, g, b) in bx {
                rmin = rmin.min(r);
                rmax = rmax.max(r);
                gmin = gmin.min(g);
                gmax = gmax.max(g);
                bmin = bmin.min(b);
                bmax = bmax.max(b);
            }
            let ranges = [
                (rmax as u16).saturating_sub(rmin as u16),
                (gmax as u16).saturating_sub(gmin as u16),
                (bmax as u16).saturating_sub(bmin as u16),
            ];
            for (ch, range) in ranges.iter().enumerate() {
                if *range > split_range {
                    split_range = *range;
                    split_at = Some(i);
                    split_ch = ch;
                }
            }
        }
        let Some(idx) = split_at else { break };
        if split_range == 0 {
            break;
        }
        let mut bx = core::mem::take(&mut boxes[idx]);
        bx.sort_by_key(|p| match split_ch {
            0 => p.0,
            1 => p.1,
            _ => p.2,
        });
        let mid = bx.len() / 2;
        let right = bx.split_off(mid.max(1).min(bx.len() - 1));
        boxes[idx] = bx;
        boxes.push(right);
    }
    boxes
        .iter()
        .map(|bx| {
            let n = bx.len().max(1) as u32;
            let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
            for &(pr, pg, pb) in bx {
                r += pr as u32;
                g += pg as u32;
                b += pb as u32;
            }
            ((r / n) as u8, (g / n) as u8, (b / n) as u8)
        })
        .collect()
}

fn buffer_to_pixels(buf: &[u8]) -> Vec<(u8, u8, u8)> {
    buf.chunks_exact(3)
        .map(|px| (px[0], px[1], px[2]))
        .collect()
}

/// Quantize a small (downscaled) buffer per `PaletteSpec`.
pub fn quantize_buffer(src: &[u8], w: u32, h: u32, spec: &PaletteSpec) -> Result<Vec<u8>, String> {
    match spec {
        PaletteSpec::Named(name) => {
            let pal = palette_colors(name).ok_or_else(|| unknown_palette_error(name))?;
            floyd_steinberg_quantize(src, w, h, pal)
        }
        PaletteSpec::Adaptive(n) => {
            if *n == 0 || *n > 256 {
                return Err("palette colors must be in 1..=256".to_string());
            }
            let pixels = buffer_to_pixels(src);
            if pixels.is_empty() {
                return Err("width and height must be >= 1".to_string());
            }
            let pal = build_adaptive_palette(&pixels, *n as usize);
            floyd_steinberg_quantize(src, w, h, &pal)
        }
    }
}

/// Full upstream `pixel_art()` pipeline on an RGB buffer; output is `w*h*3`.
pub fn convert_pixel_art(
    src: &[u8],
    w: u32,
    h: u32,
    config: &PixelConfig,
) -> Result<Vec<u8>, String> {
    if w == 0 || h == 0 {
        return Err("width and height must be >= 1".to_string());
    }
    if src.len() != w as usize * h as usize * 3 {
        return Err("RGB buffer length must equal w*h*3".to_string());
    }
    if config.block == 0 {
        return Err("block must be >= 1".to_string());
    }
    let mut work = src.to_vec();
    apply_contrast_in_place(&mut work, config.contrast);
    apply_color_in_place(&mut work, config.color);
    apply_sharpness_in_place(&mut work, w, h, config.sharpness);
    posterize_in_place(&mut work, config.posterize_bits);
    let (sw, sh) = downscale_size(w, h, config.block);
    let small = resize_nearest(&work, w, h, sw, sh)?;
    let quantized = quantize_buffer(&small, sw, sh, &config.palette)?;
    resize_nearest(&quantized, sw, sh, w, h)
}
