//! Parity oracles for the pixel-art video overlay, mirroring
//! optional-skills/creative/pixel-art/scripts/pixel_art_video.py @ a6d60ed.
//!
//! Oracle: no dedicated upstream test file; cases are derived from the module
//! body (345 lines): the `SCENES` table, init counts/ranges, draw gates and
//! formulas, error texts, and ffmpeg argv.
//!
//! Evidence tier: unit (pure planning, framebuffer math, and command
//! builders; ffmpeg is never spawned).
//! Command: cargo test -p hermes-tools --test parity_pixel_art_video
//! (deferred — agent execution disabled).

use hermes_tools::pixel_art_video::*;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

const W: i32 = 160;
const H: i32 = 120;
const BLACK: (u8, u8, u8) = (0, 0, 0);

fn canvas() -> FrameBuffer {
    FrameBuffer::new(W, H, BLACK)
}

// --- scene table ----------------------------------------------------------

#[test]
fn scene_table_is_exact() {
    let cases: &[(&str, &[&str])] = &[
        ("night", &["stars", "fireflies", "leaves"]),
        ("dusk", &["fireflies", "sparkles"]),
        ("tavern", &["dust_motes", "sparkles"]),
        ("indoor", &["dust_motes"]),
        ("urban", &["rain", "neon_pulse"]),
        ("nature", &["leaves", "fireflies"]),
        ("magic", &["sparkles", "fireflies"]),
        ("storm", &["rain", "lightning"]),
        ("underwater", &["bubbles", "sparkles"]),
        ("fire", &["embers", "sparkles"]),
        ("snow", &["snowflakes", "sparkles"]),
        ("desert", &["heat_shimmer", "dust_motes"]),
    ];
    for (scene, layers) in cases {
        assert_eq!(scene_layers(scene), Some(*layers), "scene {scene}");
    }
    assert_eq!(scene_layers("nope"), None);
    assert_eq!(LAYER_NAMES.len(), 12);
}

#[test]
fn sorted_scenes_are_alphabetical() {
    assert_eq!(
        sorted_scenes(),
        vec![
            "desert",
            "dusk",
            "fire",
            "indoor",
            "magic",
            "nature",
            "night",
            "snow",
            "storm",
            "tavern",
            "underwater",
            "urban",
        ]
    );
    assert_eq!(SCENE_NAMES_SORTED.len(), 12);
}

#[test]
fn unknown_scene_error_is_verbatim() {
    assert_eq!(
        unknown_scene_error("nope"),
        "Unknown scene 'nope'. Choose from: ['desert', 'dusk', 'fire', \
'indoor', 'magic', 'nature', 'night', 'snow', 'storm', 'tavern', \
'underwater', 'urban']"
    );
}

#[test]
fn cli_defaults_match_upstream() {
    assert_eq!(DEFAULT_SCENE, "night");
    assert_eq!(DEFAULT_DURATION, 6);
    assert_eq!(DEFAULT_FPS, 15);
}

// --- planning -------------------------------------------------------------

#[test]
fn frame_count_and_time_match_upstream() {
    assert_eq!(frame_count(15, 6), 90);
    assert_eq!(frame_count(15, 0), 0);
    assert!((frame_time(0, 15) - 0.0).abs() < 1e-12);
    assert!((frame_time(30, 15) - 2.0).abs() < 1e-12);
    assert!((frame_time(7, 15) - 7.0 / 15.0).abs() < 1e-12);
}

#[test]
fn gif_path_uses_rsplit_first_suffix() {
    assert_eq!(gif_path_for_output("out.mp4"), "out.gif");
    assert_eq!(gif_path_for_output("a.b.mp4"), "a.b.gif");
    assert_eq!(gif_path_for_output("noext"), "noext.gif");
}

#[test]
fn frame_pattern_matches_tempdir_layout() {
    assert_eq!(frame_pattern("frames"), "frames/frame_%04d.png");
}

#[test]
fn mp4_command_is_exact() {
    assert_eq!(
        mp4_command(15, "frames/frame_%04d.png", "out.mp4"),
        vec![
            "ffmpeg".to_string(),
            "-y".to_string(),
            "-loglevel".to_string(),
            "error".to_string(),
            "-framerate".to_string(),
            "15".to_string(),
            "-i".to_string(),
            "frames/frame_%04d.png".to_string(),
            "-c:v".to_string(),
            "libx264".to_string(),
            "-pix_fmt".to_string(),
            "yuv420p".to_string(),
            "-crf".to_string(),
            "18".to_string(),
            "out.mp4".to_string(),
        ]
    );
}

#[test]
fn gif_command_is_exact() {
    assert_eq!(
        gif_command(15, "frames/frame_%04d.png", "out.gif"),
        vec![
            "ffmpeg".to_string(),
            "-y".to_string(),
            "-loglevel".to_string(),
            "error".to_string(),
            "-framerate".to_string(),
            "15".to_string(),
            "-i".to_string(),
            "frames/frame_%04d.png".to_string(),
            "-vf".to_string(),
            GIF_FILTER.to_string(),
            "-loop".to_string(),
            "0".to_string(),
            "out.gif".to_string(),
        ]
    );
    assert_eq!(
        GIF_FILTER,
        "scale=320:-1:flags=neighbor,\
split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse"
    );
}

#[test]
fn ffmpeg_missing_error_is_verbatim() {
    assert_eq!(
        ffmpeg_missing_error(),
        "ffmpeg not found on PATH. Install via your package manager or \
download from https://ffmpeg.org/"
    );
}

// --- RNG seam -------------------------------------------------------------

#[test]
fn rng_is_deterministic_per_seed() {
    let mut a = rng_for_seed(Some(7));
    let mut b = rng_for_seed(Some(7));
    for _ in 0..50 {
        assert_eq!(a.next_u64(), b.next_u64());
    }
}

#[test]
fn rng_helpers_stay_in_range() {
    let mut rng = SimpleRng::new(42);
    for _ in 0..200 {
        let v = rng.randint(0, 10);
        assert!((0..=10).contains(&v));
        let f = rng.uniform(0.3, 0.8);
        assert!((0.3..0.8).contains(&f));
        assert!(rng.choice_index(3) < 3);
    }
    let mut rng = SimpleRng::new(1);
    for _ in 0..20 {
        assert_eq!(rng.randint(5, 5), 5);
    }
}

// --- init counts and ranges -----------------------------------------------

#[test]
fn init_counts_match_upstream() {
    let mut rng = rng_for_seed(Some(42));
    assert_eq!(init_stars(&mut rng, W, H).len(), 15);
    assert_eq!(init_fireflies(&mut rng, W, H).len(), 10);
    assert_eq!(init_leaves(&mut rng, W, H).len(), 12);
    assert_eq!(init_dust_motes(&mut rng, W, H).len(), 20);
    assert_eq!(init_sparkles(&mut rng, W, H).len(), 10);
    assert_eq!(init_rain(&mut rng, W, H).len(), 30);
    assert_eq!(init_bubbles(&mut rng, W, H).len(), 15);
    assert_eq!(init_embers(&mut rng, W, H).len(), 18);
    assert_eq!(init_snowflakes(&mut rng, W, H).len(), 40);
    assert_eq!(init_neon_pulse(&mut rng, W, H).len(), 8);
    assert_eq!(init_heat_shimmer(&mut rng, W, H).len(), 12);
}

#[test]
fn init_ranges_match_upstream() {
    let mut rng = rng_for_seed(Some(42));
    for (x, y) in init_stars(&mut rng, W, H) {
        assert!((0..=W).contains(&x));
        assert!((0..=H / 2).contains(&y));
    }
    for f in init_fireflies(&mut rng, W, H) {
        assert!((20..=W - 20).contains(&f.x));
        assert!((H / 4..=H - 20).contains(&f.y));
        assert!((0.0..PHASE_MAX).contains(&f.phase));
        assert!((0.3..0.8).contains(&f.speed));
    }
    for s in init_sparkles(&mut rng, W, H) {
        assert!((W / 4..=3 * W / 4).contains(&s.x));
        assert!((H / 4..=3 * H / 4).contains(&s.y));
    }
    for r in init_rain(&mut rng, W, H) {
        assert!((0..=W).contains(&r.x));
        assert!((0..=H).contains(&r.y));
        assert!((4.0..8.0).contains(&r.speed));
    }
    for b in init_bubbles(&mut rng, W, H) {
        assert!((20..=W - 20).contains(&b.x));
        assert!((H..=H * 2).contains(&b.y));
        assert!([1, 2].contains(&b.size));
    }
    for e in init_embers(&mut rng, W, H) {
        assert!([(255, 150, 30), (255, 100, 20), (255, 200, 50)].contains(&e.color));
    }
    for f in init_snowflakes(&mut rng, W, H) {
        assert!((0..=W).contains(&f.x));
        assert!((-H..=0).contains(&f.y));
        assert!([2, 3].contains(&f.size));
    }
}

// --- framebuffer seam -----------------------------------------------------

#[test]
fn px_fills_size_and_clips_origin() {
    let mut buf = FrameBuffer::new(8, 8, BLACK);
    px(&mut buf, 2.0, 3.0, (255, 0, 0), 2);
    assert_eq!(buf.get(2, 3), (255, 0, 0));
    assert_eq!(buf.get(3, 3), (255, 0, 0));
    assert_eq!(buf.get(2, 4), (255, 0, 0));
    assert_eq!(buf.get(3, 4), (255, 0, 0));
    assert_eq!(buf.get(0, 0), BLACK);
    px(&mut buf, 99.0, 99.0, (0, 255, 0), 2);
    assert_eq!(buf.get(7, 7), BLACK);
    px(&mut buf, 7.0, 7.0, (0, 0, 255), 2);
    assert_eq!(buf.get(7, 7), (0, 0, 255));
}

#[test]
fn pixel_cross_draws_arms() {
    let mut buf = FrameBuffer::new(16, 16, BLACK);
    pixel_cross(&mut buf, 5.0, 5.0, (1, 2, 3), 1);
    assert_eq!(buf.get(5, 5), (1, 2, 3));
    assert_eq!(buf.get(4, 5), (1, 2, 3));
    assert_eq!(buf.get(6, 5), (1, 2, 3));
    assert_eq!(buf.get(5, 4), (1, 2, 3));
    assert_eq!(buf.get(5, 6), (1, 2, 3));
    assert_eq!(buf.get(4, 4), BLACK);
}

// --- draw gates -----------------------------------------------------------

#[test]
fn stars_draw_only_past_threshold() {
    let mut buf = canvas();
    draw_stars(&mut buf, &[(5, 5)], 0.0);
    assert_eq!(buf.get(5, 5), BLACK);
    let mut buf = canvas();
    draw_stars(&mut buf, &[(5, 5)], FRAC_PI_4);
    assert_eq!(buf.get(5, 5), (255, 255, 220));
    assert_eq!(buf.get(7, 5), (255, 255, 220));
    assert_eq!(buf.get(8, 5), BLACK);
}

#[test]
fn fireflies_skip_dim_phase() {
    let fly = Firefly {
        x: 10,
        y: 10,
        phase: 0.0,
        speed: 0.5,
    };
    let mut buf = canvas();
    draw_fireflies(&mut buf, std::slice::from_ref(&fly), 0.0);
    assert_eq!(buf.get(12, 11), BLACK);
    let mut buf = canvas();
    draw_fireflies(&mut buf, std::slice::from_ref(&fly), FRAC_PI_2);
    assert_eq!(buf.get(12, 11), (200, 255, 100));
}

#[test]
fn leaves_wrap_over_h_plus_40() {
    let leaf = Leaf {
        x: 10,
        y: 0,
        speed: 1.0,
        wobble: 0.02,
        phase: 0.0,
        color: (180, 120, 50),
    };
    let mut buf = canvas();
    draw_leaves(&mut buf, std::slice::from_ref(&leaf), 0.0);
    assert_eq!(buf.get(10, 0), BLACK);
    let mut buf = canvas();
    draw_leaves(&mut buf, std::slice::from_ref(&leaf), 1.0);
    assert_eq!(buf.get(10, 0), (180, 120, 50));
}

#[test]
fn dust_motes_gate_and_rise() {
    let mote = DustMote {
        x: 50,
        y: 50,
        phase: 0.0,
        speed: 0.3,
        amp: 4.0,
    };
    let mut buf = canvas();
    draw_dust_motes(&mut buf, std::slice::from_ref(&mote), 0.0);
    assert_eq!(buf.get(50, 47), BLACK);
    let mut buf = canvas();
    draw_dust_motes(&mut buf, std::slice::from_ref(&mote), 0.5);
    assert_eq!(buf.get(50, 47), (255, 210, 100));
}

#[test]
fn sparkles_draw_only_past_threshold() {
    let sp = Sparkle {
        x: 20,
        y: 20,
        phase: 0.0,
        color: (180, 200, 255),
    };
    let mut buf = canvas();
    draw_sparkles(&mut buf, std::slice::from_ref(&sp), 0.0);
    assert_eq!(buf.get(20, 20), BLACK);
    let mut buf = canvas();
    draw_sparkles(&mut buf, std::slice::from_ref(&sp), FRAC_PI_4);
    assert_eq!(buf.get(20, 20), (180, 200, 255));
}

#[test]
fn rain_falls_with_tail() {
    let drop = RainDrop {
        x: 7,
        y: 0,
        speed: 4.0,
    };
    let mut buf = canvas();
    draw_rain(&mut buf, std::slice::from_ref(&drop), 0.0);
    assert_eq!(buf.get(7, 0), (120, 150, 200));
    assert_eq!(buf.get(7, 4), (100, 130, 180));
}

#[test]
fn lightning_timer_advances_and_flash_resets() {
    let mut state = LightningState {
        timer: 0,
        flash: false,
        rng: SimpleRng::new(1),
    };
    let mut buf = canvas();
    draw_lightning(&mut buf, &mut state, 0.0);
    assert_eq!(state.timer, 1);
    assert!(!state.flash);
    assert_eq!(buf.get(0, 0), BLACK);
    state.flash = true;
    let mut buf = canvas();
    draw_lightning(&mut buf, &mut state, 0.0);
    assert!(!state.flash);
}

#[test]
fn init_lightning_starts_dark() {
    let mut rng = rng_for_seed(Some(3));
    let state = init_lightning(&mut rng);
    assert_eq!(state.timer, 0);
    assert!(!state.flash);
}

#[test]
fn bubbles_draw_only_inside_frame() {
    let hidden = Bubble {
        x: 30,
        y: 200,
        speed: 0.5,
        size: 2,
    };
    let mut buf = canvas();
    draw_bubbles(&mut buf, std::slice::from_ref(&hidden), 0.0);
    assert_eq!(buf.get(30, 60), BLACK);
    // x = 0 makes the `sin(t * 0.5 + x)` offset zero at t = 0, so the bubble
    // draws at its own coordinates; upstream shifts x for any other value.
    let shown = Bubble {
        x: 0,
        y: 60,
        speed: 0.5,
        size: 2,
    };
    let mut buf = canvas();
    draw_bubbles(&mut buf, std::slice::from_ref(&shown), 0.0);
    assert_eq!(buf.get(0, 60), (150, 200, 255));
}

#[test]
fn embers_draw_only_past_threshold() {
    let ember = Ember {
        x: 10,
        y: 10,
        speed: 0.5,
        phase: 0.0,
        color: (255, 150, 30),
    };
    let mut buf = canvas();
    draw_embers(&mut buf, std::slice::from_ref(&ember), 0.0);
    assert_eq!(buf.get(10, 10), BLACK);
    let mut buf = canvas();
    draw_embers(&mut buf, std::slice::from_ref(&ember), 0.5);
    assert_eq!(buf.get(10, 6), (255, 150, 30));
}

#[test]
fn snow_size_selects_cross_or_square() {
    let small = Snowflake {
        x: 0,
        y: 0,
        speed: 0.5,
        wobble: 0.04,
        size: 2,
    };
    let mut buf = canvas();
    draw_snowflakes(&mut buf, std::slice::from_ref(&small), 5.0);
    assert_eq!(buf.get(3, 10), (230, 235, 255));
    let big = Snowflake {
        x: 0,
        y: 0,
        speed: 0.5,
        wobble: 0.04,
        size: 3,
    };
    let mut buf = canvas();
    draw_snowflakes(&mut buf, std::slice::from_ref(&big), 5.0);
    assert_eq!(buf.get(3, 10), (230, 235, 255));
    assert_eq!(buf.get(4, 10), (230, 235, 255));
    assert_eq!(buf.get(3, 11), (230, 235, 255));
}

#[test]
fn neon_and_heat_draw_only_past_threshold() {
    let neon = NeonPoint {
        x: 15,
        y: 15,
        phase: 0.0,
        color: (255, 0, 200),
    };
    let mut buf = canvas();
    draw_neon_pulse(&mut buf, std::slice::from_ref(&neon), 0.0);
    assert_eq!(buf.get(15, 15), BLACK);
    let mut buf = canvas();
    draw_neon_pulse(&mut buf, std::slice::from_ref(&neon), FRAC_PI_4);
    assert_eq!(buf.get(15, 15), (255, 0, 200));
    assert_eq!(buf.get(18, 15), (255, 0, 200));

    let heat = HeatPoint {
        x: 40,
        y: 60,
        phase: 0.0,
    };
    let mut buf = canvas();
    draw_heat_shimmer(&mut buf, std::slice::from_ref(&heat), 0.0);
    assert_eq!(buf.get(41, 60), BLACK);
    let mut buf = canvas();
    draw_heat_shimmer(&mut buf, std::slice::from_ref(&heat), 1.0);
    assert_eq!(buf.get(41, 60), (255, 200, 100));
}

// --- scene assembly -------------------------------------------------------

#[test]
fn scene_layers_init_in_order() {
    let mut rng = rng_for_seed(Some(42));
    let layers = init_scene_layers(&mut rng, W, H, "night").unwrap();
    let names: Vec<&str> = layers.iter().map(layer_name).collect();
    assert_eq!(names, vec!["stars", "fireflies", "leaves"]);
    assert!(init_layer(&mut rng, W, H, "nope").is_none());
    assert_eq!(
        init_scene_layers(&mut rng, W, H, "nope").unwrap_err(),
        unknown_scene_error("nope")
    );
}

#[test]
fn render_frame_is_deterministic_and_advances() {
    let base = FrameBuffer::new(64, 64, (10, 20, 30));
    let mut a = init_scene_layers(&mut rng_for_seed(Some(9)), 64, 64, "night").unwrap();
    let mut b = init_scene_layers(&mut rng_for_seed(Some(9)), 64, 64, "night").unwrap();
    let fa = render_frame(&base, &mut a, 0, 15);
    let fb = render_frame(&base, &mut b, 0, 15);
    assert_eq!(fa, fb);
    assert_ne!(fa, base);
}
