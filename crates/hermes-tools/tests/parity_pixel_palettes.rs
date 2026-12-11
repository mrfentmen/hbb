//! Parity oracles for
//! `optional-skills/creative/pixel-art/scripts/palettes.py` @ a6d60ed.
//! Upstream has no dedicated test file; the observable contract is the
//! `PALETTES` table and `build_palette_image` (unknown-name `ValueError`,
//! flattened RGB padded to 768 bytes for PIL `putpalette`).

use hermes_tools::pixel_palettes::{PALETTES, build_palette_bytes, palette};

fn assert_std_error<E: std::error::Error>(_: &E) {}

#[test]
fn all_upstream_palette_names_present() {
    let mut names: Vec<&str> = PALETTES.iter().map(|(name, _)| *name).collect();
    names.sort_unstable();
    assert_eq!(
        names.join(","),
        "APPLE_II_HI,APPLE_II_LO,ARCTIC_ICE,C64,CGA_MODE4_PAL1,COMMODORE_64,EARTH_CLAY,ELECTRIC_VIOLET,FOREST_MOSS,GAMEBOY_ORIGINAL,GAMEBOY_POCKET,GAMEBOY_VIRTUALBOY,MICROSOFT_WINDOWS_16,MICROSOFT_WINDOWS_PAINT,MONO_AMBER,MONO_BW,MONO_GREEN,MSX,NEON_CYBER,NES,OCEAN_DEEP,PASTEL_DREAM,PICO_8,RETRO_WARM,SUNSET_FIRE,TELETEXT,VINTAGE_ROSE,ZX_SPECTRUM"
    );
}

#[test]
fn palette_entry_counts_match_upstream() {
    let counts: Vec<String> = PALETTES
        .iter()
        .map(|(name, colors)| format!("{}={}", name, colors.len()))
        .collect();
    assert_eq!(
        counts.join(","),
        "NES=55,C64=16,COMMODORE_64=16,ZX_SPECTRUM=8,APPLE_II_LO=16,APPLE_II_HI=6,GAMEBOY_ORIGINAL=4,GAMEBOY_POCKET=4,GAMEBOY_VIRTUALBOY=4,PICO_8=16,TELETEXT=8,CGA_MODE4_PAL1=4,MSX=15,MICROSOFT_WINDOWS_16=16,MICROSOFT_WINDOWS_PAINT=24,MONO_BW=2,MONO_AMBER=2,MONO_GREEN=2,PASTEL_DREAM=10,NEON_CYBER=10,RETRO_WARM=10,OCEAN_DEEP=10,FOREST_MOSS=10,SUNSET_FIRE=10,ARCTIC_ICE=10,VINTAGE_ROSE=10,EARTH_CLAY=10,ELECTRIC_VIOLET=10"
    );
}

#[test]
fn palette_entries_match_upstream_values() {
    assert_eq!(
        palette("GAMEBOY_ORIGINAL"),
        Some(&[(0, 63, 0), (46, 115, 32), (140, 191, 10), (160, 207, 10)][..])
    );
    assert_eq!(palette("MONO_BW"), Some(&[(0, 0, 0), (255, 255, 255)][..]));
    assert_eq!(palette("MONO_AMBER"), Some(&[(40, 40, 40), (255, 176, 0)][..]));
    assert_eq!(palette("MONO_GREEN"), Some(&[(40, 40, 40), (51, 255, 51)][..]));
    let pico = palette("PICO_8").expect("PICO_8 present");
    assert_eq!(pico[0], (0, 0, 0));
    assert_eq!(pico[7], (255, 241, 232));
    assert_eq!(pico[15], (255, 204, 170));
    let nes = palette("NES").expect("NES present");
    assert_eq!(
        &nes[..5],
        &[(0, 0, 0), (124, 124, 124), (0, 0, 252), (0, 0, 188), (68, 40, 188)][..]
    );
    assert_eq!(&nes[nes.len() - 2..], &[(0, 252, 252), (216, 216, 216)][..]);
    let apple_hi = palette("APPLE_II_HI").expect("APPLE_II_HI present");
    assert_eq!(apple_hi[0], (0, 0, 0));
    assert_eq!(apple_hi[4], (0, 175, 255));
    assert_eq!(apple_hi[5], (255, 80, 0));
    let msx = palette("MSX").expect("MSX present");
    assert_eq!(msx[5], (185, 94, 81));
    assert_eq!(msx[14], (255, 255, 255));
}

#[test]
fn palette_lookup_is_case_sensitive_like_dict() {
    assert_eq!(palette("nes"), None);
    assert_eq!(palette(""), None);
    assert_eq!(palette("Pico_8"), None);
}

#[test]
fn build_palette_bytes_flattens_and_pads_to_768() {
    // palettes.py pads the flat RGB list with zeros to 768 bytes (256 colors).
    let mono = build_palette_bytes("MONO_BW").expect("known palette");
    assert_eq!(mono.len(), 768);
    assert_eq!(&mono[..6], &[0, 0, 0, 255, 255, 255]);
    assert!(mono[6..].iter().all(|b| *b == 0));

    let nes = build_palette_bytes("NES").expect("known palette");
    assert_eq!(nes.len(), 768);
    assert_eq!(&nes[..15], &[0, 0, 0, 124, 124, 124, 0, 0, 252, 0, 0, 188, 68, 40, 188]);
    assert_eq!(&nes[159..165], &[0, 252, 252, 216, 216, 216]);
    assert!(nes[165..].iter().all(|b| *b == 0));

    let pocket = build_palette_bytes("GAMEBOY_POCKET").expect("known palette");
    assert_eq!(pocket.len(), 768);
    assert_eq!(&pocket[..12], &[0, 0, 0, 85, 85, 85, 170, 170, 170, 255, 255, 255]);
    assert!(pocket[12..].iter().all(|b| *b == 0));
}

#[test]
fn unknown_palette_error_matches_value_error_message() {
    // palettes.py: f"Unknown palette {name!r}. Choose from: {sorted(PALETTES)}"
    let err = build_palette_bytes("NOPE").expect_err("unknown palette");
    assert_std_error(&err);
    assert_eq!(
        err.to_string(),
        "Unknown palette 'NOPE'. Choose from: ['APPLE_II_HI', 'APPLE_II_LO', \
         'ARCTIC_ICE', 'C64', 'CGA_MODE4_PAL1', 'COMMODORE_64', 'EARTH_CLAY', \
         'ELECTRIC_VIOLET', 'FOREST_MOSS', 'GAMEBOY_ORIGINAL', 'GAMEBOY_POCKET', \
         'GAMEBOY_VIRTUALBOY', 'MICROSOFT_WINDOWS_16', 'MICROSOFT_WINDOWS_PAINT', \
         'MONO_AMBER', 'MONO_BW', 'MONO_GREEN', 'MSX', 'NEON_CYBER', 'NES', \
         'OCEAN_DEEP', 'PASTEL_DREAM', 'PICO_8', 'RETRO_WARM', 'SUNSET_FIRE', \
         'TELETEXT', 'VINTAGE_ROSE', 'ZX_SPECTRUM']"
    );
}
