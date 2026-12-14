//! Pixel-art video overlay — procedural animation over a base image.
//!
//! PARITY: optional-skills/creative/pixel-art/scripts/pixel_art_video.py @
//! a6d60ed (whole module, 345 lines).
//!
//! Overlays animated pixel effects (stars, rain, fireflies, ...) onto a base
//! frame and encodes to MP4 (optionally GIF) via ffmpeg. The scene table,
//! layer counts, color literals, placement ranges, and per-frame formulas all
//! mirror upstream. Planning (scene validation, frame counts, ffmpeg argv) is
//! pure; callers spawn the returned argv so tests never need ffmpeg.
//!
//! SEAMS (documented):
//! - PIL (`Image.open`, `ImageDraw`) is not ported (no image dependency).
//!   Callers supply dimensions and drive [`FrameBuffer`]; [`px`] and
//!   [`pixel_cross`] implement the same clipped rectangle/cross writes.
//! - `random.Random` is not ported. [`SimpleRng`] (SplitMix64, std-only)
//!   reproduces the same call shapes — counts, inclusive `randint` bounds,
//!   `uniform` ranges, `choice` sets — and the same seed-fallback (`None` ->
//!   42), but exact coordinates differ from CPython's Mersenne Twister.
//! - `tempfile`/`subprocess` orchestration is not executed here. Use
//!   [`frame_pattern`], [`mp4_command`], and [`gif_command`] to spawn ffmpeg
//!   with identical argv.
//! - `draw_lightning` consumes its layer RNG during the flash sweep. The
//!   lightning state therefore owns a fork of the scene RNG (seeded from one
//!   `next_u64`), rather than aliasing the shared instance.

use std::path::PathBuf;

/// Default scene for the CLI (`--scene`).
pub const DEFAULT_SCENE: &str = "night";
/// Default animation length in seconds (`--duration`).
pub const DEFAULT_DURATION: i64 = 6;
/// Default frames per second (`--fps`, retro feel).
pub const DEFAULT_FPS: i64 = 15;
/// Seed used when the caller passes `None` (upstream `else 42`).
pub const DEFAULT_SEED_FALLBACK: u64 = 42;

/// Upstream phase bound is the literal `6.28`, not `TAU`. The division keeps
/// the exact f64 value and avoids the `approx_constant` lint.
pub const PHASE_MAX: f64 = 628.0 / 100.0;

/// All scene names, alphabetically sorted (mirrors `sorted(SCENES)`).
pub const SCENE_NAMES_SORTED: [&str; 12] = [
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
];

/// All layer names (`_LAYERS` keys).
pub const LAYER_NAMES: [&str; 12] = [
    "stars",
    "fireflies",
    "leaves",
    "dust_motes",
    "sparkles",
    "rain",
    "lightning",
    "bubbles",
    "embers",
    "snowflakes",
    "neon_pulse",
    "heat_shimmer",
];

const NIGHT: [&str; 3] = ["stars", "fireflies", "leaves"];
const DUSK: [&str; 2] = ["fireflies", "sparkles"];
const TAVERN: [&str; 2] = ["dust_motes", "sparkles"];
const INDOOR: [&str; 1] = ["dust_motes"];
const URBAN: [&str; 2] = ["rain", "neon_pulse"];
const NATURE: [&str; 2] = ["leaves", "fireflies"];
const MAGIC: [&str; 2] = ["sparkles", "fireflies"];
const STORM: [&str; 2] = ["rain", "lightning"];
const UNDERWATER: [&str; 2] = ["bubbles", "sparkles"];
const FIRE: [&str; 2] = ["embers", "sparkles"];
const SNOW: [&str; 2] = ["snowflakes", "sparkles"];
const DESERT: [&str; 2] = ["heat_shimmer", "dust_motes"];

/// Layers for a scene key (`SCENES`), or `None` for an unknown scene.
pub fn scene_layers(scene: &str) -> Option<&'static [&'static str]> {
    match scene {
        "night" => Some(&NIGHT),
        "dusk" => Some(&DUSK),
        "tavern" => Some(&TAVERN),
        "indoor" => Some(&INDOOR),
        "urban" => Some(&URBAN),
        "nature" => Some(&NATURE),
        "magic" => Some(&MAGIC),
        "storm" => Some(&STORM),
        "underwater" => Some(&UNDERWATER),
        "fire" => Some(&FIRE),
        "snow" => Some(&SNOW),
        "desert" => Some(&DESERT),
        _ => None,
    }
}

/// Sorted scene list (mirrors `sorted(SCENES)`).
pub fn sorted_scenes() -> Vec<&'static str> {
    SCENE_NAMES_SORTED.to_vec()
}

/// `ValueError` text for an unknown scene (single-quoted, Python repr style).
pub fn unknown_scene_error(scene: &str) -> String {
    let mut list = String::from("[");
    for (i, name) in SCENE_NAMES_SORTED.iter().enumerate() {
        if i > 0 {
            list.push_str(", ");
        }
        list.push('\'');
        list.push_str(name);
        list.push('\'');
    }
    list.push(']');
    format!("Unknown scene '{scene}'. Choose from: {list}")
}

/// GIF sibling path (upstream `output.rsplit(".", 1)[0] + ".gif"`).
pub fn gif_path_for_output(output: &str) -> String {
    match output.rfind('.') {
        Some(idx) => format!("{}.gif", &output[..idx]),
        None => format!("{output}.gif"),
    }
}

/// Total frames (`n_frames = fps * duration`).
pub fn frame_count(fps: i64, duration: i64) -> i64 {
    fps * duration
}

/// Timestamp of a frame (`t = frame_idx / fps`).
pub fn frame_time(frame_idx: i64, fps: i64) -> f64 {
    frame_idx as f64 / fps as f64
}

/// Frame glob inside the temp dir (`frame_%04d.png`).
pub fn frame_pattern(frames_dir: &str) -> String {
    format!("{frames_dir}/frame_%04d.png")
}

/// Exact upstream ffmpeg argv for the MP4 encode.
pub fn mp4_command(fps: i64, pattern: &str, output: &str) -> Vec<String> {
    vec![
        "ffmpeg".to_string(),
        "-y".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-framerate".to_string(),
        fps.to_string(),
        "-i".to_string(),
        pattern.to_string(),
        "-c:v".to_string(),
        "libx264".to_string(),
        "-pix_fmt".to_string(),
        "yuv420p".to_string(),
        "-crf".to_string(),
        "18".to_string(),
        output.to_string(),
    ]
}

/// Palette-gen video filter used for the GIF sibling encode.
pub const GIF_FILTER: &str = "scale=320:-1:flags=neighbor,\
split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse";

/// Exact upstream ffmpeg argv for the GIF sibling encode.
pub fn gif_command(fps: i64, pattern: &str, gif_path: &str) -> Vec<String> {
    vec![
        "ffmpeg".to_string(),
        "-y".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-framerate".to_string(),
        fps.to_string(),
        "-i".to_string(),
        pattern.to_string(),
        "-vf".to_string(),
        GIF_FILTER.to_string(),
        "-loop".to_string(),
        "0".to_string(),
        gif_path.to_string(),
    ]
}

/// Verbatim upstream `RuntimeError` text when ffmpeg is absent.
const FFMPEG_MISSING: &str = "ffmpeg not found on PATH. Install via your package manager or \
    download from https://ffmpeg.org/";

/// Verbatim upstream `RuntimeError` text when ffmpeg is absent.
pub fn ffmpeg_missing_error() -> String {
    FFMPEG_MISSING.to_string()
}

/// `shutil.which("ffmpeg")` analog (existence-only PATH search).
pub fn find_ffmpeg() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join("ffmpeg"))
        .find(|cand| cand.is_file())
}

/// Upstream `_ensure_ffmpeg` (raises when ffmpeg is absent).
pub fn ensure_ffmpeg() -> Result<(), String> {
    match find_ffmpeg() {
        Some(_) => Ok(()),
        None => Err(ffmpeg_missing_error()),
    }
}

// ---------------------------------------------------------------------------
// Deterministic RNG (std-only SplitMix64 seam for `random.Random`)
// ---------------------------------------------------------------------------

/// Deterministic RNG: `randint` is inclusive, `uniform` is half-open scaled.
#[derive(Debug, Clone)]
pub struct SimpleRng {
    state: u64,
}

impl SimpleRng {
    /// Seed the generator.
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Next raw word (SplitMix64).
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Float in `[0, 1)` (53-bit precision, mirrors `random()`).
    pub fn next_f64(&mut self) -> f64 {
        const DIV: f64 = (1u64 << 53) as f64;
        ((self.next_u64() >> 11) as f64) / DIV
    }

    /// Inclusive randint (panics when `low > high`, like upstream).
    pub fn randint(&mut self, low: i32, high: i32) -> i32 {
        assert!(low <= high, "randint empty range");
        let span = (high as i64 - low as i64 + 1) as u64;
        (self.next_u64() % span) as i32 + low
    }

    /// Uniform float in `[low, high)`.
    pub fn uniform(&mut self, low: f64, high: f64) -> f64 {
        low + self.next_f64() * (high - low)
    }

    /// Index into a choice list (`int(random() * len)`).
    pub fn choice_index(&mut self, len: usize) -> usize {
        assert!(len > 0, "choice empty sequence");
        (self.next_f64() * len as f64) as usize
    }

    /// Fork a child stream (used for the lightning layer's owned RNG).
    pub fn fork(&mut self) -> Self {
        Self::new(self.next_u64())
    }
}

/// Seed mapping (`seed if seed is not None else 42`).
pub fn rng_for_seed(seed: Option<u64>) -> SimpleRng {
    SimpleRng::new(seed.unwrap_or(DEFAULT_SEED_FALLBACK))
}

// ---------------------------------------------------------------------------
// Framebuffer (`ImageDraw` seam)
// ---------------------------------------------------------------------------

/// RGB pixel.
pub type Rgb = (u8, u8, u8);

/// Row-major RGB buffer; the PIL canvas seam.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameBuffer {
    width: i32,
    height: i32,
    pixels: Vec<Rgb>,
}

impl FrameBuffer {
    /// Blank buffer filled with `fill`.
    pub fn new(width: i32, height: i32, fill: Rgb) -> Self {
        assert!(width > 0 && height > 0, "empty canvas");
        Self {
            width,
            height,
            pixels: vec![fill; (width as usize) * (height as usize)],
        }
    }

    /// Canvas width.
    pub fn width(&self) -> i32 {
        self.width
    }

    /// Canvas height.
    pub fn height(&self) -> i32 {
        self.height
    }

    /// Pixel at `(x, y)` (caller guarantees bounds).
    pub fn get(&self, x: i32, y: i32) -> Rgb {
        self.pixels[(y as usize) * (self.width as usize) + (x as usize)]
    }

    fn set(&mut self, x: i32, y: i32, color: Rgb) {
        if (0..self.width).contains(&x) && (0..self.height).contains(&y) {
            let idx = (y as usize) * (self.width as usize) + (x as usize);
            self.pixels[idx] = color;
        }
    }
}

/// Upstream `_px`: truncate to int, clip the origin, fill `size x size`.
pub fn px(buf: &mut FrameBuffer, x: f64, y: f64, color: Rgb, size: i32) {
    let x = x as i32;
    let y = y as i32;
    if (0..buf.width).contains(&x) && (0..buf.height).contains(&y) {
        for dy in 0..size {
            for dx in 0..size {
                buf.set(x + dx, y + dy, color);
            }
        }
    }
}

/// Upstream `_pixel_cross`: horizontal + vertical 1px arms through `(x, y)`.
pub fn pixel_cross(buf: &mut FrameBuffer, x: f64, y: f64, color: Rgb, arm: i32) {
    let x = x as i32;
    let y = y as i32;
    for i in -arm..=arm {
        px(buf, (x + i) as f64, y as f64, color, 1);
        px(buf, x as f64, (y + i) as f64, color, 1);
    }
}

// ---------------------------------------------------------------------------
// Layer state (init/draw pairs)
// ---------------------------------------------------------------------------

/// Firefly particle.
#[derive(Debug, Clone, PartialEq)]
pub struct Firefly {
    pub x: i32,
    pub y: i32,
    pub phase: f64,
    pub speed: f64,
}

/// Falling-leaf particle.
#[derive(Debug, Clone, PartialEq)]
pub struct Leaf {
    pub x: i32,
    pub y: i32,
    pub speed: f64,
    pub wobble: f64,
    pub phase: f64,
    pub color: Rgb,
}

/// Tavern dust mote.
#[derive(Debug, Clone, PartialEq)]
pub struct DustMote {
    pub x: i32,
    pub y: i32,
    pub phase: f64,
    pub speed: f64,
    pub amp: f64,
}

/// Sparkle point.
#[derive(Debug, Clone, PartialEq)]
pub struct Sparkle {
    pub x: i32,
    pub y: i32,
    pub phase: f64,
    pub color: Rgb,
}

/// Rain streak head.
#[derive(Debug, Clone, PartialEq)]
pub struct RainDrop {
    pub x: i32,
    pub y: i32,
    pub speed: f64,
}

/// Lightning sweep state (owns a forked RNG).
#[derive(Debug, Clone)]
pub struct LightningState {
    pub timer: i64,
    pub flash: bool,
    pub rng: SimpleRng,
}

/// Rising bubble.
#[derive(Debug, Clone, PartialEq)]
pub struct Bubble {
    pub x: i32,
    pub y: i32,
    pub speed: f64,
    pub size: i32,
}

/// Rising ember.
#[derive(Debug, Clone, PartialEq)]
pub struct Ember {
    pub x: i32,
    pub y: i32,
    pub speed: f64,
    pub phase: f64,
    pub color: Rgb,
}

/// Snowflake.
#[derive(Debug, Clone, PartialEq)]
pub struct Snowflake {
    pub x: i32,
    pub y: i32,
    pub speed: f64,
    pub wobble: f64,
    pub size: i32,
}

/// Neon pulse point.
#[derive(Debug, Clone, PartialEq)]
pub struct NeonPoint {
    pub x: i32,
    pub y: i32,
    pub phase: f64,
    pub color: Rgb,
}

/// Heat-shimmer point.
#[derive(Debug, Clone, PartialEq)]
pub struct HeatPoint {
    pub x: i32,
    pub y: i32,
    pub phase: f64,
}

const LEAF_COLORS: [Rgb; 3] = [(180, 120, 50), (160, 100, 40), (200, 140, 60)];
const SPARKLE_COLORS: [Rgb; 3] = [(180, 200, 255), (255, 220, 150), (200, 180, 255)];
const EMBER_COLORS: [Rgb; 3] = [(255, 150, 30), (255, 100, 20), (255, 200, 50)];
const NEON_COLORS: [Rgb; 3] = [(255, 0, 200), (0, 255, 255), (255, 50, 150)];

/// 15 stars across the top half.
pub fn init_stars(rng: &mut SimpleRng, w: i32, h: i32) -> Vec<(i32, i32)> {
    (0..15)
        .map(|_| (rng.randint(0, w), rng.randint(0, h / 2)))
        .collect()
}

/// Twinkle the stars whose phase passes the `0.65` gate.
pub fn draw_stars(buf: &mut FrameBuffer, stars: &[(i32, i32)], t: f64) {
    for (i, (sx, sy)) in stars.iter().enumerate() {
        if (t * 2.0 + i as f64 * 0.7).sin() > 0.65 {
            pixel_cross(buf, *sx as f64, *sy as f64, (255, 255, 220), 2);
        }
    }
}

/// 10 wandering fireflies.
pub fn init_fireflies(rng: &mut SimpleRng, w: i32, h: i32) -> Vec<Firefly> {
    (0..10)
        .map(|_| Firefly {
            x: rng.randint(20, w - 20),
            y: rng.randint(h / 4, h - 20),
            phase: rng.uniform(0.0, PHASE_MAX),
            speed: rng.uniform(0.3, 0.8),
        })
        .collect()
}

/// Blink and drift the fireflies (skips the dim phase below `0.15`).
pub fn draw_fireflies(buf: &mut FrameBuffer, flies: &[Firefly], t: f64) {
    for f in flies {
        if (t * 1.5 + f.phase).sin() < 0.15 {
            continue;
        }
        px(
            buf,
            f.x as f64 + (t * f.speed + f.phase).sin() * 3.0,
            f.y as f64 + (t * f.speed * 0.7).cos() * 2.0,
            (200, 255, 100),
            2,
        );
    }
}

/// 12 falling leaves.
pub fn init_leaves(rng: &mut SimpleRng, w: i32, h: i32) -> Vec<Leaf> {
    (0..12)
        .map(|_| Leaf {
            x: rng.randint(0, w),
            y: rng.randint(-h, 0),
            speed: rng.uniform(0.5, 1.5),
            wobble: rng.uniform(0.02, 0.05),
            phase: rng.uniform(0.0, PHASE_MAX),
            color: LEAF_COLORS[rng.choice_index(LEAF_COLORS.len())],
        })
        .collect()
}

/// Fall and sway the leaves, wrapping over `H + 40`.
pub fn draw_leaves(buf: &mut FrameBuffer, leaves: &[Leaf], t: f64) {
    let h = buf.height() as f64;
    for leaf in leaves {
        let x = leaf.x as f64 + (t * leaf.wobble + leaf.phase).sin() * 15.0;
        let y = (leaf.y as f64 + t * leaf.speed * 20.0).rem_euclid(h + 40.0) - 20.0;
        px(buf, x, y, leaf.color, 2);
    }
}

/// 20 floating dust motes.
pub fn init_dust_motes(rng: &mut SimpleRng, w: i32, h: i32) -> Vec<DustMote> {
    (0..20)
        .map(|_| DustMote {
            x: rng.randint(30, w - 30),
            y: rng.randint(30, h - 30),
            phase: rng.uniform(0.0, PHASE_MAX),
            speed: rng.uniform(0.2, 0.5),
            amp: rng.uniform(2.0, 6.0),
        })
        .collect()
}

/// Shimmer the motes whose phase passes the `0.3` gate.
pub fn draw_dust_motes(buf: &mut FrameBuffer, motes: &[DustMote], t: f64) {
    let h = buf.height() as f64;
    for m in motes {
        if (t * 2.0 + m.phase).sin() > 0.3 {
            px(
                buf,
                m.x as f64 + (t * 0.3 + m.phase).sin() * m.amp,
                m.y as f64 - (m.speed * t * 15.0).rem_euclid(h),
                (255, 210, 100),
                1,
            );
        }
    }
}

/// 10 sparkles in the central half.
pub fn init_sparkles(rng: &mut SimpleRng, w: i32, h: i32) -> Vec<Sparkle> {
    (0..10)
        .map(|_| Sparkle {
            x: rng.randint(w / 4, 3 * w / 4),
            y: rng.randint(h / 4, 3 * h / 4),
            phase: rng.uniform(0.0, PHASE_MAX),
            color: SPARKLE_COLORS[rng.choice_index(SPARKLE_COLORS.len())],
        })
        .collect()
}

/// Flash the sparkles whose phase passes the `0.6` gate.
pub fn draw_sparkles(buf: &mut FrameBuffer, sparkles: &[Sparkle], t: f64) {
    for s in sparkles {
        if (t * 1.8 + s.phase).sin() > 0.6 {
            pixel_cross(buf, s.x as f64, s.y as f64, s.color, 2);
        }
    }
}

/// 30 rain streaks.
pub fn init_rain(rng: &mut SimpleRng, w: i32, h: i32) -> Vec<RainDrop> {
    (0..30)
        .map(|_| RainDrop {
            x: rng.randint(0, w),
            y: rng.randint(0, h),
            speed: rng.uniform(4.0, 8.0),
        })
        .collect()
}

/// Fall the rain, wrapping over `H`, with a dimmer 4px tail.
pub fn draw_rain(buf: &mut FrameBuffer, rain: &[RainDrop], t: f64) {
    let h = buf.height() as f64;
    for r in rain {
        let y = (r.y as f64 + t * r.speed * 20.0).rem_euclid(h);
        px(buf, r.x as f64, y, (120, 150, 200), 1);
        px(buf, r.x as f64, y + 4.0, (100, 130, 180), 1);
    }
}

/// Lightning sweep state (timer starts at 0, no flash).
pub fn init_lightning(rng: &mut SimpleRng) -> LightningState {
    LightningState {
        timer: 0,
        flash: false,
        rng: rng.fork(),
    }
}

/// Advance the lightning timer and strobe the sky third on a flash frame.
pub fn draw_lightning(buf: &mut FrameBuffer, state: &mut LightningState, _t: f64) {
    state.timer += 1;
    if state.timer > 45 && state.rng.next_f64() < 0.04 {
        state.flash = true;
        state.timer = 0;
    }
    if state.flash {
        let w = buf.width();
        let h = buf.height();
        let mut x = 0;
        while x < w {
            let mut y = 0;
            while y < h / 3 {
                if state.rng.next_f64() < 0.12 {
                    px(buf, x as f64, y as f64, (255, 255, 240), 2);
                }
                y += 3;
            }
            x += 4;
        }
        state.flash = false;
    }
}

/// 15 rising bubbles (spawned below the frame).
pub fn init_bubbles(rng: &mut SimpleRng, w: i32, h: i32) -> Vec<Bubble> {
    const SIZES: [i32; 3] = [1, 2, 2];
    (0..15)
        .map(|_| Bubble {
            x: rng.randint(20, w - 20),
            y: rng.randint(h, h * 2),
            speed: rng.uniform(0.3, 0.8),
            size: SIZES[rng.choice_index(SIZES.len())],
        })
        .collect()
}

/// Rise the bubbles, drawing only while inside the frame.
pub fn draw_bubbles(buf: &mut FrameBuffer, bubbles: &[Bubble], t: f64) {
    let h = buf.height() as f64;
    for b in bubbles {
        let x = b.x as f64 + (t * 0.5 + b.x as f64).sin() * 3.0;
        let y = b.y as f64 - (t * b.speed * 20.0).rem_euclid(h + 40.0);
        if (0.0..h).contains(&y) {
            px(buf, x, y, (150, 200, 255), b.size);
        }
    }
}

/// 18 rising embers.
pub fn init_embers(rng: &mut SimpleRng, w: i32, h: i32) -> Vec<Ember> {
    (0..18)
        .map(|_| Ember {
            x: rng.randint(0, w),
            y: rng.randint(0, h),
            speed: rng.uniform(0.3, 0.9),
            phase: rng.uniform(0.0, PHASE_MAX),
            color: EMBER_COLORS[rng.choice_index(EMBER_COLORS.len())],
        })
        .collect()
}

/// Rise and flicker the embers (draws past the `0.2` gate).
pub fn draw_embers(buf: &mut FrameBuffer, embers: &[Ember], t: f64) {
    let h = buf.height() as f64;
    for e in embers {
        let x = e.x as f64 + (t * 0.4 + e.phase).sin() * 5.0;
        let y = e.y as f64 - (t * e.speed * 15.0).rem_euclid(h);
        if (t * 2.5 + e.phase).sin() > 0.2 {
            px(buf, x, y, e.color, 2);
        }
    }
}

/// 40 snowfall flakes.
pub fn init_snowflakes(rng: &mut SimpleRng, w: i32, h: i32) -> Vec<Snowflake> {
    const SIZES: [i32; 3] = [2, 2, 3];
    (0..40)
        .map(|_| Snowflake {
            x: rng.randint(0, w),
            y: rng.randint(-h, 0),
            speed: rng.uniform(0.3, 0.6),
            wobble: rng.uniform(0.04, 0.09),
            size: SIZES[rng.choice_index(SIZES.len())],
        })
        .collect()
}

/// Fall and sway the snow, wrapping over `H + 20`.
pub fn draw_snowflakes(buf: &mut FrameBuffer, flakes: &[Snowflake], t: f64) {
    let h = buf.height() as f64;
    for f in flakes {
        let x = f.x as f64 + (t * f.wobble + f.x as f64).sin() * 20.0;
        let y = (f.y as f64 + t * f.speed * 8.0).rem_euclid(h + 20.0) - 10.0;
        if f.size >= 3 {
            pixel_cross(buf, x, y, (230, 235, 255), 1);
        } else {
            px(buf, x, y, (230, 235, 255), 2);
        }
    }
}

/// 8 neon pulse points.
pub fn init_neon_pulse(rng: &mut SimpleRng, w: i32, h: i32) -> Vec<NeonPoint> {
    (0..8)
        .map(|_| NeonPoint {
            x: rng.randint(0, w),
            y: rng.randint(0, h),
            phase: rng.uniform(0.0, PHASE_MAX),
            color: NEON_COLORS[rng.choice_index(NEON_COLORS.len())],
        })
        .collect()
}

/// Pulse the neon points past the `0.5` gate.
pub fn draw_neon_pulse(buf: &mut FrameBuffer, points: &[NeonPoint], t: f64) {
    for p in points {
        if (t * 2.5 + p.phase).sin() > 0.5 {
            pixel_cross(buf, p.x as f64, p.y as f64, p.color, 3);
        }
    }
}

/// 12 heat-shimmer points along the lower half.
pub fn init_heat_shimmer(rng: &mut SimpleRng, w: i32, h: i32) -> Vec<HeatPoint> {
    (0..12)
        .map(|_| HeatPoint {
            x: rng.randint(0, w),
            y: rng.randint(h / 2, h),
            phase: rng.uniform(0.0, PHASE_MAX),
        })
        .collect()
}

/// Wobble the heat points, drawing past the `|sin| > 0.6` gate.
pub fn draw_heat_shimmer(buf: &mut FrameBuffer, points: &[HeatPoint], t: f64) {
    for p in points {
        let x = p.x as f64 + (t * 0.8 + p.phase).sin() * 2.0;
        let y = p.y as f64 + (t * 1.2 + p.phase).sin() * 1.0;
        if (t * 1.5 + p.phase).sin().abs() > 0.6 {
            px(buf, x, y, (255, 200, 100), 1);
        }
    }
}

// ---------------------------------------------------------------------------
// Scene assembly
// ---------------------------------------------------------------------------

/// One initialized animation layer.
#[derive(Debug, Clone)]
pub enum Layer {
    /// Twinkling stars.
    Stars(Vec<(i32, i32)>),
    /// Drifting fireflies.
    Fireflies(Vec<Firefly>),
    /// Falling leaves.
    Leaves(Vec<Leaf>),
    /// Floating dust motes.
    DustMotes(Vec<DustMote>),
    /// Flashing sparkles.
    Sparkles(Vec<Sparkle>),
    /// Falling rain.
    Rain(Vec<RainDrop>),
    /// Lightning sweep.
    Lightning(LightningState),
    /// Rising bubbles.
    Bubbles(Vec<Bubble>),
    /// Rising embers.
    Embers(Vec<Ember>),
    /// Falling snow.
    Snowflakes(Vec<Snowflake>),
    /// Neon pulses.
    NeonPulse(Vec<NeonPoint>),
    /// Heat shimmer.
    HeatShimmer(Vec<HeatPoint>),
}

/// Layer key for a [`Layer`].
pub fn layer_name(layer: &Layer) -> &'static str {
    match layer {
        Layer::Stars(_) => "stars",
        Layer::Fireflies(_) => "fireflies",
        Layer::Leaves(_) => "leaves",
        Layer::DustMotes(_) => "dust_motes",
        Layer::Sparkles(_) => "sparkles",
        Layer::Rain(_) => "rain",
        Layer::Lightning(_) => "lightning",
        Layer::Bubbles(_) => "bubbles",
        Layer::Embers(_) => "embers",
        Layer::Snowflakes(_) => "snowflakes",
        Layer::NeonPulse(_) => "neon_pulse",
        Layer::HeatShimmer(_) => "heat_shimmer",
    }
}

/// Initialize one layer by name (`_LAYERS` lookup).
pub fn init_layer(rng: &mut SimpleRng, w: i32, h: i32, name: &str) -> Option<Layer> {
    match name {
        "stars" => Some(Layer::Stars(init_stars(rng, w, h))),
        "fireflies" => Some(Layer::Fireflies(init_fireflies(rng, w, h))),
        "leaves" => Some(Layer::Leaves(init_leaves(rng, w, h))),
        "dust_motes" => Some(Layer::DustMotes(init_dust_motes(rng, w, h))),
        "sparkles" => Some(Layer::Sparkles(init_sparkles(rng, w, h))),
        "rain" => Some(Layer::Rain(init_rain(rng, w, h))),
        "lightning" => Some(Layer::Lightning(init_lightning(rng))),
        "bubbles" => Some(Layer::Bubbles(init_bubbles(rng, w, h))),
        "embers" => Some(Layer::Embers(init_embers(rng, w, h))),
        "snowflakes" => Some(Layer::Snowflakes(init_snowflakes(rng, w, h))),
        "neon_pulse" => Some(Layer::NeonPulse(init_neon_pulse(rng, w, h))),
        "heat_shimmer" => Some(Layer::HeatShimmer(init_heat_shimmer(rng, w, h))),
        _ => None,
    }
}

/// Draw one layer at time `t` (upstream `draw_fn(draw, state, t, W, H)`).
pub fn draw_layer(buf: &mut FrameBuffer, layer: &mut Layer, t: f64) {
    match layer {
        Layer::Stars(s) => draw_stars(buf, s, t),
        Layer::Fireflies(f) => draw_fireflies(buf, f, t),
        Layer::Leaves(l) => draw_leaves(buf, l, t),
        Layer::DustMotes(m) => draw_dust_motes(buf, m, t),
        Layer::Sparkles(s) => draw_sparkles(buf, s, t),
        Layer::Rain(r) => draw_rain(buf, r, t),
        Layer::Lightning(s) => draw_lightning(buf, s, t),
        Layer::Bubbles(b) => draw_bubbles(buf, b, t),
        Layer::Embers(e) => draw_embers(buf, e, t),
        Layer::Snowflakes(f) => draw_snowflakes(buf, f, t),
        Layer::NeonPulse(p) => draw_neon_pulse(buf, p, t),
        Layer::HeatShimmer(p) => draw_heat_shimmer(buf, p, t),
    }
}

/// Initialize every layer for a scene, in `SCENES` order.
pub fn init_scene_layers(
    rng: &mut SimpleRng,
    w: i32,
    h: i32,
    scene: &str,
) -> Result<Vec<Layer>, String> {
    let names = scene_layers(scene).ok_or_else(|| unknown_scene_error(scene))?;
    let mut layers = Vec::with_capacity(names.len());
    for name in names {
        let layer = init_layer(rng, w, h, name).expect("scene table only names known layers");
        layers.push(layer);
    }
    Ok(layers)
}

/// Render one frame over a base fill at time `t`.
pub fn render_frame(
    base: &FrameBuffer,
    layers: &mut [Layer],
    frame_idx: i64,
    fps: i64,
) -> FrameBuffer {
    let mut canvas = base.clone();
    let t = frame_time(frame_idx, fps);
    for layer in layers.iter_mut() {
        draw_layer(&mut canvas, layer, t);
    }
    canvas
}
