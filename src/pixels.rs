// Pixel CS counter: reads the exact creep score from the top-right HUD digits
// (Riot's Live Client API only reports CS floored to multiples of 10).
//
// Approach ported from Farmy (https://github.com/JamyH/farmy, MIT):
// - capture a small top-right screen region with GDI BitBlt (no video stream)
// - threshold yellow HUD pixels, split into glyph boxes
// - normalize each digit to a 16x12 grid and compare to learned glyph templates

use serde::Deserialize;
use std::collections::HashMap;

const TEMPLATES_JSON: &str = include_str!("digit_templates.json");
const H: usize = 16;
const W: usize = 12;
const MAX_DISTANCE: f32 = 0.2;
const MIN_MARGIN: f32 = 0.04;

#[derive(Deserialize)]
struct Templates {
    yellow: HashMap<String, Vec<f32>>,
    white: HashMap<String, Vec<f32>>,
}

#[derive(Clone, Copy)]
struct Box2 {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    n: usize,
}

pub struct Crop {
    pub width: usize,
    pub height: usize,
    pub bgra: Vec<u8>,
}

fn is_yellow(r: u8, g: u8) -> bool {
    r > 150 && g > 130
}

fn mask(crop: &Crop) -> Vec<u8> {
    let mut m = vec![0u8; crop.width * crop.height];
    for i in 0..m.len() {
        let b = crop.bgra[i * 4] as u8;
        let g = crop.bgra[i * 4 + 1] as u8;
        let r = crop.bgra[i * 4 + 2] as u8;
        let _ = b;
        if is_yellow(r, g) {
            m[i] = 1;
        }
    }
    m
}

fn glyphs(m: &[u8], width: usize, height: usize) -> Vec<Box2> {
    let mut seen = vec![0u8; m.len()];
    let mut boxes: Vec<Box2> = Vec::new();
    for start in 0..m.len() {
        if m[start] == 0 || seen[start] != 0 {
            continue;
        }
        let mut b = Box2 { x0: width, y0: height, x1: 0, y1: 0, n: 0 };
        let mut stack = vec![start];
        seen[start] = 1;
        while let Some(p) = stack.pop() {
            let x = p % width;
            let y = p / width;
            b.n += 1;
            b.x0 = b.x0.min(x);
            b.x1 = b.x1.max(x);
            b.y0 = b.y0.min(y);
            b.y1 = b.y1.max(y);
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if nx < 0 || ny < 0 || nx >= width as i32 || ny >= height as i32 {
                        continue;
                    }
                    let q = ny as usize * width + nx as usize;
                    if m[q] != 0 && seen[q] == 0 {
                        seen[q] = 1;
                        stack.push(q);
                    }
                }
            }
        }
        boxes.push(b);
    }
    boxes.sort_by_key(|b| b.x0);
    let mut merged: Vec<Box2> = Vec::new();
    for b in boxes {
        if let Some(last) = merged.last_mut() {
            let v_gap: i32 = (b.y0 as i32 - last.y1 as i32).max(last.y0 as i32 - b.y1 as i32) - 1;
            if b.x0 <= last.x1 && v_gap <= 2 {
                last.x1 = last.x1.max(b.x1);
                last.y0 = last.y0.min(b.y0);
                last.y1 = last.y1.max(b.y1);
                last.n += b.n;
                continue;
            }
        }
        merged.push(b);
    }
    let tall = merged
        .iter()
        .map(|b| b.y1 - b.y0 + 1)
        .max()
        .unwrap_or(0);
    merged
        .into_iter()
        .filter(|b| {
            let h = b.y1 - b.y0 + 1;
            h as f32 >= tall as f32 * 0.6 && b.n as f32 >= (0.9 * h as f32).max(4.0)
        })
        .collect()
}

fn normalize(m: &[u8], width: usize, b: &Box2) -> Vec<f32> {
    let h = (b.y1 - b.y0 + 1) as f32;
    let s = h / H as f32;
    let cx = (b.x0 + b.x1 + 1) as f32 / 2.0;
    let mut out = vec![0f32; H * W];
    for r in 0..H {
        for c in 0..W {
            let mut sum = 0f32;
            for sy in 0..3 {
                for sx in 0..3 {
                    let x = (cx + (c as f32 - W as f32 / 2.0 + (sx as f32 + 0.5) / 3.0) * s).floor() as i32;
                    let y = (b.y0 as f32 + (r as f32 + (sy as f32 + 0.5) / 3.0) * s).floor() as i32;
                    if x >= b.x0 as i32 && x <= b.x1 as i32 && y >= b.y0 as i32 && y <= b.y1 as i32 {
                        sum += m[y as usize * width + x as usize] as f32;
                    }
                }
            }
            out[r * W + c] = sum / 9.0;
        }
    }
    out
}

fn distance(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.len() as f32
}

fn read_digits(crop: &Crop, templates: &HashMap<String, Vec<f32>>) -> Option<u32> {
    let m = mask(crop);
    let mut found = glyphs(&m, crop.width, crop.height);
    if found.is_empty() {
        return None;
    }
    found.sort_by_key(|b| b.x0);
    let mut text = String::new();
    for b in &found {
        let g = normalize(&m, crop.width, b);
        let mut best: Option<String> = None;
        let mut best_d = f32::INFINITY;
        let mut second_d = f32::INFINITY;
        for (digit, t) in templates {
            if t.len() != g.len() {
                continue;
            }
            let d = distance(&g, t);
            if d < best_d {
                second_d = best_d;
                best_d = d;
                best = Some(digit.clone());
            } else if d < second_d {
                second_d = d;
            }
        }
        if best_d > MAX_DISTANCE || second_d - best_d < MIN_MARGIN {
            return None;
        }
        text.push_str(best.as_deref()?);
    }
    text.parse::<u32>().ok()
}

pub fn read_cs(crop: &Crop) -> Option<u32> {
    let t: Templates = serde_json::from_str(TEMPLATES_JSON).ok()?;
    if let Some(v) = read_digits(crop, &t.yellow) {
        return Some(v);
    }
    // Missing yellow templates fall back to white.
    let mut merged = t.white;
    merged.extend(t.yellow);
    read_digits(crop, &merged)
}

#[cfg(windows)]
pub fn grab_region(x: i32, y: i32, w: i32, h: i32) -> Option<Crop> {
    use std::ffi::c_void;
    use windows_sys::Win32::Graphics::Gdi::{
        BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
    };

    unsafe {
        if w <= 0 || h <= 0 || x < 0 || y < 0 {
            return None;
        }
        let screen_dc = GetDC(std::ptr::null_mut());
        if screen_dc.is_null() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            return None;
        }
        let bitmap = CreateCompatibleBitmap(screen_dc, w, h);
        let old = SelectObject(mem_dc, bitmap as _);
        let copied = BitBlt(mem_dc, 0, 0, w, h, screen_dc, x, y, SRCCOPY);
        // GetDIBits requires the bitmap not be selected into a DC.
        SelectObject(mem_dc, old);
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0, // BI_RGB
            biSizeImage: (w * h * 4) as u32,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let lines = if copied != 0 {
            GetDIBits(
                mem_dc,
                bitmap,
                0,
                h as u32,
                buf.as_mut_ptr() as *mut c_void,
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        DeleteObject(bitmap as _);
        DeleteDC(mem_dc);
        ReleaseDC(std::ptr::null_mut(), screen_dc);
        if lines == 0 {
            return None;
        }
        Some(Crop {
            width: w as usize,
            height: h as usize,
            bgra: buf,
        })
    }
}

#[cfg(windows)]
pub fn league_hwnd() -> windows_sys::Win32::Foundation::HWND {
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;
    let title: Vec<u16> = "League of Legends (TM) Client"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) }
}

/// Screen rectangle (x, y, w, h) of the League game's client area, so both the
/// screen grab and our overlay can follow the window when it is moved or resized.
#[cfg(windows)]
pub fn league_client_rect() -> Option<(i32, i32, i32, i32)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;
    let hwnd = league_hwnd();
    if hwnd.is_null() {
        return None;
    }
    unsafe {
        let mut rc = windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if GetClientRect(hwnd, &mut rc) == 0 {
            return None;
        }
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut pt = POINT { x: 0, y: 0 };
        if ClientToScreen(hwnd, &mut pt) == 0 {
            return None;
        }
        Some((pt.x, pt.y, w, h))
    }
}

#[cfg(windows)]
pub fn grab_cs_region() -> Option<Crop> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    unsafe {
        if let Some((cx, cy, cw, ch)) = league_client_rect() {
            let res = ch as f32 / 1440.0;
            let w = (78.0 * res).round() as i32;
            let h = (30.0 * res).round() as i32;
            let x = cx + (cw as f32 - 190.0 * res).round() as i32;
            let y = cy + (4.0 * res).round() as i32;
            return grab_region(x, y, w, h);
        }
        // Fallback: primary screen layout.
        let sw = GetSystemMetrics(SM_CXSCREEN) as f32;
        let sh = GetSystemMetrics(SM_CYSCREEN) as f32;
        if sw <= 0.0 || sh <= 0.0 {
            return None;
        }
        let res = sh / 1440.0;
        let w = (78.0 * res).round() as i32;
        let h = (30.0 * res).round() as i32;
        let x = (sw - 190.0 * res).round() as i32;
        let y = (4.0 * res).round() as i32;
        grab_region(x, y, w, h)
    }
}

#[cfg(windows)]
pub fn grab_screen() -> Option<Crop> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        grab_region(0, 0, sw, sh)
    }
}

#[cfg(not(windows))]
pub fn grab_cs_region() -> Option<Crop> {
    None
}

#[cfg(not(windows))]
pub fn grab_screen() -> Option<Crop> {
    None
}

#[cfg(windows)]
pub fn foreground_title() -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

#[cfg(not(windows))]
pub fn foreground_title() -> String {
    String::new()
}
