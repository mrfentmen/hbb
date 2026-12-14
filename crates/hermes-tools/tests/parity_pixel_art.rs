//! Parity oracles for `optional-skills/creative/pixel-art/scripts/pixel_art.py`
//! @ a6d60ed (preset table, error text, enhance/posterize order, NEAREST
//! downscale, Floyd-Steinberg quantize, NEAREST upscale) with palette RGB
//! values from sibling `scripts/palettes.py` @ a6d60ed.

use hermes_tools::pixel_art::{
    apply_color_in_place, apply_contrast_in_place, apply_sharpness_in_place,
    build_adaptive_palette, build_palette_flat, convert_pixel_art, downscale_size,
    floyd_steinberg_quantize, nearest_color, palette_colors, parse_palette_override,
    posterize_in_place, posterize_value, preset_config, resolve_pixel_config, resize_nearest,
    PALETTE_NAMES, PRESET_NAMES, PaletteSpec, PixelConfig, PixelOverrides,
};

#[test]
fn preset_names_are_sorted_upstream_order() {
    assert_eq!(
        PRESET_NAMES,
        [
            "apple2", "arcade", "c64", "gameboy", "gameboy_pocket", "mono_amber",
            "mono_green", "mspaint", "neon", "nes", "pastel", "pico8", "snes", "teletext",
        ]
    );
}

#[test]
fn preset_table_matches_upstream_values() {
    let arcade = preset_config("arcade").unwrap();
    assert_eq!(
        arcade,
        PixelConfig {
            contrast: 1.8, color: 1.5, sharpness: 1.2,
            posterize_bits: 5, block: 8, palette: PaletteSpec::Adaptive(16),
        }
    );
    let snes = preset_config("snes").unwrap();
    assert_eq!(snes.posterize_bits, 6);
    assert_eq!(snes.block, 4);
    assert_eq!(snes.palette, PaletteSpec::Adaptive(32));
    assert_eq!(snes.contrast, 1.6);
    assert_eq!(snes.color, 1.4);

    let cases: &[(&str, f64, f64, f64, u8, u32, PaletteSpec)] = &[
        ("nes", 1.5, 1.4, 1.2, 6, 8, PaletteSpec::Named("NES")),
        ("gameboy", 1.5, 1.0, 1.2, 6, 8, PaletteSpec::Named("GAMEBOY_ORIGINAL")),
        ("gameboy_pocket", 1.5, 1.0, 1.2, 6, 8, PaletteSpec::Named("GAMEBOY_POCKET")),
        ("pico8", 1.6, 1.3, 1.2, 6, 6, PaletteSpec::Named("PICO_8")),
        ("c64", 1.6, 1.3, 1.2, 6, 8, PaletteSpec::Named("C64")),
        ("apple2", 1.8, 1.4, 1.2, 5, 10, PaletteSpec::Named("APPLE_II_HI")),
        ("teletext", 1.8, 1.5, 1.2, 5, 10, PaletteSpec::Named("TELETEXT")),
        ("mspaint", 1.6, 1.4, 1.2, 6, 8, PaletteSpec::Named("MICROSOFT_WINDOWS_PAINT")),
        ("mono_green", 1.8, 0.0, 1.2, 5, 6, PaletteSpec::Named("MONO_GREEN")),
        ("mono_amber", 1.8, 0.0, 1.2, 5, 6, PaletteSpec::Named("MONO_AMBER")),
        ("neon", 1.8, 1.6, 1.2, 5, 6, PaletteSpec::Named("NEON_CYBER")),
        ("pastel", 1.2, 1.3, 1.1, 6, 6, PaletteSpec::Named("PASTEL_DREAM")),
    ];
    for (name, contrast, color, sharpness, bits, block, palette) in cases {
        let cfg = preset_config(name).unwrap();
        assert_eq!(cfg.contrast, *contrast, "{name} contrast");
        assert_eq!(cfg.color, *color, "{name} color");
        assert_eq!(cfg.sharpness, *sharpness, "{name} sharpness");
        assert_eq!(cfg.posterize_bits, *bits, "{name} bits");
        assert_eq!(cfg.block, *block, "{name} block");
        assert_eq!(&cfg.palette, palette, "{name} palette");
    }
}

#[test]
fn unknown_preset_error_matches_python_repr() {
    let err = preset_config("vaporwave").unwrap_err();
    assert_eq!(
        err,
        "Unknown preset 'vaporwave'. Choose from: \
        ['apple2', 'arcade', 'c64', 'gameboy', 'gameboy_pocket', 'mono_amber', \
        'mono_green', 'mspaint', 'neon', 'nes', 'pastel', 'pico8', 'snes', 'teletext']"
    );
}

#[test]
fn palette_registry_matches_upstream() {
    assert_eq!(PALETTE_NAMES.len(), 28);
    assert_eq!(PALETTE_NAMES[0], "APPLE_II_HI");
    assert_eq!(PALETTE_NAMES[PALETTE_NAMES.len() - 1], "ZX_SPECTRUM");
    let mut sorted = PALETTE_NAMES.to_vec();
    sorted.sort_unstable();
    assert_eq!(sorted, PALETTE_NAMES);

    assert_eq!(palette_colors("NES").unwrap().len(), 56);
    assert_eq!(palette_colors("NES").unwrap()[0], (0, 0, 0));
    assert_eq!(palette_colors("NES").unwrap()[2], (0, 0, 252));
    assert_eq!(palette_colors("C64").unwrap().len(), 16);
    assert_eq!(palette_colors("PICO_8").unwrap().len(), 16);
    assert_eq!(palette_colors("PICO_8").unwrap()[8], (255, 0, 77));
    assert_eq!(palette_colors("GAMEBOY_ORIGINAL").unwrap(), &[(0, 63, 0), (46, 115, 32), (140, 191, 10), (160, 207, 10)]);
    assert_eq!(palette_colors("GAMEBOY_POCKET").unwrap().len(), 4);
    assert_eq!(palette_colors("APPLE_II_HI").unwrap().len(), 6);
    assert_eq!(palette_colors("TELETEXT").unwrap().len(), 8);
    assert_eq!(
        palette_colors("MICROSOFT_WINDOWS_PAINT").unwrap().len(),
        24
    );
    assert_eq!(palette_colors("MONO_GREEN").unwrap(), &[(40, 40, 40), (51, 255, 51)]);
    assert_eq!(palette_colors("MONO_AMBER").unwrap(), &[(40, 40, 40), (255, 176, 0)]);
    assert_eq!(palette_colors("NEON_CYBER").unwrap().len(), 10);
    assert_eq!(palette_colors("PASTEL_DREAM").unwrap().len(), 10);
    assert_eq!(palette_colors("MSX").unwrap().len(), 15);
    assert!(palette_colors("NOPE").is_none());
}

#[test]
fn unknown_palette_error_matches_python_repr() {
    let err = build_palette_flat("NOPE").unwrap_err();
    assert!(err.starts_with("Unknown palette 'NOPE'. Choose from: ["));
    assert!(err.contains("'NES'"));
    assert!(err.contains("'PICO_8'"));
    assert!(err.ends_with(']'));
    // Full list must be the sorted upstream key list.
    let inner = err["Unknown palette 'NOPE'. Choose from: ".len()..].to_string();
    assert_eq!(inner, format!("{PALETTE_NAMES:?}").replace('"', "'"));
}

#[test]
fn palette_flat_pads_to_768_bytes() {
    let flat = build_palette_flat("PICO_8").unwrap();
    assert_eq!(flat.len(), 768);
    assert_eq!(&flat[0..9], &[0, 0, 0, 29, 43, 83, 126, 37, 83]);
    assert_eq!(&flat[16 * 3..], &vec![0u8; 768 - 48][..]);

    let nes = build_palette_flat("NES").unwrap();
    assert_eq!(&nes[0..3], &[0, 0, 0]);
    assert_eq!(&nes[2 * 3..2 * 3 + 3], &[0, 0, 252]);
    assert_eq!(&nes[56 * 3..], &vec![0u8; 768 - 56 * 3][..]);
}

#[test]
fn palette_override_parses_int_before_name() {
    assert_eq!(parse_palette_override("16").unwrap(), PaletteSpec::Adaptive(16));
    assert_eq!(parse_palette_override("PICO_8").unwrap(), PaletteSpec::Named("PICO_8"));
    assert!(parse_palette_override("0").is_err());
    assert!(parse_palette_override("257").is_err());
    assert!(parse_palette_override("NOPE").unwrap_err().contains("Unknown palette 'NOPE'"));
}

#[test]
fn overrides_merge_over_preset() {
    let cfg = resolve_pixel_config(
        "arcade",
        &PixelOverrides {
            block: Some(4),
            palette: Some(PaletteSpec::Named("PICO_8")),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(cfg.block, 4);
    assert_eq!(cfg.palette, PaletteSpec::Named("PICO_8"));
    assert_eq!(cfg.contrast, 1.8);

    assert!(resolve_pixel_config("arcade", &PixelOverrides { block: Some(0), ..Default::default() }).is_err());
    assert!(
        resolve_pixel_config(
            "arcade",
            &PixelOverrides { posterize_bits: Some(0), ..Default::default() }
        )
        .is_err()
    );
    assert!(
        resolve_pixel_config(
            "arcade",
            &PixelOverrides { posterize_bits: Some(9), ..Default::default() }
        )
        .is_err()
    );
    assert!(
        resolve_pixel_config(
            "arcade",
            &PixelOverrides { palette: Some(PaletteSpec::Adaptive(0)), ..Default::default() }
        )
        .is_err()
    );
    assert!(
        resolve_pixel_config(
            "arcade",
            &PixelOverrides { palette: Some(PaletteSpec::Named("NOPE")), ..Default::default() }
        )
        .unwrap_err()
        .contains("Unknown palette 'NOPE'")
    );
}

#[test]
fn posterize_keeps_top_bits() {
    assert_eq!(posterize_value(0xFF, 5), 0xF8);
    assert_eq!(posterize_value(0xFF, 6), 0xFC);
    assert_eq!(posterize_value(0b1010_1010, 5), 0b1010_1000);
    assert_eq!(posterize_value(0xAB, 8), 0xAB);
    assert_eq!(posterize_value(0xAB, 0), 0x00);
    let mut buf = vec![0xFF, 0x00, 0xAB];
    posterize_in_place(&mut buf, 5);
    assert_eq!(buf, vec![0xF8, 0x00, 0xA8]);
}

#[test]
fn downscale_matches_max_one_div() {
    assert_eq!(downscale_size(64, 64, 8), (8, 8));
    assert_eq!(downscale_size(7, 5, 8), (1, 1));
    assert_eq!(downscale_size(100, 60, 10), (10, 6));
    assert_eq!(downscale_size(1, 1, 8), (1, 1));
}

#[test]
fn nearest_resize_identity_and_upscale() {
    // 2x1: red, blue.
    let src = vec![255, 0, 0, 0, 0, 255];
    let same = resize_nearest(&src, 2, 1, 2, 1).unwrap();
    assert_eq!(same, src);
    let up = resize_nearest(&src, 2, 1, 4, 2).unwrap();
    assert_eq!(up.len(), 4 * 2 * 3);
    assert_eq!(&up[0..3], &[255, 0, 0]);
    assert_eq!(&up[6..9], &[0, 0, 255]);
    assert_eq!(&up[12..15], &[255, 0, 0]);
    assert!(resize_nearest(&src, 2, 1, 0, 1).is_err());
    assert!(resize_nearest(&[1, 2], 2, 1, 2, 1).is_err());
}

#[test]
fn enhance_identity_factors_leave_buffer_untouched() {
    let src = vec![10, 20, 30, 200, 150, 100];
    let mut buf = src.clone();
    apply_contrast_in_place(&mut buf, 1.0);
    assert_eq!(buf, src);
    apply_color_in_place(&mut buf, 1.0);
    assert_eq!(buf, src);
    apply_sharpness_in_place(&mut buf, 2, 1, 1.0);
    assert_eq!(buf, src);
}

#[test]
fn color_zero_yields_luma_grey() {
    let mut buf = vec![255, 0, 0];
    apply_color_in_place(&mut buf, 0.0);
    // 0.299*255 = 76.245 -> 76.
    assert_eq!(buf, vec![76, 76, 76]);
}

#[test]
fn contrast_zero_collapses_to_mid_grey_and_clamps() {
    let mut buf = vec![0, 255, 128];
    apply_contrast_in_place(&mut buf, 0.0);
    assert_eq!(buf, vec![128, 128, 128]);
    let mut buf = vec![255, 0, 0];
    apply_contrast_in_place(&mut buf, 10.0);
    assert_eq!(buf, vec![255, 0, 0]);
}

#[test]
fn nearest_color_picks_closest_entry() {
    let pal = palette_colors("MONO_BW").unwrap();
    assert_eq!(nearest_color((0.0, 0.0, 0.0), pal), (0, 0, 0));
    assert_eq!(nearest_color((200.0, 200.0, 200.0), pal), (255, 255, 255));
    assert_eq!(nearest_color((127.0, 127.0, 127.0), pal), (0, 0, 0));
    assert_eq!(nearest_color((128.0, 128.0, 128.0), pal), (255, 255, 255));
}

#[test]
fn floyd_steinberg_output_stays_in_palette() {
    let pal = palette_colors("MONO_BW").unwrap();
    let src = vec![100, 100, 100, 150, 150, 150, 200, 200, 200, 50, 50, 50];
    let out = floyd_steinberg_quantize(&src, 2, 2, pal).unwrap();
    assert_eq!(out.len(), src.len());
    for px in out.chunks_exact(3) {
        assert!(px == &[0, 0, 0] || px == &[255, 255, 255], "got {px:?}");
    }
    // Solid mid-grey diffuses to both poles.
    assert!(out.chunks_exact(3).any(|px| px == &[0, 0, 0]));
    assert!(out.chunks_exact(3).any(|px| px == &[255, 255, 255]));
}

#[test]
fn adaptive_palette_splits_two_poles() {
    let pixels = vec![(0, 0, 0), (0, 0, 0), (255, 255, 255), (255, 255, 255)];
    let pal = build_adaptive_palette(&pixels, 2);
    assert_eq!(pal.len(), 2);
    assert!(pal.contains(&(0, 0, 0)));
    assert!(pal.contains(&(255, 255, 255)));

    let single = build_adaptive_palette(&[(10, 20, 30)], 4);
    assert_eq!(single, vec![(10, 20, 30)]);
}

#[test]
fn full_pipeline_named_preset_keeps_size_and_palette() {
    let cfg = preset_config("gameboy_pocket").unwrap();
    // 8x8 gradient.
    let w = 8u32;
    let h = 8u32;
    let mut src = Vec::with_capacity(8 * 8 * 3);
    for y in 0..8 {
        for x in 0..8 {
            src.push((x * 32) as u8);
            src.push((y * 32) as u8);
            src.push(128);
        }
    }
    let out = convert_pixel_art(&src, w, h, &cfg).unwrap();
    assert_eq!(out.len(), w as usize * h as usize * 3);
    let pal = palette_colors("GAMEBOY_POCKET").unwrap();
    for px in out.chunks_exact(3) {
        assert!(pal.contains(&(px[0], px[1], px[2])), "got {px:?}");
    }
}

#[test]
fn full_pipeline_adaptive_preset_bounds_color_count() {
    let cfg = preset_config("arcade").unwrap();
    let w = 8u32;
    let h = 8u32;
    let mut src = Vec::with_capacity(8 * 8 * 3);
    for i in 0..64 {
        src.push((i * 4) as u8);
        src.push((255 - i * 4) as u8);
        src.push((i * 2) as u8);
    }
    let out = convert_pixel_art(&src, w, h, &cfg).unwrap();
    assert_eq!(out.len(), 64 * 3);
    let mut distinct = out.chunks_exact(3).map(|px| (px[0], px[1], px[2])).collect::<Vec<_>>();
    distinct.sort_unstable();
    distinct.dedup();
    assert!(!distinct.is_empty());
    assert!(distinct.len() <= 16, "got {} colors", distinct.len());
}

#[test]
fn full_pipeline_rejects_bad_buffer_and_block() {
    let cfg = preset_config("nes").unwrap();
    assert!(convert_pixel_art(&[1, 2], 1, 1, &cfg).is_err());
    assert!(convert_pixel_art(&[0, 0, 0], 0, 1, &cfg).is_err());
    let bad = PixelConfig { block: 0, ..cfg };
    assert!(convert_pixel_art(&[0, 0, 0], 1, 1, &bad).is_err());
}
