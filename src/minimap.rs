// Minimap "last seen" tracker: finds enemy champion icons on the minimap via
// template matching against Data Dragon portraits, and keeps a ghost marker at
// each champion's last seen position (at map-relative coordinates) until the
// champion is seen again.
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

const TMPL: usize = 28; // template grid size (grayscale)
const ICON_RATIO: f32 = 0.092; // icon diameter relative to minimap size
pub const ICON_DRAW: usize = 56; // faded portrait size for the ghost marker
/// Seconds a champion must be missing before its ghost is shown.
pub const GHOST_DELAY_SECS: u64 = 3;
/// Ghosts older than this are deleted even if the champion was never seen again.
pub const GHOST_MAX_AGE_SECS: u64 = 30;

pub struct MinimapRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Debug)]
pub struct GhostView {
    pub name: String,
    pub letter: String,
    pub x: f32, // 0..1 of minimap width
    pub y: f32,
    pub age_s: u64,
    pub visible: bool, // true = champion currently seen on minimap
    /// Faded champion portrait (ICON_DRAW x ICON_DRAW premultiplied BGRA),
    /// drawn instead of the letter.
    pub icon: Option<Arc<Vec<u8>>>,
}

struct Template {
    rgb: Vec<f32>, // TMPL x TMPL x 3 (R,G,B interleaved), 0..1
    faded: Arc<Vec<u8>>, // ICON_DRAW x ICON_DRAW BGRA faded portrait on black
}

#[derive(Clone)]
struct Ghost {
    name: String,
    letter: String,
    x: f32,
    y: f32,
    last_seen: Instant,
    visible: bool,
    icon: Option<Arc<Vec<u8>>>,
}

pub struct Tracker {
    pub enemies: Vec<String>,
    templates: HashMap<String, Template>,
    ghosts: Vec<Ghost>,
    /// Per-champion consecutive strong-hit confirmation: (x, y, hit count).
    hits: HashMap<String, (f32, f32, u32)>,
    /// Downsampled minimap signature to skip work when the map didn't change.
    gate: Option<Vec<u8>>,
    /// Last frame's classified blobs: (x, y, name, score, ring) in map fractions.
    last_class: Vec<(f32, f32, String, f32, f32)>,
    last_probe: Instant,
    pub last_debug: String,
}

fn parse_game_cfg() -> (f32, bool) {
    // MinimapScale (0-3ish) and FlipMiniMap from game.cfg
    let mut scale = 1.0f32;
    let mut flip = false;
    if let Ok(text) = std::fs::read_to_string(r"C:\Riot Games\League of Legends\Config\game.cfg") {
        for line in text.lines() {
            let l = line.trim();
            if let Some(v) = l.strip_prefix("MinimapScale=") {
                if let Ok(n) = v.trim().parse::<f32>() {
                    if n.is_finite() && n >= 0.0 && n <= 5.0 {
                        scale = n;
                    }
                }
            } else if let Some(v) = l.strip_prefix("FlipMiniMap=") {
                flip = v.trim() != "0";
            }
        }
    }
    (scale, flip)
}

pub fn minimap_rect() -> Option<MinimapRect> {
    let (cx, cy, cw, ch) = crate::pixels::league_client_rect()?;
    let (scale, flip) = parse_game_cfg();
    let res = ch as f32 / 1440.0;
    let base = 507.0 / 1.75;
    let size = (base * res * (1.0 + 0.25 * scale)).round() as i32;
    let right = (25.0 * res).round() as i32;
    let bottom = (27.0 * res).round() as i32;
    if size <= 0 {
        return None;
    }
    let x = if flip { cx + right } else { cx + cw - right - size };
    let y = cy + ch - bottom - size;
    Some(MinimapRect { x, y, w: size, h: size })
}

/// Learned minimap-icon templates live next to the cached DDragon portraits.
fn learned_dir() -> std::path::PathBuf {
    std::env::var("APPDATA")
        .map(|a| {
            std::path::PathBuf::from(a)
                .join("lightlolhelper")
                .join("minimap_icons")
        })
        .unwrap_or_else(|_| std::path::PathBuf::from("minimap_icons"))
}

fn learned_file(name: &str) -> std::path::PathBuf {
    let safe: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '\'' { c } else { '_' })
        .collect();
    learned_dir().join(format!("{safe}.png"))
}

fn load_learned_rgb(name: &str) -> Option<Vec<f32>> {
    let bytes = std::fs::read(learned_file(name)).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    let small = image::imageops::resize(
        &img.to_rgb8(),
        TMPL as u32,
        TMPL as u32,
        image::imageops::FilterType::Triangle,
    );
    let mut v = Vec::with_capacity(TMPL * TMPL * 3);
    for p in small.pixels() {
        v.push(p[0] as f32 / 255.0);
        v.push(p[1] as f32 / 255.0);
        v.push(p[2] as f32 / 255.0);
    }
    Some(v)
}

/// Save the centre `d`Ã—`d` crop around (cx, cy) as the champion's learned
/// minimap template. Returns true if a new file was written.
fn save_learned_icon(
    name: &str,
    crop: &crate::pixels::Crop,
    cx: i32,
    cy: i32,
    d: usize,
) -> bool {
    let path = learned_file(name);
    if path.exists() {
        return false;
    }
    let _ = std::fs::create_dir_all(learned_dir());
    let d = d as i32;
    let x0 = cx - d / 2;
    let y0 = cy - d / 2;
    let cw = crop.width as i32;
    let ch = crop.height as i32;
    if x0 < 0 || y0 < 0 || x0 + d > cw || y0 + d > ch {
        return false;
    }
    let mut out = Vec::with_capacity((d * d * 3) as usize);
    for yy in y0..y0 + d {
        for xx in x0..x0 + d {
            let i = ((yy * cw + xx) * 4) as usize;
            out.push(crop.bgra[i + 2]);
            out.push(crop.bgra[i + 1]);
            out.push(crop.bgra[i]);
        }
    }
    image::save_buffer(&path, &out, d as u32, d as u32, image::ExtendedColorType::Rgb8)
        .is_ok()
}

/// Download (and cache) Data Dragon champion portraits for the enemy team.
pub fn ensure_templates(
    client: &reqwest::blocking::Client,
    tracker: &mut Tracker,
    enemies: &[String],
) {
    if enemies.is_empty() {
        return;
    }
    // A new game brings a new enemy roster: only skip if every enemy
    // (regardless of champions cached from earlier games) has a template.
    if enemies.iter().all(|e| tracker.templates.contains_key(e)) {
        tracker.enemies = enemies.to_vec();
        return;
    }
    if tracker.last_probe.elapsed() < Duration::from_secs(3) {
        return;
    }
    tracker.last_probe = Instant::now();
    let cache = std::env::var("APPDATA")
        .map(|a| std::path::PathBuf::from(a).join("lightlolhelper").join("icons"))
        .unwrap_or_else(|_| std::path::PathBuf::from("icons"));
    let _ = std::fs::create_dir_all(&cache);

    let version = match client
        .get("https://ddragon.leagueoflegends.com/api/versions.json")
        .send()
        .and_then(|r| r.json::<Vec<String>>())
    {
        Ok(v) if !v.is_empty() => v[0].clone(),
        _ => return,
    };
    let champ_map: HashMap<String, String> = match client
        .get(format!(
            "https://ddragon.leagueoflegends.com/cdn/{version}/data/en_US/champion.json"
        ))
        .send()
        .and_then(|r| r.json::<serde_json::Value>())
    {
        Ok(v) => v["data"]
            .as_object()
            .map(|m| {
                m.values()
                    .filter_map(|c| {
                        Some((
                            c["name"].as_str()?.to_string(),
                            c["id"].as_str()?.to_string(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Err(_) => return,
    };
    for name in enemies {
        if tracker.templates.contains_key(name) {
            continue;
        }
        let id = champ_map.get(name).cloned().unwrap_or_else(|| name.replace([' ', '\'', '.'], ""));
        let file = cache.join(format!("{id}.png"));
        let bytes = if let Ok(b) = std::fs::read(&file) {
            b
        } else {
            match client
                .get(format!(
                    "https://ddragon.leagueoflegends.com/cdn/{version}/img/champion/{id}.png"
                ))
                .send()
                .and_then(|r| r.bytes())
            {
                Ok(b) => {
                    let _ = std::fs::write(&file, &b);
                    b.to_vec()
                }
                Err(_) => continue,
            }
        };
        if let Ok(img) = image::load_from_memory(&bytes) {
            // Prefer a template learned from an actual in-game minimap icon
            // (auto-captured on confident detections); fall back to DDragon art.
            let mut rgb = match load_learned_rgb(name) {
                Some(learned) => learned,
                None => {
                    // Colour template (R,G,B interleaved).
                    let small_rgb = image::imageops::resize(
                        &img.to_rgb8(),
                        TMPL as u32,
                        TMPL as u32,
                        image::imageops::FilterType::Triangle,
                    );
                    let mut v = Vec::with_capacity(TMPL * TMPL * 3);
                    for p in small_rgb.pixels() {
                        v.push(p[0] as f32 / 255.0);
                        v.push(p[1] as f32 / 255.0);
                        v.push(p[2] as f32 / 255.0);
                    }
                    v
                }
            };
            let _ = &mut rgb;
            // Faded circular portrait for the ghost marker (BGRA on black so
            // the color-key window makes the outside transparent).
            let rgba = image::imageops::resize(
                &img.to_rgba8(),
                ICON_DRAW as u32,
                ICON_DRAW as u32,
                image::imageops::FilterType::Triangle,
            );
            let n = ICON_DRAW;
            let mut faded = vec![0u8; n * n * 4];
            let c = n as f32 / 2.0 - 0.5;
            let radius = n as f32 / 2.0 - 1.0;
            for y in 0..n {
                for x in 0..n {
                    let dx = x as f32 - c;
                    let dy = y as f32 - c;
                    let dist = (dx * dx + dy * dy).sqrt();
                    // soft circular alpha * 0.32 overall ghost opacity (dim
                    // enough that a real champion icon underneath stays visible)
                    let alpha = ((radius - dist) / 2.0).clamp(0.0, 1.0) * 0.32;
                    let p = rgba.get_pixel(x as u32, y as u32);
                    let i = (y * n + x) * 4;
                    // premultiplied BGRA for UpdateLayeredWindow (real alpha)
                    faded[i] = (p[2] as f32 * alpha) as u8; // B
                    faded[i + 1] = (p[1] as f32 * alpha) as u8; // G
                    faded[i + 2] = (p[0] as f32 * alpha) as u8; // R
                    faded[i + 3] = (alpha * 255.0) as u8; // A
                }
            }
            tracker.templates.insert(
                name.clone(),
                Template {
                    rgb,
                    faded: Arc::new(faded),
                },
            );
        }
    }
    tracker.enemies = enemies.to_vec();
}

fn downsample_rgb(crop: &crate::pixels::Crop, step: usize) -> (Vec<f32>, usize, usize) {
    let w = crop.width / step;
    let h = crop.height / step;
    let mut out = vec![0f32; w * h * 3];
    let inv = 1.0 / (step * step) as f32 / 255.0;
    for y in 0..h {
        for x in 0..w {
            let mut sr = 0f32;
            let mut sg = 0f32;
            let mut sb = 0f32;
            for dy in 0..step {
                for dx in 0..step {
                    let px = x * step + dx;
                    let py = y * step + dy;
                    let i = (py * crop.width + px) * 4;
                    sb += crop.bgra[i] as f32;
                    sg += crop.bgra[i + 1] as f32;
                    sr += crop.bgra[i + 2] as f32;
                }
            }
            let o = (y * w + x) * 3;
            out[o] = sr * inv;
            out[o + 1] = sg * inv;
            out[o + 2] = sb * inv;
        }
    }
    (out, w, h)
}

fn full_rgb(crop: &crate::pixels::Crop) -> (Vec<f32>, usize, usize) {
    let n = crop.width * crop.height;
    let mut out = vec![0f32; n * 3];
    for i in 0..n {
        out[i * 3] = crop.bgra[i * 4 + 2] as f32 / 255.0;
        out[i * 3 + 1] = crop.bgra[i * 4 + 1] as f32 / 255.0;
        out[i * 3 + 2] = crop.bgra[i * 4] as f32 / 255.0;
    }
    (out, crop.width, crop.height)
}

fn sample_template(t: &Template, d: usize) -> Vec<f32> {
    let mut out = vec![0f32; d * d * 3];
    for ty in 0..d {
        let sy = ((ty as f32 / d as f32 * TMPL as f32) as usize).min(TMPL - 1);
        for tx in 0..d {
            let sx = ((tx as f32 / d as f32 * TMPL as f32) as usize).min(TMPL - 1);
            let si = (sy * TMPL + sx) * 3;
            let di = (ty * d + tx) * 3;
            out[di] = t.rgb[si];
            out[di + 1] = t.rgb[si + 1];
            out[di + 2] = t.rgb[si + 2];
        }
    }
    out
}

/// Same as `ncc_at` but only over pixels whose `valid` flag is true (used
/// when another champion icon partially covers the one we are matching).
fn ncc_at_mask(
    map: &[f32],
    mw: usize,
    x0: usize,
    y0: usize,
    d: usize,
    tg: &[f32],
    valid: &[bool],
) -> f32 {
    let mut sum = 0.0f32;
    let mut sum2 = 0.0f32;
    let mut dot = 0.0f32;
    let mut tsum = 0.0f32;
    let mut tsum2 = 0.0f32;
    let mut n = 0.0f32;
    let c = d as f32 / 2.0 - 0.5;
    let r2 = (0.46 * d as f32) * (0.46 * d as f32);
    for ty in 0..d {
        let dy = ty as f32 - c;
        let row = ((y0 + ty) * mw + x0) * 3;
        let trow = ty * d * 3;
        for tx in 0..d {
            let dx = tx as f32 - c;
            if dx * dx + dy * dy > r2 || !valid[ty * d + tx] {
                continue;
            }
            let mi = row + tx * 3;
            let ti = trow + tx * 3;
            for k in 0..3 {
                let m = map[mi + k];
                let tv = tg[ti + k];
                sum += m;
                sum2 += m * m;
                tsum += tv;
                tsum2 += tv * tv;
                dot += m * tv;
                n += 1.0;
            }
        }
    }
    if n < 40.0 {
        return -2.0;
    }
    let var_m = sum2 - sum * sum / n;
    if var_m < 0.004 * n {
        return -2.0;
    }
    let cov = dot - sum * tsum / n;
    let var_t = (tsum2 - tsum * tsum / n).max(1e-6);
    cov / (var_m.sqrt() * var_t.sqrt())
}

/// Colour NCC over the inner circle of the icon: all three channels are
/// normalised together, so a luminance-only lookalike with the wrong colours
/// scores far lower than the real champion portrait.
fn ncc_at(map: &[f32], mw: usize, x0: usize, y0: usize, d: usize, tg: &[f32]) -> f32 {
    let mut sum = 0.0f32;
    let mut sum2 = 0.0f32;
    let mut dot = 0.0f32;
    let mut tsum = 0.0f32;
    let mut tsum2 = 0.0f32;
    let mut n = 0.0f32;
    let c = d as f32 / 2.0 - 0.5;
    let r2 = (0.46 * d as f32) * (0.46 * d as f32);
    for ty in 0..d {
        let dy = ty as f32 - c;
        let row = ((y0 + ty) * mw + x0) * 3;
        let trow = ty * d * 3;
        for tx in 0..d {
            let dx = tx as f32 - c;
            if dx * dx + dy * dy > r2 {
                continue;
            }
            let mi = row + tx * 3;
            let ti = trow + tx * 3;
            for k in 0..3 {
                let m = map[mi + k];
                let tv = tg[ti + k];
                sum += m;
                sum2 += m * m;
                tsum += tv;
                tsum2 += tv * tv;
                dot += m * tv;
                n += 1.0;
            }
        }
    }
    if n < 12.0 {
        return -2.0;
    }
    let var_m = sum2 - sum * sum / n;
    if var_m < 0.004 * n {
        // Flat/black area (loading screen, fog) â€” no reliable match here.
        return -2.0;
    }
    let cov = dot - sum * tsum / n;
    let var_t = (tsum2 - tsum * tsum / n).max(1e-6);
    cov / (var_m.sqrt() * var_t.sqrt())
}

/// Fraction of the icon's outer ring (radius ~0.5*d) that is red-dominant.
/// Enemy minimap icons carry a red circular border; terrain false matches do
/// not have a red ring at any radius, which makes this a strong discriminator
/// when the correlation score alone is ambiguous.
fn ring_red(crop: &crate::pixels::Crop, cx: f32, cy: f32, d: f32) -> f32 {
    let mut reds = 0i32;
    let mut tot = 0i32;
    let cw = crop.width;
    let ch = crop.height;
    for k in 0..48 {
        let a = k as f32 * std::f32::consts::TAU / 48.0;
        for dr in [-1.0f32, 0.0, 1.0] {
            let r = d * 0.5 + dr;
            let x = (cx + r * a.cos()).round() as i32;
            let y = (cy + r * a.sin()).round() as i32;
            if x < 0 || y < 0 || x >= cw as i32 || y >= ch as i32 {
                continue;
            }
            let i = (y as usize * cw as usize + x as usize) * 4;
            let b = crop.bgra[i] as f32;
            let g = crop.bgra[i + 1] as f32;
            let rr = crop.bgra[i + 2] as f32;
            tot += 1;
            if rr > g * 1.35 && rr > b * 1.35 && rr > 70.0 {
                reds += 1;
            }
        }
    }
    if tot == 0 {
        0.0
    } else {
        reds as f32 / tot as f32
    }
}

/// Detect enemy icons on the minimap crop and update ghost state.
pub fn update(
    client: &reqwest::blocking::Client,
    tracker: &mut Tracker,
    enemies: &[String],
    dead_enemies: &[String],
    now: Instant,
) -> (Option<MinimapRect>, Vec<GhostView>) {
    // Dead champions have no minimap icon â€” we already know where they are,
    // so they must not get a ghost.
    let alive: Vec<String> = enemies
        .iter()
        .filter(|n| !dead_enemies.iter().any(|d| d == *n))
        .cloned()
        .collect();
    tracker.ghosts.retain(|g| {
        alive.iter().any(|n| n == &g.name)
            && now.duration_since(g.last_seen).as_secs() < GHOST_MAX_AGE_SECS
    });
    ensure_templates(client, tracker, enemies);
    let Some(rect) = minimap_rect() else {
        return (None, tracker.ghosts_view(now));
    };
    let Some(crop) = crate::pixels::grab_region(rect.x, rect.y, rect.w, rect.h) else {
        return (Some(rect), tracker.ghosts_view(now));
    };
    // Change gate: a coarse 4-px luminance signature. If the minimap pixels
    // are identical to last probe, skip ring detection and classification â€”
    // lets the poll loop tick the check at 2.5 Hz for almost no extra CPU.
    {
        let mut sig: Vec<u8> = Vec::with_capacity(24_000);
        let mut y = 0usize;
        while y < crop.height as usize {
            let mut x = 0usize;
            while x < crop.width as usize {
                let i = (y * crop.width as usize + x) * 4;
                sig.push((crop.bgra[i] / 4 + crop.bgra[i + 1] / 4 + crop.bgra[i + 2] / 4) as u8);
                x += 4;
            }
            y += 4;
        }
        if tracker.gate.as_ref() == Some(&sig) {
            tracker.hits.retain(|n, _| alive.iter().any(|a| a == n));
            return (Some(rect), tracker.ghosts_view(now));
        }
        tracker.gate = Some(sig);
    }
    let d_px = ((rect.w as f32) * ICON_RATIO).round().max(8.0) as usize;
    let (full, fw, fh) = full_rgb(&crop);
    let cw = crop.width as usize;
    let ch = crop.height as usize;

    // 1) Detect-then-classify: find red enemy-ring blobs first (cheap ring
    //    redness convolution), then classify each blob against the living
    //    enemy templates. This replaces independent full-map searches.
    let rad = d_px as f32;
    let mut offs: Vec<(i32, i32)> = Vec::new();
    // 32 angles x 2 radii (was 48 x 3): same ring test, ~2.2x fewer samples —
    // this convolution runs for every scan position and dominates the frame
    // time when many champions are visible.
    for k in 0..32 {
        let a = k as f32 * std::f32::consts::TAU / 32.0;
        for m in [0.48f32, 0.52] {
            offs.push(((rad * m * a.cos()).round() as i32, (rad * m * a.sin()).round() as i32));
        }
    }
    // precomputed per-pixel redness
    let mut redness = vec![0f32; cw * ch];
    for i in 0..cw * ch {
        let b = crop.bgra[i * 4] as f32;
        let g = crop.bgra[i * 4 + 1] as f32;
        let r = crop.bgra[i * 4 + 2] as f32;
        let v = ((r - g.max(b) * 1.15) / 255.0 * 3.0).clamp(0.0, 1.0);
        redness[i] = v;
    }
    let half = (d_px / 2) as i32;
    let mut blobs: Vec<(f32, i32, i32)> = Vec::new();
    if cw > d_px && ch > d_px {
        // Scan centres right up to the minimap border: champion icons can sit
        // half-clipped against the top/left/right/bottom edge (top lane!).
        let mut cy = 4;
        while cy < ch as i32 - 4 {
            let mut cx = 4;
            while cx < cw as i32 - 4 {
                let mut sum = 0f32;
                let mut cnt = 0f32;
                for &(ox, oy) in &offs {
                    let x = cx + ox;
                    let y = cy + oy;
                    if x < 0 || y < 0 || x >= cw as i32 || y >= ch as i32 {
                        continue; // ring sample falls outside the minimap
                    }
                    sum += redness[y as usize * cw + x as usize];
                    cnt += 1.0;
                }
                if cnt < offs.len() as f32 * 0.45 {
                    cx += 3;
                    continue;
                }
                let ring = sum / cnt;
                let ring_min = if cnt < offs.len() as f32 * 0.9 { 0.24 } else { 0.26 };
                if ring >= ring_min {
                    // interior must have some structure (not flat fog/black)
                    let mut s = 0f32;
                    let mut s2 = 0f32;
                    let mut n = 0f32;
                    let ir = (d_px as f32 * 0.32) as i32;
                    let mut yy = -ir;
                    while yy <= ir {
                        let mut xx = -ir;
                        while xx <= ir {
                            if xx * xx + yy * yy <= ir * ir {
                                let x = (cx + xx).clamp(0, cw as i32 - 1) as usize;
                                let y = (cy + yy).clamp(0, ch as i32 - 1) as usize;
                                let i = (y * cw + x) * 4;
                                let l = (crop.bgra[i] as f32
                                    + crop.bgra[i + 1] as f32
                                    + crop.bgra[i + 2] as f32)
                                    / 765.0;
                                s += l;
                                s2 += l * l;
                                n += 1.0;
                                xx += 3;
                            } else {
                                xx += 3;
                            }
                        }
                        yy += 3;
                    }
                    let var = s2 / n - (s / n) * (s / n);
                    if var >= 0.004 {
                        blobs.push((ring, cx, cy));
                    }
                }
                cx += 3;
            }
            cy += 3;
        }
    }
    blobs.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut cands: Vec<(f32, i32, i32)> = Vec::new();
    let min_dist = (rad * 0.7) * (rad * 0.7);
    for (ring, cx, cy) in blobs {
        if cands.iter().any(|&(_, x, y)| {
            let dx = (x - cx) as f32;
            let dy = (y - cy) as f32;
            dx * dx + dy * dy < min_dist
        }) {
            continue;
        }
        cands.push((ring, cx, cy));
        if cands.len() >= 8 {
            break;
        }
    }

    // Overlap pass: two champion icons can overlap on the minimap. The lower
    // icon only shows part of its red ring, so look for weaker ring peaks in
    // the neighbourhood of each strong blob and add them as extra candidates.
    {
        let base = cands.clone();
        let mut extra: Vec<(f32, i32, i32)> = Vec::new();
        for &(_, bx, by) in &base {
            let reach = (rad * 1.05) as i32;
            let mut dy = -reach;
            while dy <= reach {
                let mut dx = -reach;
                while dx <= reach {
                    let dist = ((dx * dx + dy * dy) as f32).sqrt();
                    if dist >= rad * 0.30 && dist <= rad * 0.85 {
                        let cx = bx + dx;
                        let cy = by + dy;
                        if cx >= 4 && cy >= 4 && cx < cw as i32 - 4 && cy < ch as i32 - 4 {
                            let mut sum = 0f32;
                            let mut cnt = 0f32;
                            for &(ox, oy) in &offs {
                                let x = cx + ox;
                                let y = cy + oy;
                                if x < 0 || y < 0 || x >= cw as i32 || y >= ch as i32 {
                                    continue;
                                }
                                sum += redness[y as usize * cw + x as usize];
                                cnt += 1.0;
                            }
                            let ring = if cnt > 0.0 { sum / cnt } else { 0.0 };
                            if cnt >= offs.len() as f32 * 0.45
                                && ring >= 0.18
                                && !base.iter().any(|&(_, x, y)| {
                                    let ddx = (x - cx) as f32;
                                    let ddy = (y - cy) as f32;
                                    ddx * ddx + ddy * ddy < (rad * 0.45) * (rad * 0.45)
                                })
                            {
                                extra.push((ring, cx, cy));
                            }
                        }
                    }
                    dx += 3;
                }
                dy += 3;
            }
        }
        extra.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut added = 0;
        for (ring, cx, cy) in extra {
            if cands.iter().any(|&(_, x, y)| {
                let ddx = (x - cx) as f32;
                let ddy = (y - cy) as f32;
                ddx * ddx + ddy * ddy < (rad * 0.42) * (rad * 0.42)
            }) {
                continue;
            }
            cands.push((ring, cx, cy));
            added += 1;
            if added >= 4 || cands.len() >= 10 {
                break;
            }
        }
    }

    // Classification of each blob against the living enemy templates.
    let mut templates_full: Vec<(&str, Vec<f32>)> = Vec::new();
    for name in &alive {
        if let Some(t) = tracker.templates.get(name) {
            templates_full.push((name.as_str(), sample_template(t, d_px)));
        }
    }
    let mut results: Vec<(String, f32, f32, f32, f32)> = Vec::new();
    let mut debug = String::new();
    let mut learned_this_pass: Vec<(String, i32, i32)> = Vec::new();
    let mut claimed: Vec<String> = Vec::new();
    // Padded copy of the minimap colour map so template windows centred near
    // (or slightly outside) the border are valid indices; border pixels are
    // masked invalid so half-clipped icons (e.g. top lane) match on the part
    // that is actually visible.
    let pad = half + 4;
    let p_w = cw + 2 * pad as usize;
    let p_h = ch + 2 * pad as usize;
    let mut padded = vec![0f32; p_w * p_h * 3];
    for yy in 0..ch {
        let src = &full[yy * cw * 3..(yy + 1) * cw * 3];
        let dst = ((yy + pad as usize) * p_w + pad as usize) * 3;
        padded[dst..dst + cw * 3].copy_from_slice(src);
    }
    for (ci, &(ring, cx, cy)) in cands.iter().enumerate() {
        // Occlusion mask: pixels covered by a stronger (topmost) overlapping
        // blob are ignored; the visible crescent still identifies the champion.
        let mut valid = vec![true; d_px * d_px];
        let mut visible = 0i32;
        let mut inner = 0i32;
        let occl_r2 = (rad * 0.47) * (rad * 0.47);
        let mask_c = d_px as f32 / 2.0 - 0.5;
        let mask_r2 = (0.46 * d_px as f32) * (0.46 * d_px as f32);
        for ty in 0..d_px {
            for tx in 0..d_px {
                let lx = tx as f32 - mask_c;
                let ly = ty as f32 - mask_c;
                if lx * lx + ly * ly > mask_r2 {
                    continue;
                }
                inner += 1;
                let gx = cx - half + tx as i32;
                let gy = cy - half + ty as i32;
                let mut hidden = gx < 0 || gy < 0 || gx >= cw as i32 || gy >= ch as i32;
                if !hidden {
                    for (oj, &(oring, ox, oy)) in cands.iter().enumerate() {
                        if oj == ci || oring < ring {
                            continue;
                        }
                        let dx = (gx - ox) as f32;
                        let dy = (gy - oy) as f32;
                        if dx * dx + dy * dy < occl_r2 {
                            hidden = true;
                            break;
                        }
                    }
                }
                if hidden {
                    valid[ty * d_px + tx] = false;
                } else {
                    visible += 1;
                }
            }
        }
        let vis_frac = if inner > 0 { visible as f32 / inner as f32 } else { 0.0 };
        if vis_frac < 0.25 {
            continue; // nearly fully covered: cannot identify from this frame
        }
        let clipped = cx - half < 0
            || cy - half < 0
            || cx + half >= cw as i32
            || cy + half >= ch as i32;
        let masked = vis_frac < 0.97 || clipped;
        let cand_px = cx as f32 / rect.w as f32;
        let cand_py = cy as f32 / rect.h as f32;
        let mut best_name: Option<String> = None;
        let mut best_score = -2.0f32;
        let mut best_rank = -2.0f32;
        let mut best_x = cx;
        let mut best_y = cy;
        let mut second = -2.0f32;
        let r = 3i32;
        // Identity cache: a blob that didn't move since last probe keeps its
        // champion identity â€” skip the expensive NCC classification.
        // (Only for masked/occluded blobs: an unmasked blob is always
        // freshly classified, so a stale cached identity can never stick to a
        // spot after the real champion walked away.)
        if masked {
        if let Some((lx, ly, ln, ls, _)) = tracker.last_class.iter().find(|(lx, ly, ln, ls, _)| {
            (lx - cand_px).abs() < 0.012
                && (ly - cand_py).abs() < 0.012
                && *ls >= 0.50
                && !claimed.iter().any(|c| c == ln)
        }) {
            best_name = Some(ln.clone());
            best_score = *ls;
            best_rank = *ls;
            best_x = (lx * rect.w as f32).round() as i32;
            best_y = (ly * rect.h as f32).round() as i32;
            second = *ls - 0.15;
        }
        }
        if best_name.is_none() {
        for (name, tg) in &templates_full {
            // Temporal identity prior: a champion last seen right here (and
            // not yet assigned another blob this frame) gets a small bonus â€”
            // helps resolve heavily occluded icons.
            let prior = tracker.ghosts.iter().any(|g| {
                g.name == *name
                    && !claimed.iter().any(|c| c == name)
                    && (g.x - cand_px).abs() < 0.05
                    && (g.y - cand_py).abs() < 0.05
            });
            let bonus = if prior { 0.10f32 } else { 0.0 };
            // Center sample first: skip the 25-position refinement for
            // templates that are already far behind the leader.
            let center = ncc_at_mask(
                &padded,
                p_w,
                (cx - half + pad) as usize,
                (cy - half + pad) as usize,
                d_px,
                tg,
                &valid,
            );
            if center + bonus + 0.22 < best_rank {
                second = second.max(center + bonus);
                continue;
            }
            let mut cb = center;
            let mut cbx = cx;
            let mut cby = cy;
            for dy in -2..=2 {
                let yy = cy + dy - half + pad;
                for dx in -2..=2 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let xx = cx + dx - half + pad;
                    let s = ncc_at_mask(
                        &padded,
                        p_w,
                        xx as usize,
                        yy as usize,
                        d_px,
                        tg,
                        &valid,
                    );
                    if s > cb {
                        cb = s;
                        cbx = cx + dx;
                        cby = cy + dy;
                    }
                }
            }
            let rank = cb + bonus;
            if rank > best_rank {
                second = second.max(best_rank);
                best_rank = rank;
                best_score = cb;
                best_name = Some(name.to_string());
                best_x = cbx;
                best_y = cby;
            } else if rank > second {
                second = rank;
            }
        }
        }
        if let Some(name) = best_name {
            let score = best_score;
            let bx = best_x;
            let by = best_y;
            let px = bx as f32 / rect.w as f32;
            let py = by as f32 / rect.h as f32;
            let mut ring_real = ring_red(&crop, bx as f32, by as f32, d_px as f32).max(ring);
            // An occluded icon only shows part of its ring; a strong masked
            // colour match compensates for the hidden arc.
            if masked && !clipped && score >= 0.60 {
                ring_real = ring_real.max(0.26);
            }
            // Clipped edge candidates are noisy: only trust them with a high
            // colour score, otherwise cap their ring so they fail the gate.
            if clipped {
                ring_real = ring_real.min(if score >= 0.68 { 0.30 } else { 0.20 });
            }
            debug.push_str(&format!(
                "{name}:{score:.2}@{px:.2},{py:.2} ring{ring_real:.2} m{:.2} v{vis_frac:.2} ",
                best_rank - second
            ));
            // Auto-learn the real minimap icon art: confident, unique, fully
            // visible winner with a strong ring -> save the crop as template.
            if !masked && ring_real >= 0.45 && score >= 0.60 && best_rank - second >= 0.08 {
                learned_this_pass.push((name.clone(), bx, by));
            }
            claimed.push(name.clone());
            results.push((name, score, px, py, ring_real));
        }
    }
    // One sighting per champion per frame â€” keep the best-scored blob.
    let mut best_per: HashMap<String, usize> = HashMap::new();
    for (i, (name, score, _, _, _)) in results.iter().enumerate() {
        match best_per.get(name) {
            Some(&j) if results[j].1 >= *score => {}
            _ => {
                best_per.insert(name.clone(), i);
            }
        }
    }
    let mut keep: Vec<bool> = vec![false; results.len()];
    for (_, &i) in best_per.iter() {
        keep[i] = true;
    }
    let mut results: Vec<(String, f32, f32, f32, f32)> = results
        .into_iter()
        .enumerate()
        .filter(|(i, _)| keep[*i])
        .map(|(_, r)| r)
        .collect();
    for (name, bx, by) in learned_this_pass {
        if save_learned_icon(&name, &crop, bx, by, d_px) {
            if let Some(t) = tracker.templates.get_mut(&name) {
                if let Some(rgb) = load_learned_rgb(&name) {
                    t.rgb = rgb;
                }
            }
        }
    }
    tracker.last_class = results
        .iter()
        .map(|(n, s, x, y, r)| (*x, *y, n.clone(), *s, *r))
        .collect();
    tracker.last_debug = debug;

    // Anti-hallucination 1: spatial dedupe. Two different templates can't
    // occupy the same minimap spot â€” keep only the best score there.
    let mut order: Vec<usize> = (0..results.len()).collect();
    order.sort_by(|&a, &b| {
        results[b]
            .1
            .partial_cmp(&results[a].1)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut filtered = vec![-2.0f32; results.len()];
    let mut placed: Vec<(f32, f32)> = Vec::new();
    for idx in order {
        let (_, s, x, y, ring) = &results[idx];
        // Ring blobs already gate candidates; require either a solid colour
        // match or a strong red ring with a moderate match.
        let ok = (*s >= 0.62 && *ring >= 0.25) || (*s >= 0.50 && *ring >= 0.40);
        if !ok {
            continue;
        }
        // Overlapping champion icons legitimately sit ~0.04-0.06 map units
        // apart, so only reject near-identical positions (candidate blobs are
        // already non-max suppressed ~0.42 icon diameters apart).
        let clash = placed.iter().any(|(ax, ay)| {
            (x - ax).abs() < 0.03 && (y - ay).abs() < 0.03
        });
        if clash {
            continue;
        }
        filtered[idx] = *s;
        placed.push((*x, *y));
    }

    // Anti-hallucination 2: a champion must be matched in two consecutive
    // updates at a consistent position before it counts as seen.
    for (idx, (name, raw_score, px, py, ring)) in results.iter().enumerate() {
        let score = filtered[idx];
        let confirmed = if score >= 0.50 {
            let entry = tracker.hits.get(name).copied();
            let count = match entry {
                Some((hx, hy, hc))
                    if hc > 0 && (px - hx).abs() < 0.08 && (py - hy).abs() < 0.08 =>
                {
                    hc + 1
                }
                _ => 1,
            };
            tracker.hits.insert(name.clone(), (*px, *py, count));
            count >= 2
        } else {
            tracker.hits.remove(name);
            false
        };
        if let Some(g) = tracker.ghosts.iter_mut().find(|g| &g.name == name) {
            if confirmed {
                g.x = *px;
                g.y = *py;
                g.last_seen = now;
                g.visible = true;
            } else {
                // brief grace so a single missed frame doesn't flash a ghost
                g.visible = now.duration_since(g.last_seen).as_secs_f64() < 1.5;
            }
        } else if confirmed
            && ((*raw_score >= 0.62 && *ring >= 0.25) || (*raw_score >= 0.55 && *ring >= 0.35))
        {
            let icon = tracker.templates.get(name).map(|t| t.faded.clone());
            tracker.ghosts.push(Ghost {
                name: name.clone(),
                letter: name
                    .chars()
                    .next()
                    .unwrap_or('?')
                    .to_uppercase()
                    .next()
                    .unwrap_or('?')
                    .to_string(),
                x: *px,
                y: *py,
                last_seen: now,
                visible: true,
                icon,
            });
        }
    }
    // champions no longer alive/enemies lose their confirmation state
    tracker
        .hits
        .retain(|n, _| alive.iter().any(|a| a == n));
    tracker.ghosts.retain(|g| alive.contains(&g.name));
    (Some(rect), tracker.ghosts_view(now))
}

impl Tracker {
    pub fn new() -> Self {
        Self {
            enemies: Vec::new(),
            templates: HashMap::new(),
            ghosts: Vec::new(),
            hits: HashMap::new(),
            gate: None,
            last_class: Vec::new(),
            last_probe: Instant::now() - Duration::from_secs(10),
            last_debug: String::new(),
        }
    }

    fn ghosts_view(&self, now: Instant) -> Vec<GhostView> {
        self.ghosts
            .iter()
            .map(|g| GhostView {
                name: g.name.clone(),
                letter: g.letter.clone(),
                x: g.x,
                y: g.y,
                age_s: now.duration_since(g.last_seen).as_secs(),
                visible: g.visible,
                icon: g.icon.clone(),
            })
            .collect()
    }
}
