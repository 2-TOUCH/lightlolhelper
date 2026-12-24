#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// lightlolhelper â€” a very lightweight CS & gold overlay for League of Legends.
//
//   lightlolhelper.exe            always-on-top click-through overlay (Win32 GDI)
//   lightlolhelper.exe --demo     overlay with fake data (to check the UI)
//   lightlolhelper.exe --console  plain console line every second
//
// Reads only Riot's official Live Client Data API on https://127.0.0.1:2999.

mod chat_ocr;
mod data;
mod icons;
mod minimap;
mod pixels;

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use std::time::Duration;

use data::{LiveStats, build_client, fetch_live};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Default)]
struct Shared {
    stats: Option<LiveStats>,
    error: Option<String>,
    demo: bool,
    ghosts: Vec<minimap::GhostView>,
    map_rect: Option<(i32, i32, i32, i32)>,
}

static SHARED: OnceLock<Arc<Mutex<Shared>>> = OnceLock::new();

fn shared() -> &'static Arc<Mutex<Shared>> {
    SHARED.get_or_init(|| Arc::new(Mutex::new(Shared::default())))
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    bg: [u8; 3],
    fg: [u8; 3],
    dim: [u8; 3],
    opacity: u8,
    font_scale: f32,
    /// Font family preset name (must be installed on Windows).
    font_family: String,
    /// Fixed panel size in logical px; 0 = auto (default width / fit height).
    box_w: f32,
    box_h: f32,
    /// Opt-in: rewrite League's game.cfg to borderless when the game is closed.
    auto_borderless: bool,
    /// Minimap last-seen ghost markers on/off.
    ghosts: bool,
    /// Opacity of the minimap ghost markers (30-255).
    ghost_opacity: u8,
    /// Manual summoner spell cooldown buttons on/off.
    spell_timers: bool,
    /// Opacity of the spell timer strip (30-255), independent of the panel.
    spell_opacity: u8,
    /// Text colour (countdown digits) of the spell timer strip.
    spell_fg: [u8; 3],
    /// Size multiplier of the spell timer strip (0.5-2.0).
    spell_scale: f32,
    /// Auto-start spell timers from chat OCR (spell-cooldown chat lines).
    chat_ocr: bool,
    /// Show estimated team gold difference (items + CS estimate).
    gold_diff: bool,
    cs_pm: bool,
    gold_pm: bool,
    kda: bool,
    kp: bool,
    meta: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bg: [12, 18, 28],
            fg: [238, 244, 250],
            dim: [157, 178, 200],
            opacity: 230,
            font_scale: 1.0,
            font_family: "Segoe UI".to_string(),
            box_w: 0.0,
            box_h: 0.0,
            auto_borderless: false,
            ghosts: true,
            ghost_opacity: 255,
            spell_timers: true,
            spell_opacity: 230,
            spell_fg: [238, 244, 250],
            spell_scale: 1.0,
            chat_ocr: true,
            gold_diff: true,
            cs_pm: true,
            gold_pm: true,
            kda: true,
            kp: true,
            meta: true,
        }
    }
}

fn find_window(title_wide: &[u16]) -> windows_sys::Win32::Foundation::HWND {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW(
            std::ptr::null(),
            title_wide.as_ptr(),
        )
    }
    #[cfg(not(windows))]
    {
        let _ = title_wide;
        std::ptr::null_mut()
    }
}

fn show_existing_settings(hwnd: windows_sys::Win32::Foundation::HWND) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetForegroundWindow, ShowWindow, SW_SHOWNORMAL,
        };
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
    }
    let _ = hwnd;
    true
}

/// Append a line to %APPDATA%\lightlolhelper\logs\lightlolhelper.log
/// (rotated at ~1 MB). Never panics; logging must never break the overlay.
pub fn log_line(msg: &str) {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
    let dir = std::path::PathBuf::from(base)
        .join("lightlolhelper")
        .join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("lightlolhelper.log");
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 1_000_000 {
            let _ = std::fs::rename(&path, dir.join("lightlolhelper.old.log"));
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        use std::io::Write;
        let _ = writeln!(f, "[{}] {}", chrono_stamp(), msg);
    }
}

fn chrono_stamp() -> String {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("{d}")
}

/// Locate tools/settings.ps1 for both dev tree and a shipped folder:
/// next to the exe, in <exe dir>/tools, or in the cargo manifest dir.
fn settings_script_path() -> Option<std::path::PathBuf> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("settings.ps1"));
            candidates.push(dir.join("tools").join("settings.ps1"));
        }
    }
    candidates.push(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tools")
            .join("settings.ps1"),
    );
    candidates.into_iter().find(|p| p.exists())
}

fn config_file() -> std::path::PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| "C:\\".to_string());
    std::path::PathBuf::from(base).join("lightlolhelper").join("config.json")
}

static CONFIG: OnceLock<Mutex<Config>> = OnceLock::new();

fn config() -> &'static Mutex<Config> {
    CONFIG.get_or_init(|| Mutex::new(Config::default()))
}

fn load_config() -> Config {
    let mut cfg = Config::default();
    if let Ok(text) = std::fs::read_to_string(config_file()) {
        if let Ok(parsed) = serde_json::from_str::<Config>(&text) {
            cfg = parsed;
        }
    }
    cfg.opacity = cfg.opacity.clamp(30, 255);
    cfg.ghost_opacity = cfg.ghost_opacity.clamp(30, 255);
    cfg.spell_opacity = cfg.spell_opacity.clamp(30, 255);
    cfg.spell_scale = cfg.spell_scale.clamp(0.5, 2.0);
    cfg.font_scale = cfg.font_scale.clamp(0.7, 2.0);
    cfg.box_w = cfg.box_w.clamp(0.0, 1200.0);
    cfg.box_h = cfg.box_h.clamp(0.0, 900.0);
    let allowed_fonts = [
        "Segoe UI",
        "Arial",
        "Tahoma",
        "Verdana",
        "Trebuchet MS",
        "Calibri",
        "Candara",
        "Consolas",
        "Georgia",
        "Bahnschrift",
    ];
    if !allowed_fonts.contains(&cfg.font_family.as_str()) {
        cfg.font_family = "Segoe UI".to_string();
    }
    cfg
}

fn demo_stats(tick: &mut f64) -> LiveStats {
    *tick += 1.0;
    let game_time = 1062.0 + *tick;
    let cs = 142.0 + (*tick / 3.0).floor();
    LiveStats {
        game_time,
        game_mode: "CLASSIC".into(),
        champion: "Vayne".into(),
        level: 9 + (game_time / 600.0).floor() as u32,
        cs,
        cs_per_min: cs / (game_time / 60.0),
        gold: 3120.0 + *tick * 6.5,
        gold_per_min: (3120.0 + *tick * 6.5) / (game_time / 60.0),
        kills: 3,
        deaths: 1,
        assists: 2,
        kill_participation: 71.4,
        enemies: Vec::new(),
        dead_enemies: Vec::new(),
        gold_diff_est: 1250.0,
        enemy_spells: vec![
            ("Karthus".to_string(), "Flash".to_string(), 9),
            ("Karthus".to_string(), "Unleashed Teleport".to_string(), 9),
            ("Yuumi".to_string(), "Ignite".to_string(), 9),
            ("Shaco".to_string(), "Smite".to_string(), 9),
            ("Sett".to_string(), "Flash".to_string(), 9),
            ("Vayne".to_string(), "Heal".to_string(), 9),
        ],
    }
}

/// Override the API's floored creep score with the exact HUD value when
/// the pixel reader can see the game.
pub fn apply_pixel_cs(stats: &mut LiveStats) {
    // Only when a League game window exists (don't read random desktop pixels).
    if pixels::league_hwnd().is_null() {
        return;
    }
    // Screen BitBlt forces a DWM readback over the game, so read the CS
    // digits at most ~1.2x/s and reuse the last exact value in between.
    static CS_CACHE: std::sync::Mutex<Option<(std::time::Instant, u32)>> =
        std::sync::Mutex::new(None);
    let mut cache = CS_CACHE.lock().unwrap();
    let stale = match *cache {
        Some((t, _)) => t.elapsed() >= Duration::from_millis(800),
        None => true,
    };
    if stale {
        if let Some(crop) = pixels::grab_cs_region() {
            if let Some(cs) = pixels::read_cs(&crop) {
                *cache = Some((Instant::now(), cs as u32));
            }
        }
    }
    if let Some((_, cs)) = *cache {
        // The API floors CS to the nearest 10, so a sane exact value is
        // within [api_cs, api_cs + 9]; reject wild misreads.
        let api_cs = stats.cs as u32;
        if cs >= api_cs && cs <= api_cs + 15 {
            stats.cs = cs as f64;
            let mins = (stats.game_time / 60.0).max(0.0);
            stats.cs_per_min = if mins > 0.0 { cs as f64 / mins } else { 0.0 };
        }
    }
}

/// Keep League in Borderless (WindowMode=2) whenever the game isn't running,
/// so a fullscreen choice never blocks the overlay. Backs up the original.
fn enforce_borderless() {
    // Borderless is required for the overlay to draw over the game, so it is
    // always enforced (when the game is not running).
    // Only touch the config when the game itself is not running.
    if !pixels::league_hwnd().is_null() {
        return;
    }
    let path = std::path::Path::new(r"C:\Riot Games\League of Legends\Config\game.cfg");
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    if !text.lines().any(|l| l.trim() == "WindowMode=0") {
        return;
    }
    let backup_base = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
    let backup = std::path::PathBuf::from(backup_base)
        .join("lightlolhelper")
        .join("game.cfg.bak");
    if !backup.exists() {
        if let Some(dir) = backup.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&backup, &text);
    }
    let fixed: String = text
        .lines()
        .map(|l| if l.trim() == "WindowMode=0" { "WindowMode=2" } else { l })
        .collect::<Vec<_>>()
        .join("\r\n");
    let _ = std::fs::write(path, format!("{fixed}\r\n"));
}

fn console_mode(demo: bool) {
    let client = build_client();
    let mut tick = 0.0;
    let mut waiting = false;
    loop {
        let result = if demo {
            Ok(demo_stats(&mut tick))
        } else {
            fetch_live(&client).map(|mut s| {
                apply_pixel_cs(&mut s);
                s
            })
        };
        match result {
            Ok(s) => {
                waiting = false;
                use std::io::Write;
                print!(
                    "\r{} | {} | Lv{} | CS {:.0} ({:.1}/min) | Gold {:.0} ({:.0}/min) | {}/{}/{} (KP {:.0}%) | {}   ",
                    s.clock(),
                    s.game_mode,
                    s.level,
                    s.cs,
                    s.cs_per_min,
                    s.gold,
                    s.gold_per_min,
                    s.kills,
                    s.deaths,
                    s.assists,
                    s.kill_participation,
                    s.champion
                );
                let _ = std::io::stdout().flush();
            }
            Err(_) => {
                if !waiting {
                    println!(
                        "Waiting for a League game on {} (the API only exists while a game is running)...",
                        data::api_base()
                    );
                    waiting = true;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(windows)]
mod overlay {
    use super::*;
    use std::sync::atomic::{AtomicIsize, Ordering};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BeginPaint,
        CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, CreateCompatibleDC, CreateDIBSection, CreateFontW,
        CreateSolidBrush, DEFAULT_CHARSET, DIB_RGB_COLORS, DeleteDC, DeleteObject, Ellipse,
        EndPaint, FillRect, GetDC, GetStockObject, HBRUSH, HFONT, InvalidateRect,
        OUT_DEFAULT_PRECIS, PAINTSTRUCT, ReleaseDC, SRCCOPY, SelectObject, SetBkMode, SetTextColor,
        SetDIBitsToDevice, TRANSPARENT, TextOutW,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::Foundation::{POINT, SIZE};
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
    use windows_sys::Win32::UI::WindowsAndMessaging::LoadIconW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        LoadCursorW, SetCursor, IDC_ARROW, IDC_SIZENWSE, WM_SETCURSOR,
    };
    use windows_sys::Win32::Graphics::Gdi::{DrawTextW, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetCursorPos, GetForegroundWindow,
        GetMessageW, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, IsIconic, IsWindowVisible, WM_MOUSEACTIVATE,
        KillTimer, LWA_ALPHA, MSG, PostQuitMessage, RegisterClassW, SWP_NOACTIVATE, SWP_NOSIZE,
        SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos,
        ULW_ALPHA, UpdateLayeredWindow,
        ShowWindow, TranslateMessage, WM_DESTROY, WM_LBUTTONDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONUP,
        WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP,
        WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_EX_APPWINDOW, WS_POPUP, SW_SHOWNOACTIVATE, SW_HIDE, GWL_EXSTYLE,
        LoadImageW, SendMessageW, WM_ACTIVATE, WM_SETICON, IMAGE_ICON, LR_DEFAULTCOLOR,
    };

    static HWND_STORE: AtomicIsize = AtomicIsize::new(0);
    static DEMO_TICK: Mutex<f64> = Mutex::new(0.0);
    static DRAGGING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static DRAG_OFF: Mutex<(i32, i32)> = Mutex::new((0, 0));
    /// Bottom-right corner resize: cursor start + logical size at drag start.
    static RESIZING: AtomicBool = AtomicBool::new(false);
    static RESIZE_START: Mutex<(i32, i32, f32, f32)> = Mutex::new((0, 0, 0.0, 0.0));
    static LAST_PAINT: Mutex<String> = Mutex::new(String::new());
    /// Settings gear button rect in client coordinates (set when painting).
    static GEAR_RECT: Mutex<(i32, i32, i32, i32)> = Mutex::new((0, 0, 0, 0));
    /// Job object + child so the settings app lives and dies with the overlay.
    static SETTINGS_JOB: Mutex<isize> = Mutex::new(0);
    static SETTINGS_CHILD: Mutex<Option<std::process::Child>> = Mutex::new(None);

    fn close_settings_windows() {
        for title in ["lightlolhelper - appearance", "lightlolhelper - saved"] {
            let wt = wide(title);
            let h = crate::find_window(&wt);
            if !h.is_null() {
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                        h,
                        0x0010, // WM_CLOSE
                        0,
                        0,
                    );
                }
            }
        }
    }

    /// Launch the settings GUI as a console-less app process, assigned to a
    /// job object with KILL_ON_JOB_CLOSE so it terminates whenever the overlay
    /// process ends (even if killed).
    unsafe fn spawn_settings_child() {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        let job = {
            let mut j = SETTINGS_JOB.lock().unwrap();
            if *j == 0 {
                unsafe {
                    let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                    if !h.is_null() {
                        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION =
                            std::mem::zeroed();
                        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                        SetInformationJobObject(
                            h,
                            JobObjectExtendedLimitInformation,
                            &info as *const _ as *const std::ffi::c_void,
                            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                        );
                    }
                    *j = h as isize;
                }
            }
            *j
        };
        let Some(script) = crate::settings_script_path() else {
            crate::log_line("settings.ps1 not found next to the exe or in tools/");
            return;
        };
        match std::process::Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&script)
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()
        {
            Ok(child) => {
                if job != 0 {
                    unsafe {
                        AssignProcessToJobObject(job as _, child.as_raw_handle() as _);
                    }
                }
                *SETTINGS_CHILD.lock().unwrap() = Some(child);
            }
            Err(e) => crate::log_line(&format!("failed to launch settings app: {e}")),
        }
    }

    fn save_config(cfg: &Config) {
        let path = config_file();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(cfg) {
            let _ = std::fs::write(path, json);
        }
    }
    // Overlay position as fractions of the League client area. Default matches
    // U.GG's game-stats overlay position (3346,155 on a 3818x2032 client = 87.6%, 7.6%).
    static POS_PCT: Mutex<(f64, f64)> = Mutex::new((0.8764, 0.0765));
    const WIN_W: f64 = 390.0;
    const WIN_H: f64 = 84.0;

    fn pos_file() -> std::path::PathBuf {
        let base = std::env::var("APPDATA").unwrap_or_else(|_| "C:\\".to_string());
        std::path::PathBuf::from(base).join("lightlolhelper").join("position.json")
    }

    fn load_pos() {
        if let Ok(text) = std::fs::read_to_string(pos_file()) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                if let (Some(x), Some(y)) = (v["x"].as_f64(), v["y"].as_f64()) {
                    if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) {
                        *POS_PCT.lock().unwrap() = (x, y);
                    }
                }
            }
        }
    }

    fn save_pos() {
        let (x, y) = *POS_PCT.lock().unwrap();
        let path = pos_file();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, format!("{{\"x\":{x:.6},\"y\":{y:.6}}}"));
    }

    fn dpi_scale(hwnd: HWND) -> f32 {
        unsafe {
            let dpi = GetDpiForWindow(hwnd);
            if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
        }
    }

    fn colorref(rgb: [u8; 3]) -> u32 {
        rgb[0] as u32 | (rgb[1] as u32) << 8 | (rgb[2] as u32) << 16
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_PAINT => {
                // Layered window painted exclusively via UpdateLayeredWindow.
                0
            }
            WM_TIMER => {
                // Pick up settings changes from the GUI about once a second.
                static CFG_TICKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                if CFG_TICKS.fetch_add(1, Ordering::Relaxed) % 10 == 0
                    && !RESIZING.load(Ordering::Relaxed)
                {
                    let fresh = load_config();
                    *config().lock().unwrap() = fresh;
                }
                // Demo mode advances its own clock; live mode is fed by the poll thread.
                let demo = shared().lock().unwrap().demo;
                if demo {
                    // Repaint timer runs 4x per second per poll tick.
                    static DEMO_DIV: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                    let n = DEMO_DIV.fetch_add(1, Ordering::Relaxed);
                    if n % 4 == 0 {
                        let mut tick = DEMO_TICK.lock().unwrap();
                        let stats = demo_stats(&mut tick);
                        let mut guard = shared().lock().unwrap();
                        guard.stats = Some(stats);
                        guard.error = None;
                    }
                }
                // Only visible during an active game while the game window is
                // in front (or in demo mode), and repositioned to stick to the
                // game client area so it follows moving/resized windowed games.
                let has_stats = shared().lock().unwrap().stats.is_some();
                let league = pixels::league_hwnd();
                let active = if demo {
                    true
                } else {
                    !league.is_null()
                        && has_stats
                        && unsafe { IsWindowVisible(league) != 0 && IsIconic(league) == 0 }
                        && unsafe { GetForegroundWindow() == league }
                };
                static PANEL_SHOWN: AtomicBool = AtomicBool::new(false);
                unsafe {
                    if active {
                        static LAST_RECT: Mutex<Option<(i32, i32, i32, i32)>> = Mutex::new(None);
                        if !demo && !DRAGGING.load(Ordering::Relaxed) {
                            if let Some((cx, cy, cw, ch)) = pixels::league_client_rect() {
                                let (px, py) = *POS_PCT.lock().unwrap();
                                let x0 = cx + (px * cw as f64).round() as i32;
                                let y0 = cy + (py * ch as f64).round() as i32;
                                let mut cfg_now = config().lock().unwrap().clone();
                                let s = dpi_scale(hwnd) * cfg_now.font_scale;
                                let lines_now = build_lines(&shared().lock().unwrap(), &cfg_now);
                                // Auto-fit the height: when the set of shown
                                // rows changes (e.g. champion level turned
                                // off) or a saved manual height is bigger than
                                // the content, drop the manual box_h and let
                                // the panel size itself to the rows.
                                {
                                    let sig: String = lines_now
                                        .iter()
                                        .map(|(l, _, _)| l.clone())
                                        .collect::<Vec<_>>()
                                        .join("|");
                                    static LAST_LINES_SIG: Mutex<String> =
                                        Mutex::new(String::new());
                                    let mut last = LAST_LINES_SIG.lock().unwrap();
                                    let rows_changed = !last.is_empty() && *last != sig;
                                    *last = sig;
                                    drop(last);
                                    let expected =
                                        2.0 * CARD_MARGIN + 22.0 + lines_now.len() as f32 * LINE_STEP;
                                    if cfg_now.box_h > 0.0
                                        && (rows_changed || cfg_now.box_h > expected + 2.0)
                                    {
                                        cfg_now.box_h = 0.0;
                                        {
                                            let mut g = config().lock().unwrap();
                                            g.box_h = 0.0;
                                        }
                                        save_config(&cfg_now);
                                    }
                                }
                                let log_w = if cfg_now.box_w > 0.0 {
                                    cfg_now.box_w
                                } else {
                                    WIN_W as f32
                                };
                                let w = (log_w as f64 * s as f64).round() as i32;
                                let h = if cfg_now.box_h > 0.0 {
                                    (cfg_now.box_h * s).round() as i32
                                } else {
                                    lines_height(&lines_now, s)
                                };
                                // Keep the whole panel inside the game window so
                                // the right-aligned values never fall off-screen.
                                let x = x0.clamp(cx, (cx + cw - w).max(cx));
                                let y = y0.clamp(cy, (cy + ch - h).max(cy));
                                let mut lr = LAST_RECT.lock().unwrap();
                                if *lr != Some((x, y, w, h)) {
                                    SetWindowPos(
                                        hwnd,
                                        HWND_TOPMOST,
                                        x,
                                        y,
                                        w,
                                        h,
                                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                                    );
                                    *lr = Some((x, y, w, h));
                                }
                            }
                        }
                        if !PANEL_SHOWN.swap(true, Ordering::Relaxed) {
                            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                            // A freshly shown layered window has no surface yet.
                            let mut lp = LAST_PAINT.lock().unwrap();
                            *lp = String::new();
                        }
                        // Only repaint when the rendered content actually
                        // changes, and never more than ~once a second (each
                        // UpdateLayeredWindow over the game can hitch a frame).
                        let sig = {
                            let sh = shared().lock().unwrap();
                            let cfg = config().lock().unwrap().clone();
                            let lines_now = build_lines(&sh, &cfg);
                            format!(
                                "{:?}|{},{},{},{},{:.2},{:.0},{:.0}",
                                lines_now,
                                cfg.bg[0], cfg.fg[0], cfg.dim[0], cfg.opacity,
                                cfg.font_scale * 100.0, cfg.box_w * 10.0, cfg.box_h * 10.0
                            )
                        };
                        let mut lp = LAST_PAINT.lock().unwrap();
                        if *lp != sig {
                            static LAST_PRESENT: Mutex<Option<std::time::Instant>> =
                                Mutex::new(None);
                            let ok = {
                                let mut lastp = LAST_PRESENT.lock().unwrap();
                                let due = match *lastp {
                                    Some(t) => t.elapsed() >= Duration::from_millis(800),
                                    None => true,
                                };
                                if due {
                                    *lastp = Some(std::time::Instant::now());
                                }
                                due
                            };
                            if ok {
                                *lp = sig;
                                drop(lp);
                                unsafe { present(hwnd) };
                            }
                        }
                    } else {
                        if PANEL_SHOWN.swap(false, Ordering::Relaxed) {
                            ShowWindow(hwnd, SW_HIDE);
                        }
                    }
                    sync_ghost_slots();
                    sync_spell_window(active);
                }
                0
            }
            WM_LBUTTONDOWN => {
                unsafe {
                    let mut pt = POINT { x: 0, y: 0 };
                    GetCursorPos(&mut pt);
                    let mut rc: RECT = std::mem::zeroed();
                    GetWindowRect(hwnd, &mut rc);
                    let ww = rc.right - rc.left;
                    let wh = rc.bottom - rc.top;
                    // Settings gear button: single, persistent settings window.
                    // If it is already open, bring it to the front instead of
                    // spawning another copy.
                    let cp = POINT { x: pt.x - rc.left, y: pt.y - rc.top };
                    let gear = *GEAR_RECT.lock().unwrap();
                    if cp.x >= gear.0 && cp.x <= gear.2 && cp.y >= gear.1 && cp.y <= gear.3
                        && gear.2 > gear.0
                    {
                        let mut existing = std::ptr::null_mut();
                        for title in ["lightlolhelper - appearance", "lightlolhelper - saved"] {
                            let wt = wide(title);
                            let h = crate::find_window(&wt);
                            if !h.is_null() {
                                existing = h;
                                break;
                            }
                        }
                        if !existing.is_null() {
                            let _ = crate::show_existing_settings(existing);
                        } else {
                            unsafe { spawn_settings_child() };
                        }
                        return 0;
                    }
                    // Bottom-right corner (22 px hit area) resizes the panel.
                    if pt.x >= rc.right - 32 && pt.y >= rc.bottom - 32 {
                        let sc = dpi_scale(hwnd) * config().lock().unwrap().font_scale;
                        let lw = ww as f32 / sc;
                        let lh = wh as f32 / sc;
                        *RESIZE_START.lock().unwrap() = (pt.x, pt.y, lw, lh);
                        RESIZING.store(true, Ordering::Relaxed);
                    } else {
                        *DRAG_OFF.lock().unwrap() = (pt.x - rc.left, pt.y - rc.top);
                        DRAGGING.store(true, Ordering::Relaxed);
                    }
                    SetCapture(hwnd);
                }
                0
            }
            WM_MOUSEMOVE => {
                if RESIZING.load(Ordering::Relaxed) {
                    unsafe {
                        let mut pt = POINT { x: 0, y: 0 };
                        GetCursorPos(&mut pt);
                        let (sx, sy, lw0, lh0) = *RESIZE_START.lock().unwrap();
                        let sc = dpi_scale(hwnd) * config().lock().unwrap().font_scale;
                        let nw = (lw0 + (pt.x - sx) as f32 / sc).clamp(140.0, 1200.0);
                        let nh = (lh0 + (pt.y - sy) as f32 / sc).clamp(50.0, 900.0);
                        let mut cfg = config().lock().unwrap();
                        cfg.box_w = nw;
                        cfg.box_h = nh;
                        drop(cfg);
                        let mut lp = LAST_PAINT.lock().unwrap();
                        lp.clear();
                    }
                } else if DRAGGING.load(Ordering::Relaxed) {
                    unsafe {
                        let mut pt = POINT { x: 0, y: 0 };
                        GetCursorPos(&mut pt);
                        let (ox, oy) = *DRAG_OFF.lock().unwrap();
                        let nx = pt.x - ox;
                        let ny = pt.y - oy;
                        if let Some((cx, cy, cw, ch)) = pixels::league_client_rect() {
                            if cw > 0 && ch > 0 {
                                let fx = (nx - cx) as f64 / cw as f64;
                                let fy = (ny - cy) as f64 / ch as f64;
                                *POS_PCT.lock().unwrap() = (fx.clamp(-0.5, 1.5), fy.clamp(-0.5, 1.5));
                            }
                        }
                        SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            nx,
                            ny,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        );
                        unsafe { present(hwnd) };
                    }
                } else if msg == WM_MOUSEMOVE && !DRAGGING.load(Ordering::Relaxed) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                0
            }
            WM_LBUTTONUP => {
                if RESIZING.load(Ordering::Relaxed) {
                    RESIZING.store(false, Ordering::Relaxed);
                    unsafe { ReleaseCapture() };
                    let cfg = config().lock().unwrap().clone();
                    save_config(&cfg);
                } else if DRAGGING.load(Ordering::Relaxed) {
                    DRAGGING.store(false, Ordering::Relaxed);
                    unsafe { ReleaseCapture() };
                    save_pos();
                }
                0
            }
            WM_SETCURSOR => {
                // Never let Windows show a busy/wait cursor over the overlay;
                // use a resize cursor on the bottom-right corner, arrow elsewhere.
                unsafe {
                    let mut pt = POINT { x: 0, y: 0 };
                    GetCursorPos(&mut pt);
                    let mut rc: RECT = std::mem::zeroed();
                    GetWindowRect(hwnd, &mut rc);
                    let corner = pt.x >= rc.right - 32 && pt.y >= rc.bottom - 32;
                    let cur = LoadCursorW(
                        std::ptr::null_mut(),
                        if corner { IDC_SIZENWSE } else { IDC_ARROW },
                    );
                    SetCursor(cur);
                }
                1
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    /// Panel rows as (label, value, has_value). U.GG-style: elapsed metrics
    /// get their own title-case row ("Gold / min", "CS / min").
    fn build_lines(sh: &Shared, cfg: &Config) -> Vec<(String, String, bool)> {
        let mut lines: Vec<(String, String, bool)> = Vec::new();
        match &sh.stats {
            Some(s) => {
                if cfg.cs_pm {
                    lines.push(("CS / min".to_string(), format!("{:.1}", s.cs_per_min), true));
                }
                if cfg.gold_pm {
                    lines.push(("Gold / min".to_string(), format!("{:.0}", s.gold_per_min), true));
                }
                if cfg.meta {
                    lines.push((
                        "Level".to_string(),
                        format!("{} {} {}", s.level, s.clock(), s.champion),
                        true,
                    ));
                }
                if cfg.kda {
                    lines.push((
                        "KDA".to_string(),
                        format!("{}/{}/{}", s.kills, s.deaths, s.assists),
                        true,
                    ));
                }
                if cfg.kp {
                    lines.push((
                        "Kill participation".to_string(),
                        format!("{:.0}%", s.kill_participation),
                        true,
                    ));
                }
                if cfg.gold_diff {
                    let d = s.gold_diff_est;
                    let txt = if d.abs() >= 1000.0 {
                        format!("{}{:.1}k", if d >= 0.0 { "+" } else { "-" }, d.abs() / 1000.0)
                    } else {
                        format!("{}{:.0}", if d >= 0.0 { "+" } else { "-" }, d.abs())
                    };
                    lines.push(("Gold diff (est)".to_string(), txt, false));
                }
            }
            None => {
                lines.push(("lightlolhelper".to_string(), String::new(), false));
                let msg = sh
                    .error
                    .clone()
                    .unwrap_or_else(|| "waiting for a game".to_string());
                lines.push((msg, String::new(), false));
            }
        }
        lines
    }

    /// Shadow margin around the card and its corner radius (logical px).
    const CARD_MARGIN: f32 = 0.0;
    const CARD_RADIUS: f32 = 4.0;

    /// Uniform row height (logical px) — generous, like U.GG's stat list.
    const LINE_STEP: f32 = 36.0;

    fn lines_height(lines: &[(String, String, bool)], sc: f32) -> i32 {
        let h = 2.0 * CARD_MARGIN + 22.0 + lines.len() as f32 * LINE_STEP;
        (h * sc).ceil() as i32
    }

    /// Render the panel into an offscreen DIB and push it to the layered
    /// window in one UpdateLayeredWindow call. This avoids GDI repaints on a
    /// redirected window, which was causing frame-pacing glitches over the game.
    unsafe fn present(hwnd: HWND) {
        let snapshot = shared().lock().unwrap().clone();
        let cfg = config().lock().unwrap().clone();
        unsafe {
            let mut rect: RECT = std::mem::zeroed();
            windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect);
            let pw = rect.right;
            let ph = rect.bottom;
            if pw <= 0 || ph <= 0 {
                return;
            }
            let mut wr: RECT = std::mem::zeroed();
            GetWindowRect(hwnd, &mut wr);
            let screen_dc = GetDC(std::ptr::null_mut());
            if screen_dc.is_null() {
                return;
            }
            let hdc = CreateCompatibleDC(screen_dc);
            if hdc.is_null() {
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return;
            }
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: pw,
                biHeight: -ph,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                biSizeImage: (pw * ph * 4) as u32,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let hbmp = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if hbmp.is_null() || bits.is_null() {
                DeleteDC(hdc);
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return;
            }
            let old = SelectObject(hdc, hbmp as _);
            let sc = dpi_scale(hwnd) * cfg.font_scale;
            let m = (CARD_MARGIN * sc).round() as i32;
            let rad = (CARD_RADIUS * sc).max(2.0);
            {
                // Flat single-colour fill, like U.GG's plain dark panel.
                let buf = std::slice::from_raw_parts_mut(bits as *mut u8, (pw * ph * 4) as usize);
                for px in buf.chunks_exact_mut(4) {
                    px[0] = cfg.bg[2];
                    px[1] = cfg.bg[1];
                    px[2] = cfg.bg[0];
                    px[3] = 255;
                }
            }

            SetBkMode(hdc, TRANSPARENT as i32);
            // One uniform font for every line; hierarchy comes from color only.
            let fs = -(19.5 * sc) as i32;
            let pad_x = m + (16.0 * sc) as i32;
            let fam = wide(&cfg.font_family);
            let font: HFONT = CreateFontW(
                fs, 0, 0, 0, 500, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, 0, fam.as_ptr(),
            );
            SelectObject(hdc, font as _);

            // Settings gear button in the top-right corner.
            let btn = (20.0 * sc) as i32;
            let gear = (
                pw - m - (14.0 * sc) as i32 - btn,
                m + (6.0 * sc) as i32,
                pw - m - (14.0 * sc) as i32,
                m + (6.0 * sc) as i32 + btn,
            );
            *GEAR_RECT.lock().unwrap() = gear;
            {
                let fs_gear = -(15.0 * sc) as i32;
                let fg_font: HFONT = CreateFontW(
                    fs_gear, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32,
                    CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, 0,
                    wide("Segoe UI Symbol").as_ptr(),
                );
                SelectObject(hdc, fg_font as _);
                SetTextColor(hdc, colorref(cfg.dim));
                let mut grc = RECT { left: gear.0, top: gear.1, right: gear.2, bottom: gear.3 };
                let wg = wide("\u{2699}");
                DrawTextW(hdc, wg.as_ptr(), (wg.len() - 1) as i32, &mut grc, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
                DeleteObject(fg_font);
            }

            // U.GG-style stat rows: plain title-case label on the left, value
            // right-aligned on the same line, uniform font and roomy spacing.
            let lines = build_lines(&snapshot, &cfg);
            let row_h = (LINE_STEP * sc) as i32;
            let mut y = m + (11.0 * sc) as i32;
            let right = gear.0 - (8.0 * sc) as i32;
            for (label, value, _) in &lines {
                let mut rc = RECT { left: pad_x, top: y, right, bottom: y + row_h };
                SetTextColor(hdc, colorref(cfg.dim));
                let wl = wide(label);
                DrawTextW(hdc, wl.as_ptr(), (wl.len() - 1) as i32, &mut rc, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
                if !value.is_empty() {
                    SetTextColor(hdc, colorref(cfg.fg));
                    let wv = wide(value);
                    DrawTextW(hdc, wv.as_ptr(), (wv.len() - 1) as i32, &mut rc, DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
                }
                y += row_h;
            }
            DeleteObject(font);

            let _ = (m, rad);
            // Constant-alpha blend only: per-pixel alpha layered surfaces are
            // what brought the once-a-second frame-pacing glitch back.
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: cfg.opacity as u8,
                AlphaFormat: 0,
            };
            let pt_dst = POINT { x: wr.left, y: wr.top };
            let sz = SIZE { cx: pw, cy: ph };
            let pt_src = POINT { x: 0, y: 0 };
            let _ = UpdateLayeredWindow(
                hwnd,
                std::ptr::null_mut(),
                &pt_dst,
                &sz,
                hdc,
                &pt_src,
                0,
                &blend,
                ULW_ALPHA,
            );
            SelectObject(hdc, old);
            DeleteObject(hbmp as _);
            DeleteDC(hdc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
        }
    }

    /// Invisible owner window that gives the app a permanent taskbar button
    /// (title "LOL Helper", proper exe icon). Clicking it opens the settings
    /// window; closing it quits the overlay.
    unsafe extern "system" fn taskbar_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_ACTIVATE => {
                if (wparam & 0xFFFF) != 0 {
                    let mut existing = std::ptr::null_mut();
                    for title in ["lightlolhelper - appearance", "lightlolhelper - saved"] {
                        let wt = wide(title);
                        let h = crate::find_window(&wt);
                        if !h.is_null() {
                            existing = h;
                            break;
                        }
                    }
                    if !existing.is_null() {
                        let _ = crate::show_existing_settings(existing);
                    } else {
                        unsafe { spawn_settings_child() };
                    }
                }
                0
            }
            0x0010 => {
                // WM_CLOSE (taskbar right-click -> Close): quit the overlay.
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    unsafe extern "system" fn ghost_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_TIMER => {
                static LAST_KEY: Mutex<String> = Mutex::new(String::new());
                let snap = shared().lock().unwrap().clone();
                let items: Vec<(f32, f32, u64, Arc<Vec<u8>>)> = snap
                    .ghosts
                    .iter()
                    .filter(|g| !g.visible && g.age_s >= minimap::GHOST_DELAY_SECS)
                    .filter_map(|g| {
                        g.icon
                            .clone()
                            .map(|ic| (g.x, g.y, (g.age_s / 2) * 2, ic))
                    })
                    .collect();
                let active = !snap.demo && snap.map_rect.is_some() && !items.is_empty();
                if active {
                    let (rx, ry, rw, rh) = snap.map_rect.unwrap();
                    let key = format!(
                        "{rx},{ry},{rw},{rh}|{}",
                        items
                            .iter()
                            .map(|(x, y, a, _)| format!("{x:.4},{y:.4},{a}"))
                            .collect::<Vec<_>>()
                            .join(";")
                    );
                    let mut lk = LAST_KEY.lock().unwrap();
                    if *lk != key {
                        *lk = key;
                        unsafe {
                            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                            ghost_present(hwnd, rx, ry, rw, rh, &items);
                        }
                    }
                } else {
                    unsafe { ShowWindow(hwnd, SW_HIDE) };
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    const DIGIT_GLYPHS: [[u8; 5]; 11] = [
        [0b111, 0b101, 0b101, 0b101, 0b111], // 0
        [0b010, 0b110, 0b010, 0b010, 0b111], // 1
        [0b111, 0b001, 0b111, 0b100, 0b111], // 2
        [0b111, 0b001, 0b111, 0b001, 0b111], // 3
        [0b101, 0b101, 0b111, 0b001, 0b001], // 4
        [0b111, 0b100, 0b111, 0b001, 0b111], // 5
        [0b111, 0b100, 0b111, 0b101, 0b111], // 6
        [0b111, 0b001, 0b001, 0b001, 0b001], // 7
        [0b111, 0b101, 0b111, 0b101, 0b111], // 8
        [0b111, 0b101, 0b111, 0b001, 0b111], // 9
        [0b011, 0b100, 0b010, 0b001, 0b110], // s
    ];

    unsafe fn draw_age_text(buf: &mut [u8], w: i32, h: i32, x0: i32, y0: i32, age: u64) {
        let text = format!("{age}s");
        let scale = 3i32;
        for (ci, ch) in text.chars().enumerate() {
            let idx = match ch {
                '0'..='9' => (ch as u8 - b'0') as usize,
                _ => 10,
            };
            let glyph = DIGIT_GLYPHS[idx];
            for (ry, row) in glyph.iter().enumerate() {
                for rx in 0..3 {
                    if row & (1 << (2 - rx)) == 0 {
                        continue;
                    }
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = x0 + ci as i32 * 4 * scale + rx * scale + sx;
                            let py = y0 + ry as i32 * scale + sy;
                            if px < 0 || py < 0 || px >= w || py >= h {
                                continue;
                            }
                            let i = ((py * w + px) * 4) as usize;
                            // premultiplied gold (247,196,70) at ~0.9 alpha
                            buf[i] = 70;
                            buf[i + 1] = 196;
                            buf[i + 2] = 247;
                            buf[i + 3] = 235;
                        }
                    }
                }
            }
        }
    }

    static GHOST_SLOTS: Mutex<Vec<isize>> = Mutex::new(Vec::new());
    static SLOT_KEYS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static SLOT_POS: Mutex<Vec<(i32, i32)>> = Mutex::new(Vec::new());

    /// Draw one ghost marker (icon + age) into a small per-ghost layered
    /// window â€” far cheaper for DWM than one big minimap-sized layer.
    unsafe fn slot_present(hwnd: HWND, x: i32, y: i32, age: u64, icon: &Arc<Vec<u8>>) {
        let sw = minimap::ICON_DRAW as i32 + 40;
        let sh = minimap::ICON_DRAW as i32;
        unsafe {
            let screen_dc = GetDC(std::ptr::null_mut());
            if screen_dc.is_null() {
                return;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_null() {
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return;
            }
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: sw,
                biHeight: -sh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                biSizeImage: (sw * sh * 4) as u32,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if hbmp.is_null() || bits.is_null() {
                DeleteDC(mem_dc);
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return;
            }
            let old = SelectObject(mem_dc, hbmp as _);
            let mut buf = vec![0u8; (sw * sh * 4) as usize];
            // icon is premultiplied BGRA, copy straight into the top-left
            let size = minimap::ICON_DRAW;
            for sy in 0..size {
                for sx in 0..size {
                    let si = (sy * size + sx) * 4;
                    let di = ((sy as i32 * sw + sx as i32) * 4) as usize;
                    buf[di] = icon[si];
                    buf[di + 1] = icon[si + 1];
                    buf[di + 2] = icon[si + 2];
                    buf[di + 3] = icon[si + 3];
                }
            }
            // Age label ("Ns", gold) — re-pushed only when the 5 s bucket ticks.
            draw_age_text(&mut buf, sw, sh, size as i32 + 2, 20, age);
            std::ptr::copy_nonoverlapping(buf.as_ptr(), bits as *mut u8, buf.len());

            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: config().lock().unwrap().ghost_opacity as u8,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let pt_dst = POINT { x, y };
            let sz = SIZE { cx: sw, cy: sh };
            let pt_src = POINT { x: 0, y: 0 };
            let _ = UpdateLayeredWindow(
                hwnd,
                std::ptr::null_mut(),
                &pt_dst,
                &sz,
                mem_dc,
                &pt_src,
                0,
                &blend,
                ULW_ALPHA,
            );
            SelectObject(mem_dc, old);
            DeleteObject(hbmp as _);
            DeleteDC(mem_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
        }
    }

    /// Position/update the pool of small ghost windows from shared state.
    unsafe fn sync_ghost_slots() {
        let snap = shared().lock().unwrap().clone();
        let ghost_op = config().lock().unwrap().ghost_opacity;
        let slots = GHOST_SLOTS.lock().unwrap().clone();
        let mut keys = SLOT_KEYS.lock().unwrap();
        let mut positions = SLOT_POS.lock().unwrap();
        if keys.len() != slots.len() {
            keys.resize(slots.len(), String::new());
            positions.resize(slots.len(), (i32::MIN, i32::MIN));
        }
        let shown: Vec<&minimap::GhostView> = snap
            .ghosts
            .iter()
            .filter(|g| !g.visible && g.age_s >= minimap::GHOST_DELAY_SECS && g.icon.is_some())
            .collect();
        let map = snap.map_rect;
        for (i, &h) in slots.iter().enumerate() {
            let hwnd = h as HWND;
            match (shown.get(i), map) {
                (Some(g), Some((rx, ry, rw, rh))) => {
                    // Age is quantised to 5 s buckets and position is NOT
                    // part of the surface key: an UpdateLayeredWindow with
                    // per-pixel alpha over the game hitches a frame, so the
                    // bitmap is only re-uploaded when the age label, icon or
                    // map rect changes. Enemy movement is handled by moving
                    // the window with SetWindowPos (no surface upload).
                    let age = (g.age_s / 5) * 5;
                    let size = minimap::ICON_DRAW as f32;
                    let x = rx + (g.x * rw as f32 - size / 2.0) as i32;
                    let y = ry + (g.y * rh as f32 - size / 2.0) as i32;
                    if let Some(icon) = &g.icon {
                        let key = format!(
                            "{rw},{rh},{age},{ghost_op},{:p}",
                            std::sync::Arc::as_ptr(icon)
                        );
                        if keys[i] != key {
                            keys[i] = key;
                            positions[i] = (x, y);
                            unsafe {
                                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                                let shown_age = if age == 0 { g.age_s } else { age };
                                slot_present(hwnd, x, y, shown_age, icon);
                            }
                        } else if positions[i] != (x, y) {
                            positions[i] = (x, y);
                            unsafe {
                                SetWindowPos(
                                    hwnd,
                                    HWND_TOPMOST,
                                    x,
                                    y,
                                    0,
                                    0,
                                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                                );
                            }
                        }
                    }
                }
                _ => {
                    if !keys[i].is_empty() {
                        keys[i].clear();
                        positions[i] = (i32::MIN, i32::MIN);
                        unsafe { ShowWindow(hwnd, SW_HIDE) };
                    }
                }
            }
        }
    }

    unsafe fn ghost_present(
        hwnd: HWND,
        rx: i32,
        ry: i32,
        rw: i32,
        rh: i32,
        items: &[(f32, f32, u64, Arc<Vec<u8>>)],
    ) {
        if rw <= 0 || rh <= 0 {
            return;
        }
        unsafe {
            let screen_dc = GetDC(std::ptr::null_mut());
            if screen_dc.is_null() {
                return;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_null() {
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return;
            }
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: rw,
                biHeight: -rh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                biSizeImage: (rw * rh * 4) as u32,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let hbmp = CreateDIBSection(
                mem_dc,
                &bmi,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if hbmp.is_null() || bits.is_null() {
                DeleteDC(mem_dc);
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return;
            }
            let old = SelectObject(mem_dc, hbmp as _);

            let mut buf = vec![0u8; (rw * rh * 4) as usize];
            let size = minimap::ICON_DRAW as i32;
            for (gx, gy, age, icon) in items {
                let cx = (*gx * rw as f32) as i32;
                let cy = (*gy * rh as f32) as i32;
                let x0 = cx - size / 2;
                let y0 = cy - size / 2;
                for sy in 0..size {
                    let py = y0 + sy;
                    if py < 0 || py >= rh {
                        continue;
                    }
                    for sx in 0..size {
                        let px = x0 + sx;
                        if px < 0 || px >= rw {
                            continue;
                        }
                        let si = ((sy * size + sx) * 4) as usize;
                        let a = icon[si + 3] as u32;
                        if a == 0 {
                            continue;
                        }
                        let di = ((py * rw + px) * 4) as usize;
                        let inv = 255 - a;
                        // source-over (premultiplied)
                        buf[di] = (icon[si] as u32 + buf[di] as u32 * inv / 255).min(255) as u8;
                        buf[di + 1] =
                            (icon[si + 1] as u32 + buf[di + 1] as u32 * inv / 255).min(255) as u8;
                        buf[di + 2] =
                            (icon[si + 2] as u32 + buf[di + 2] as u32 * inv / 255).min(255) as u8;
                        buf[di + 3] =
                            (a + buf[di + 3] as u32 * inv / 255).min(255) as u8;
                    }
                }
                draw_age_text(&mut buf, rw, rh, x0 + size + 2, cy - 8, *age);
            }
            std::ptr::copy_nonoverlapping(buf.as_ptr(), bits as *mut u8, buf.len());

            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let pt_dst = POINT { x: rx, y: ry };
            let sz = SIZE { cx: rw, cy: rh };
            let pt_src = POINT { x: 0, y: 0 };
            let _ = UpdateLayeredWindow(
                hwnd,
                std::ptr::null_mut(),
                &pt_dst,
                &sz,
                mem_dc,
                &pt_src,
                0,
                &blend,
                ULW_ALPHA,
            );
            SelectObject(mem_dc, old);
            DeleteObject(hbmp as _);
            DeleteDC(mem_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
        }
    }

    // -----------------------------------------------------------------------
    // Manual summoner spell cooldown buttons: one opaque, clickable button per
    // enemy summoner spell on the left side of the game window. Clicking one
    // starts that spell's base cooldown; the remaining time counts down on the
    // button itself. No injection, no memory reading: the button press is the
    // only trigger.
    // -----------------------------------------------------------------------
    const SPELL_W: i32 = 170;
    const SPELL_ROW_H: i32 = 56;
    const SPELL_PAD_Y: i32 = 4;
    const SPELL_ICON: f32 = 46.0;
    const SPELL_MAX_ROWS: usize = 10;
    static SPELL_HWND: AtomicIsize = AtomicIsize::new(0);
    static SPELL_SHOWN: AtomicBool = AtomicBool::new(false);
    static SPELL_SCALE: Mutex<f32> = Mutex::new(1.0);
    static SPELL_OPACITY: Mutex<u8> = Mutex::new(0);
    static SPELL_SIG: Mutex<String> = Mutex::new(String::new());
    /// Strip top-left as fractions of the League client area (set by dragging).
    static SPELL_POS: Mutex<Option<(f64, f64)>> = Mutex::new(None);
    /// Drag state: 0 = none, 1 = moving (right-drag), 2 = resizing (corner).
    static SPELL_DRAG_MODE: Mutex<u8> = Mutex::new(0);
    static SPELL_DRAG_LAST: Mutex<(i32, i32)> = Mutex::new((0, 0));
    static SPELL_DRAG_RESIZE: Mutex<(i32, f32, i32)> = Mutex::new((0, 1.0, 0));
    static SPELL_DRAG_SCALE: Mutex<Option<f32>> = Mutex::new(None);
    /// Left-button state: click vs drag is decided by how far the cursor moves.
    static SPELL_LDOWN: AtomicBool = AtomicBool::new(false);
    static SPELL_LSTART: Mutex<(i32, i32)> = Mutex::new((0, 0));
    static SPELL_PENDING_ROW: Mutex<Option<usize>> = Mutex::new(None);
    static SPELL_SUPPRESS_UP: AtomicBool = AtomicBool::new(false);

    fn spell_pos_file() -> std::path::PathBuf {
        let base = std::env::var("APPDATA").unwrap_or_else(|_| "C:\\".to_string());
        std::path::PathBuf::from(base)
            .join("lightlolhelper")
            .join("spell_pos.json")
    }

    fn load_spell_pos() {
        if let Ok(text) = std::fs::read_to_string(spell_pos_file()) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                if let (Some(x), Some(y)) = (v["x"].as_f64(), v["y"].as_f64()) {
                    *SPELL_POS.lock().unwrap() = Some((x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)));
                }
            }
        }
    }

    fn save_spell_pos() {
        if let Some((x, y)) = *SPELL_POS.lock().unwrap() {
            let path = spell_pos_file();
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, format!("{{\"x\":{x:.6},\"y\":{y:.6}}}"));
        }
    }
    static SPELL_GAME_TIME: Mutex<f64> = Mutex::new(-1.0);
    static SPELL_TIMERS: OnceLock<
        Mutex<std::collections::HashMap<(String, String), (Instant, u64)>>,
    > = OnceLock::new();
    /// Last chat line applied per button so the same OCR line does not reset
    /// the timer on every scan; a newer line with a different remaining time
    /// overrides it.
    static LAST_CHAT_APPLIED: OnceLock<
        Mutex<std::collections::HashMap<(String, String), String>>,
    > = OnceLock::new();

    fn spell_timers(
    ) -> &'static Mutex<std::collections::HashMap<(String, String), (Instant, u64)>> {
        SPELL_TIMERS.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
    }

    fn last_chat_applied(
    ) -> &'static Mutex<std::collections::HashMap<(String, String), String>> {
        LAST_CHAT_APPLIED.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
    }

    /// Apply spell events parsed from chat OCR (newest instance per
    /// champion+spell already chosen by chat_ocr::parse_spell_lines).
    fn edit_distance(a: &str, b: &str) -> usize {
        let a: Vec<char> = a.chars().collect();
        let b: Vec<char> = b.chars().collect();
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        let mut cur = vec![0usize; b.len() + 1];
        for i in 1..=a.len() {
            cur[0] = i;
            for j in 1..=b.len() {
                let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
                cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            }
            std::mem::swap(&mut prev, &mut cur);
        }
        prev[b.len()]
    }

    /// "mm:ss" chat timestamp -> seconds since game start.
    fn stamp_secs(stamp: &str) -> Option<f64> {
        let (m, s) = stamp.split_once(':')?;
        let m: f64 = m.trim().parse().ok()?;
        let s: f64 = s.trim().parse().ok()?;
        Some(m * 60.0 + s)
    }

    /// Returns (matched_any_row, changed_any_timer). The cooldown always
    /// counts from the chat timestamp, not from the moment OCR saw the line:
    /// remaining = cooldown - (game_time - timestamp).
    fn apply_chat_events(
        events: &[crate::chat_ocr::ChatSpell],
        game_time: f64,
    ) -> (bool, bool) {
        if events.is_empty() {
            return (false, false);
        }
        let (rows, mode) = spell_rows();
        if rows.is_empty() {
            return (false, false);
        }
        let mut applied = last_chat_applied().lock().unwrap();
        let mut changed = false;
        let mut matched = false;
        let norm = |s: &str| -> String {
            s.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(|c| c.to_lowercase())
                .collect()
        };
        for ev in events {
            let ev_n = norm(&ev.champion);
            // Pick the best-matching enemy row whose spell matches; OCR may
            // truncate or heavily garble the name ("Lilli", "lhzco",
            // "iileamerdlllnzer" for Heimerdinger). Use edit distance for
            // close matches, otherwise a similarity score that must clearly
            // beat every other candidate.
            let mut scored: Vec<(&(String, String, u32), usize, f64)> = Vec::new();
            for row in rows.iter() {
                let (champ, spell, _) = row;
                if !spell.to_lowercase().contains(&ev.spell) {
                    continue;
                }
                let cn = norm(champ);
                let dist = if cn == ev_n
                    || (ev_n.len() >= 4 && cn.contains(&ev_n))
                    || (cn.len() >= 4
                        && ev_n.contains(&cn)
                        && ev_n.chars().count() <= cn.chars().count() + 3)
                {
                    0
                } else {
                    edit_distance(&cn, &ev_n)
                };
                let maxlen = cn.chars().count().max(ev_n.chars().count()).max(1);
                let score = 1.0 - dist as f64 / maxlen as f64;
                scored.push((row, dist, score));
            }
            scored.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
            let hit = scored.first().and_then(|(row, dist, score)| {
                let (champ, _, _) = row;
                let cn = norm(champ);
                let limit = if ev_n.len() >= 4 && cn.len() >= 4 { 3 } else { 2 };
                let close = *dist <= limit;
                let distinct = *score >= 0.42
                    && scored
                        .get(1)
                        .map(|(_, _, second)| *score - *second >= 0.15)
                        .unwrap_or(true);
                if close || distinct { Some(*row) } else { None }
            });
            let Some((champ, spell, level)) = hit else {
                continue;
            };
            matched = true;
            // Age the cooldown by the time already elapsed since the chat
            // timestamp (so "used Flash" at 09:20 = 5 min counted from 09:20).
            let base = ev
                .remaining
                .unwrap_or_else(|| spell_cooldown_secs(spell, &mode, *level));
            let elapsed = match stamp_secs(&ev.stamp) {
                Some(t) => (game_time - t).max(0.0),
                None => 0.0,
            };
            let left = base as f64 - elapsed;
            if left <= 0.5 {
                continue; // spell is already back up; nothing to count
            }
            let cd = (left.ceil() as u64).max(1);
            let key = (champ.clone(), spell.clone());
            let token = format!(
                "{}|{}",
                ev.stamp,
                ev.remaining
                    .map(|r| r.to_string())
                    .unwrap_or_else(|| "base".to_string())
            );
            if applied.get(&key).map(|t| t.as_str()) == Some(token.as_str()) {
                // Same line seen again: skip unless its timer already ended
                // (lines without a timestamp can't distinguish a second use).
                let still_running = spell_timers()
                    .lock()
                    .unwrap()
                    .get(&key)
                    .map(|(start, cd)| {
                        Instant::now().saturating_duration_since(*start).as_secs_f64()
                            < *cd as f64
                    })
                    .unwrap_or(false);
                if still_running {
                    continue;
                }
            }
            // Never let an older chat line (stale OCR from the log above)
            // override a newer event already applied for this button.
            if let (Some(prev), Some(cur)) = (applied.get(&key), stamp_secs(&ev.stamp)) {
                if let Some((ps, _)) = prev.split_once('|') {
                    if let Some(pv) = stamp_secs(ps) {
                        if cur + 0.5 < pv {
                            continue;
                        }
                    }
                }
            }
            applied.insert(key.clone(), token);
            spell_timers()
                .lock()
                .unwrap()
                .insert(key, (Instant::now(), cd));
            changed = true;
        }
        if changed {
            *SPELL_SIG.lock().unwrap() = String::new();
        }
        (matched, changed)
    }

    /// Base cooldowns from Data Dragon 16.24 (Summoner's Rift values).
    /// "Unleashed Teleport" scales with champion level (330 s at level 1
    /// down to 240 s at level 18, per patch 26.19).
    fn spell_cooldown_secs(spell: &str, game_mode: &str, level: u32) -> u64 {
        let n = spell.to_ascii_lowercase();
        let mode = game_mode.to_ascii_lowercase();
        if n.contains("smite") {
            return 15;
        }
        if n.contains("flash") {
            if mode.contains("cherry") {
                return 1; // Arena Flash has a ~0.25 s cooldown
            }
            return 300;
        }
        if n.contains("teleport") {
            if n.contains("unleashed") {
                let lv = level.clamp(1, 18) as f64;
                return (330.0 - (lv - 1.0) * (90.0 / 17.0)).round() as u64;
            }
            return 300;
        }
        if n.contains("ignite") || n.contains("barrier") || n.contains("surge") {
            return 180;
        }
        if n.contains("heal")
            || n.contains("exhaust")
            || n.contains("ghost")
            || n.contains("cleanse")
            || n.contains("clarity")
        {
            return 240;
        }
        if n.contains("mark") || n.contains("snowball") {
            return 80;
        }
        if n.contains("flee") {
            return 45;
        }
        if n.contains("poro recall") {
            return 10;
        }
        if n.contains("poro toss") {
            return 20;
        }
        240
    }

    /// Enemy (champion, spell, level) rows for the current game, capped at one
    /// button per enemy summoner spell.
    fn spell_rows() -> (Vec<(String, String, u32)>, String) {
        let stats = shared().lock().unwrap().stats.clone();
        match stats {
            Some(s) => (
                s.enemy_spells.iter().take(SPELL_MAX_ROWS).cloned().collect(),
                s.game_mode,
            ),
            None => (Vec::new(), String::new()),
        }
    }

    /// Per-row state: (champion, spell, level, remaining seconds if running).
    fn spell_row_state(
        rows: &[(String, String, u32)],
    ) -> Vec<(String, String, u32, Option<u64>)> {
        let now = Instant::now();
        let timers = spell_timers().lock().unwrap();
        rows.iter()
            .map(|(champ, spell, level)| {
                let left = timers
                    .get(&(champ.clone(), spell.clone()))
                    .map(|(start, cd)| {
                        *cd as f64 - now.saturating_duration_since(*start).as_secs_f64()
                    })
                    .filter(|v| *v > 0.0);
                (
                    champ.clone(),
                    spell.clone(),
                    *level,
                    left.map(|v| v.ceil() as u64),
                )
            })
            .collect()
    }

    /// Draw an RGBA icon flattened over the button colour (fully opaque) with
    /// SetDIBitsToDevice, so no layered window or alpha channel is involved.
    fn draw_icon(
        hdc: windows_sys::Win32::Graphics::Gdi::HDC,
        img: &[u8],
        x: i32,
        y: i32,
        size: i32,
        bg: (u32, u32, u32),
    ) {
        if size <= 0 {
            return;
        }
        unsafe {
            let n = icons::ICON_SIZE;
            let s = size as usize;
            let mut buf = vec![0u8; s * s * 4];
            for py in 0..s {
                let sy = (py * n / s).min(n - 1);
                for px in 0..s {
                    let sx = (px * n / s).min(n - 1);
                    let si = (sy * n + sx) * 4;
                    let a = img[si + 3] as u32;
                    let inv = 255 - a;
                    let r = (img[si] as u32 * a / 255 + bg.0 * inv / 255) as u8;
                    let g = (img[si + 1] as u32 * a / 255 + bg.1 * inv / 255) as u8;
                    let b = (img[si + 2] as u32 * a / 255 + bg.2 * inv / 255) as u8;
                    let di = (py * s + px) * 4;
                    buf[di] = b;
                    buf[di + 1] = g;
                    buf[di + 2] = r;
                    buf[di + 3] = 0;
                }
            }
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            SetDIBitsToDevice(
                hdc,
                x,
                y,
                size as u32,
                size as u32,
                0,
                0,
                0,
                size as u32,
                buf.as_ptr() as *const _,
                &bmi,
                DIB_RGB_COLORS as u32,
            );
        }
    }

    fn spell_paint(hwnd: HWND) {
        unsafe {
        let (rows, _mode) = spell_rows();
        let states = spell_row_state(&rows);
        let cfg = config().lock().unwrap().clone();
        let sc = *SPELL_SCALE.lock().unwrap();
        let ww = (SPELL_W as f32 * sc).round() as i32;
        let row_h = (SPELL_ROW_H as f32 * sc).round().max(12.0) as i32;
        let pad_y = (SPELL_PAD_Y as f32 * sc).round() as i32;
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        if hdc.is_null() {
            return;
        }
        let mut cr: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut cr);
        let bg = CreateSolidBrush(colorref(cfg.bg));
        FillRect(hdc, &cr, bg);
        DeleteObject(bg);
        SetBkMode(hdc, TRANSPARENT as i32);
        let fam = wide(&cfg.font_family);
        let font: HFONT = CreateFontW(
            -(15.0 * sc).round() as i32,
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            0,
            fam.as_ptr(),
        );
        let cd_font: HFONT = CreateFontW(
            -(22.0 * sc).round() as i32,
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            0,
            fam.as_ptr(),
        );
        let icon_sz = (SPELL_ICON * sc).round() as i32;
        let icon_x1 = (6.0 * sc) as i32;
        let icon_x2 = (58.0 * sc) as i32;
        let text_left = (108.0 * sc) as i32;
        let old_font = SelectObject(hdc, font as _);
        for (i, (champ, spell, _level, rem)) in states.iter().enumerate() {
            let top = pad_y + i as i32 * row_h;
            let mut btn = RECT {
                left: 2,
                top: top + 1,
                right: ww - 2,
                bottom: top + row_h - 1,
            };
            // Opaque, solid-colour buttons: slate when idle, amber while counting.
            let col: (u32, u32, u32) = if rem.is_some() {
                (196, 120, 32)
            } else {
                (44, 62, 88)
            };
            let br = CreateSolidBrush(col.0 | (col.1 << 8) | (col.2 << 16));
            FillRect(hdc, &btn, br);
            DeleteObject(br);
            let icon_y = top + 1 + ((row_h - 2 - icon_sz) / 2).max(0);
            let champ_img = icons::champ_icon(champ);
            let spell_img = icons::spell_icon(spell);
            if let Some(img) = &champ_img {
                draw_icon(hdc, img, icon_x1, icon_y, icon_sz, col);
            }
            if let Some(img) = &spell_img {
                draw_icon(hdc, img, icon_x2, icon_y, icon_sz, col);
            }
            // Icons carry the identity; text is only the countdown (or a plain
            // spell-name fallback until the icons have downloaded).
            let mut trc = RECT {
                left: text_left,
                top: top + 1,
                right: ww - (6.0 * sc) as i32,
                bottom: top + row_h - 1,
            };
            if let Some(s) = rem {
                SetTextColor(hdc, colorref(cfg.spell_fg));
                SelectObject(hdc, cd_font as _);
                let text = format!("{}:{:02}", s / 60, s % 60);
                let w = wide(&text);
                DrawTextW(
                    hdc,
                    w.as_ptr(),
                    (w.len() - 1) as i32,
                    &mut trc,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                SelectObject(hdc, font as _);
            } else if spell_img.is_none() {
                SetTextColor(hdc, colorref(cfg.spell_fg));
                let w = wide(spell);
                DrawTextW(
                    hdc,
                    w.as_ptr(),
                    (w.len() - 1) as i32,
                    &mut trc,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
        }
        SelectObject(hdc, old_font);
        DeleteObject(font);
        DeleteObject(cd_font);
        EndPaint(hwnd, &ps);
        }
    }

    /// Repaint only when a countdown, the row set or the loaded icons change.
    fn spell_refresh(hwnd: HWND) {
        if !SPELL_SHOWN.load(Ordering::Relaxed) {
            return;
        }
        let (rows, _mode) = spell_rows();
        let states = spell_row_state(&rows);
        let cfg = config().lock().unwrap().clone();
        let icons_bits: String = states
            .iter()
            .map(|(c, s, _, _)| {
                format!(
                    "{}{}",
                    if icons::champ_icon(c).is_some() { '1' } else { '0' },
                    if icons::spell_icon(s).is_some() { '1' } else { '0' }
                )
            })
            .collect();
        let sig = format!(
            "{:?}|{}|{},{},{}",
            states, icons_bits, cfg.bg[0], cfg.bg[1], cfg.bg[2]
        );
        let mut s = SPELL_SIG.lock().unwrap();
        if *s != sig {
            *s = sig;
            drop(s);
            unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
        }
    }

    /// Row index under a client y coordinate, if any.
    fn spell_row_at(y: i32, rows_len: usize) -> Option<usize> {
        let sc = *SPELL_SCALE.lock().unwrap();
        let row_h = (SPELL_ROW_H as f32 * sc).round().max(12.0) as i32;
        let pad_y = (SPELL_PAD_Y as f32 * sc).round() as i32;
        if y < pad_y || row_h <= 0 {
            return None;
        }
        let idx = ((y - pad_y) / row_h) as usize;
        if idx < rows_len { Some(idx) } else { None }
    }

    fn start_spell_timer(idx: usize) {
        let (rows, mode) = spell_rows();
        if let Some((champ, spell, level)) = rows.get(idx).cloned() {
            let cd = spell_cooldown_secs(&spell, &mode, level);
            spell_timers()
                .lock()
                .unwrap()
                .insert((champ, spell), (Instant::now(), cd));
            *SPELL_SIG.lock().unwrap() = String::new();
        }
    }

    fn cancel_spell_timer(idx: usize) {
        let (rows, _mode) = spell_rows();
        if let Some((champ, spell, _level)) = rows.get(idx).cloned() {
            let key = (champ, spell);
            spell_timers().lock().unwrap().remove(&key);
            last_chat_applied().lock().unwrap().remove(&key);
            *SPELL_SIG.lock().unwrap() = String::new();
        }
    }

    /// Seed the drag fractions from the current window position, and mark the
    /// cursor start so deltas can be accumulated.
    unsafe fn begin_move_drag(hwnd: HWND, pt: POINT) {
        let mut rc: RECT = std::mem::zeroed();
        GetWindowRect(hwnd, &mut rc);
        let mut pos = SPELL_POS.lock().unwrap();
        if pos.is_none() {
            if let Some((cx, cy, cw, ch)) = pixels::league_client_rect() {
                if cw > 0 && ch > 0 {
                    *pos = Some((
                        ((rc.left - cx) as f64 / cw as f64).clamp(0.0, 1.0),
                        ((rc.top - cy) as f64 / ch as f64).clamp(0.0, 1.0),
                    ));
                }
            }
        }
        drop(pos);
        *SPELL_DRAG_LAST.lock().unwrap() = (pt.x, pt.y);
        *SPELL_DRAG_MODE.lock().unwrap() = 1;
    }

    unsafe fn begin_resize_drag(hwnd: HWND, pt_y: i32) {
        let mut rc: RECT = std::mem::zeroed();
        GetWindowRect(hwnd, &mut rc);
        let cur_user = SPELL_DRAG_SCALE
            .lock()
            .unwrap()
            .unwrap_or(config().lock().unwrap().spell_scale);
        *SPELL_DRAG_RESIZE.lock().unwrap() = (pt_y, cur_user, rc.bottom - rc.top);
        *SPELL_DRAG_MODE.lock().unwrap() = 2;
    }

    unsafe fn end_drag(hwnd: HWND) {
        let mode = *SPELL_DRAG_MODE.lock().unwrap();
        *SPELL_DRAG_MODE.lock().unwrap() = 0;
        let _ = hwnd;
        ReleaseCapture();
        if mode == 1 {
            save_spell_pos();
        } else if mode == 2 {
            let ns = SPELL_DRAG_SCALE.lock().unwrap().take();
            if let Some(ns) = ns {
                let mut cfg = config().lock().unwrap().clone();
                cfg.spell_scale = ns.clamp(0.5, 2.0);
                *config().lock().unwrap() = cfg.clone();
                save_config(&cfg);
            }
        }
    }

    unsafe extern "system" fn spell_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            match msg {
                WM_MOUSEACTIVATE => 3, // MA_NOACTIVATE: never steal focus from the game
                WM_TIMER => {
                    spell_refresh(hwnd);
                    0
                }
                WM_PAINT => {
                    spell_paint(hwnd);
                    0
                }
                // Left button: press records the row; a click (no movement)
                // starts the timer on release, while moving more than a few
                // pixels turns the gesture into a drag (move, or resize when
                // started in the bottom-right corner handle).
                WM_LBUTTONDOWN => {
                    let mut pt = POINT { x: 0, y: 0 };
                    GetCursorPos(&mut pt);
                    let mut rc: RECT = std::mem::zeroed();
                    GetWindowRect(hwnd, &mut rc);
                    let sc = *SPELL_SCALE.lock().unwrap();
                    let handle = (24.0 * sc) as i32;
                    let corner = pt.x >= rc.right - handle && pt.y >= rc.bottom - handle;
                    if corner {
                        begin_resize_drag(hwnd, pt.y);
                        *SPELL_PENDING_ROW.lock().unwrap() = None;
                    } else {
                        let y = ((lparam >> 16) & 0xffff) as i32;
                        let rows_len = spell_rows().0.len();
                        *SPELL_PENDING_ROW.lock().unwrap() = spell_row_at(y, rows_len);
                        *SPELL_LSTART.lock().unwrap() = (pt.x, pt.y);
                        *SPELL_DRAG_LAST.lock().unwrap() = (pt.x, pt.y);
                        *SPELL_DRAG_MODE.lock().unwrap() = 0;
                    }
                    SPELL_LDOWN.store(true, Ordering::Relaxed);
                    SPELL_SUPPRESS_UP.store(false, Ordering::Relaxed);
                    SetCapture(hwnd);
                    0
                }
                // Double-click a button: turn its timer off (back to idle).
                WM_LBUTTONDBLCLK => {
                    let y = ((lparam >> 16) & 0xffff) as i32;
                    let rows_len = spell_rows().0.len();
                    if let Some(idx) = spell_row_at(y, rows_len) {
                        cancel_spell_timer(idx);
                        *SPELL_SIG.lock().unwrap() = String::new();
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                    SPELL_SUPPRESS_UP.store(true, Ordering::Relaxed);
                    0
                }
                WM_LBUTTONUP => {
                    SPELL_LDOWN.store(false, Ordering::Relaxed);
                    let mode = *SPELL_DRAG_MODE.lock().unwrap();
                    if mode != 0 {
                        end_drag(hwnd);
                    } else {
                        ReleaseCapture();
                        let pending = SPELL_PENDING_ROW.lock().unwrap().take();
                        if SPELL_SUPPRESS_UP.swap(false, Ordering::Relaxed) {
                            // second click of a double-click: already cancelled
                        } else if let Some(idx) = pending {
                            start_spell_timer(idx);
                            InvalidateRect(hwnd, std::ptr::null(), 0);
                        }
                    }
                    SPELL_SUPPRESS_UP.store(false, Ordering::Relaxed);
                    0
                }
                // Right-drag also moves/resizes (same modes, no click action).
                WM_RBUTTONDOWN => {
                    let mut pt = POINT { x: 0, y: 0 };
                    GetCursorPos(&mut pt);
                    let mut rc: RECT = std::mem::zeroed();
                    GetWindowRect(hwnd, &mut rc);
                    let sc = *SPELL_SCALE.lock().unwrap();
                    let handle = (24.0 * sc) as i32;
                    let corner = pt.x >= rc.right - handle && pt.y >= rc.bottom - handle;
                    if corner {
                        begin_resize_drag(hwnd, pt.y);
                    } else {
                        begin_move_drag(hwnd, pt);
                    }
                    SetCapture(hwnd);
                    0
                }
                WM_RBUTTONUP => {
                    if *SPELL_DRAG_MODE.lock().unwrap() != 0 {
                        end_drag(hwnd);
                    }
                    0
                }
                WM_MOUSEMOVE => {
                    let mode = *SPELL_DRAG_MODE.lock().unwrap();
                    if mode == 0 && !SPELL_LDOWN.load(Ordering::Relaxed) {
                        return DefWindowProcW(hwnd, msg, wparam, lparam);
                    }
                    let mut pt = POINT { x: 0, y: 0 };
                    GetCursorPos(&mut pt);
                    if mode == 0 {
                        // Left button held but not yet past the drag threshold.
                        let (sx, sy) = *SPELL_LSTART.lock().unwrap();
                        if (pt.x - sx).abs() > 6 || (pt.y - sy).abs() > 6 {
                            *SPELL_PENDING_ROW.lock().unwrap() = None;
                            begin_move_drag(hwnd, pt);
                        }
                    }
                    let mode = *SPELL_DRAG_MODE.lock().unwrap();
                    if mode == 1 {
                        let (lx, ly) = {
                            let mut last = SPELL_DRAG_LAST.lock().unwrap();
                            let old = *last;
                            *last = (pt.x, pt.y);
                            old
                        };
                        if let Some((cx, cy, cw, ch)) = pixels::league_client_rect() {
                            if cw > 0 && ch > 0 {
                                let mut pos = SPELL_POS.lock().unwrap();
                                if let Some((fx, fy)) = *pos {
                                    let nx =
                                        (fx + (pt.x - lx) as f64 / cw as f64).clamp(0.0, 1.0);
                                    let ny =
                                        (fy + (pt.y - ly) as f64 / ch as f64).clamp(0.0, 1.0);
                                    *pos = Some((nx, ny));
                                }
                            }
                        }
                        0
                    } else if mode == 2 {
                        let (sy, start_user, start_ht) = *SPELL_DRAG_RESIZE.lock().unwrap();
                        let dy = pt.y - sy;
                        let ratio = (start_ht + dy) as f32 / start_ht.max(1) as f32;
                        let ns = (start_user * ratio).clamp(0.5, 2.0);
                        *SPELL_DRAG_SCALE.lock().unwrap() = Some(ns);
                        0
                    } else {
                        DefWindowProcW(hwnd, msg, wparam, lparam)
                    }
                }
                WM_DESTROY => 0,
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }

    /// Show/hide/position the spell button window from the panel timer tick.
    fn sync_spell_window(active: bool) {
        unsafe {
        let h = SPELL_HWND.load(Ordering::SeqCst) as HWND;
        if h.is_null() {
            return;
        }
        let cfg_now = config().lock().unwrap().clone();
        let cfg_on = cfg_now.spell_timers;
        let (rows, _mode) = spell_rows();
        let on = active && cfg_on && !rows.is_empty();
        if !on {
            if SPELL_SHOWN.swap(false, Ordering::Relaxed) {
                ShowWindow(h, SW_HIDE);
                *SPELL_SIG.lock().unwrap() = String::new();
            }
            return;
        }
        // New game (clock moved backwards): drop all running timers.
        if let Some(s) = shared().lock().unwrap().stats.clone() {
            let mut last = SPELL_GAME_TIME.lock().unwrap();
            if *last >= 0.0 && s.game_time + 5.0 < *last {
                spell_timers().lock().unwrap().clear();
                last_chat_applied().lock().unwrap().clear();
            }
            *last = s.game_time;
        }
        let n = rows.len() as i32;
        let user_scale = SPELL_DRAG_SCALE
            .lock()
            .unwrap()
            .unwrap_or(cfg_now.spell_scale)
            .clamp(0.5, 2.0);
        let sc = dpi_scale(h) * user_scale;
        *SPELL_SCALE.lock().unwrap() = sc;
        let w = (SPELL_W as f32 * sc).round() as i32;
        let row_h = (SPELL_ROW_H as f32 * sc).round().max(12.0) as i32;
        let pad_y = (SPELL_PAD_Y as f32 * sc).round() as i32;
        let ht = pad_y * 2 + n * row_h;
        // Default: left edge of the game window, vertically centred. After a
        // drag: the stored fractions of the game client area.
        let (x, y) = match pixels::league_client_rect() {
            Some((cx, cy, cw, ch)) => match *SPELL_POS.lock().unwrap() {
                Some((fx, fy)) if cw > 0 && ch > 0 => (
                    cx + (fx * cw as f64).round() as i32,
                    cy + (fy * ch as f64).round() as i32,
                ),
                _ => (cx + (8.0 * sc) as i32, cy + ((ch - ht) / 2).max(0)),
            },
            None => ((8.0 * sc) as i32, 240),
        };
        // Mirror the panel opacity slider before showing: constant-alpha
        // layered window, so clicks still land on the buttons and no
        // per-pixel alpha is involved.
        {
            let op = cfg_now.spell_opacity;
            let mut last_op = SPELL_OPACITY.lock().unwrap();
            if *last_op != op {
                *last_op = op;
                SetLayeredWindowAttributes(h, 0, op, LWA_ALPHA);
            }
        }
        let mut rc: RECT = std::mem::zeroed();
        GetWindowRect(h, &mut rc);
        let moved = rc.left != x
            || rc.top != y
            || rc.right - rc.left != w
            || rc.bottom - rc.top != ht;
        if moved || !SPELL_SHOWN.load(Ordering::Relaxed) {
            SetWindowPos(
                h,
                HWND_TOPMOST,
                x,
                y,
                w,
                ht,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            SPELL_SHOWN.store(true, Ordering::Relaxed);
            *SPELL_SIG.lock().unwrap() = String::new();
        }
        }
    }

    pub fn run(demo: bool) {
        {
            let mut guard = shared().lock().unwrap();
            guard.demo = demo;
        }
        *config().lock().unwrap() = load_config();
        if !demo {
            // Background update check once per launch (skipped while in a game).
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(45));
                if !pixels::league_hwnd().is_null() {
                    return; // don't interrupt a running game
                }
                if let Ok((tag, _url)) = fetch_latest_release() {
                    if update_available(&tag) {
                        log_line(&format!("update available: {tag}"));
                        interactive_update_check();
                    }
                }
            });
        }
        if !demo {
            let shared_for_thread = Arc::clone(shared());
            std::thread::spawn(move || {
                // Never compete with the game for CPU.
                #[cfg(windows)]
                unsafe {
                    windows_sys::Win32::System::Threading::SetThreadPriority(
                        windows_sys::Win32::System::Threading::GetCurrentThread(),
                        windows_sys::Win32::System::Threading::THREAD_PRIORITY_IDLE,
                    );
                }
                let client = build_client();
                data::init_item_costs(&client);
                let mut tick: u32 = 0;
                let mut tracker = minimap::Tracker::new();
                let mut last_ocr = Instant::now() - Duration::from_secs(10);
                let mut last_ocr_sig: u64 = 0;
                let mut ocr_retries: u32 = 0;
                let mut last_ocr_dbg = Instant::now() - Duration::from_secs(60);
                loop {
                    if tick % 50 == 0 {
                        enforce_borderless();
                    }
                    tick = tick.wrapping_add(1);
                    let result = fetch_live(&client).map(|mut s| {
                        apply_pixel_cs(&mut s);
                        s
                    });
                    match result {
                        Ok(stats) => {
                            // Download/cache Data Dragon icons for the spell
                            // buttons when the enemy roster changes.
                            icons::ensure(&client, &stats.enemy_spells);
                            // Chat OCR every ~2 s: read the bottom-left chat
                            // log and auto-start timers from spell lines.
                            let chat_ocr_on = config().lock().unwrap().chat_ocr;
                            if chat_ocr_on && last_ocr.elapsed() >= Duration::from_millis(1900) {
                                last_ocr = Instant::now();
                                if let Some((cx, cy, cw, ch)) = pixels::league_client_rect() {
                                    // Chat column only (skip HUD numbers to
                                    // the right and the strip above).
                                    // Chat column only (exclude HUD/overworld to
                                    // the right), but the full height chat lines
                                    // can occupy.
                                    let rx = cx;
                                    let ry = cy + (0.62 * ch as f64) as i32;
                                    let rw = (0.21 * cw as f64) as i32;
                                    let rh = (0.35 * ch as f64) as i32;
                                    if rw > 40 && rh > 40 {
                                        if let Some(crop) = pixels::grab_region(rx, ry, rw, rh) {
                                            // Only run OCR when the chat band
                                            // actually changed (cheap sampled
                                            // hash): zero OCR cost while chat
                                            // is static, so no in-game hitching.
                                            let sig = {
                                                let mut h: u64 = 1469598103934665603;
                                                let b = &crop.bgra;
                                                let mut i = 0usize;
                                                while i < b.len() {
                                                    h ^= b[i] as u64;
                                                    h = h.wrapping_mul(1099511628211);
                                                    i += 16;
                                                }
                                                h
                                            };
                                            // After a change, retry twice even if
                                            // the band looks static again: a new
                                            // chat line may still be fading in on
                                            // the first read.
                                            let changed_band = sig != last_ocr_sig;
                                            if changed_band {
                                                last_ocr_sig = sig;
                                                ocr_retries = 2;
                                            } else if ocr_retries > 0 {
                                                ocr_retries -= 1;
                                            }
                                            if changed_band || ocr_retries > 0 {
                                                let cw_i = crop.width as i32;
                                                let ch_i = crop.height as i32;
                                                let lines =
                                                    chat_ocr::ocr_bgra(cw_i, ch_i, &crop.bgra);
                                                // Low-rate diagnostic: what OCR saw.
                                                if last_ocr_dbg.elapsed()
                                                    >= Duration::from_secs(8)
                                                {
                                                    last_ocr_dbg = Instant::now();
                                                    let sample: Vec<String> = lines
                                                        .iter()
                                                        .take(8)
                                                        .map(|l| l.chars().take(40).collect())
                                                        .collect();
                                                    log_line(&format!(
                                                        "chat OCR scan: {sample:?}"
                                                    ));
                                                }
                                                let events =
                                                    chat_ocr::parse_spell_lines(&lines);
                                                let (matched, changed) =
                                                    apply_chat_events(&events, stats.game_time);
                                                if changed {
                                                    log_line(&format!(
                                                        "chat spell events: {events:?}"
                                                    ));
                                                }
                                                // Spell word seen but no roster
                                                // row matched (dim or garbled
                                                // champion name): retry with
                                                // the autocontrast pass. Only
                                                // on the fresh band read, not on
                                                // the retry ticks — repeated
                                                // multi-pass OCR hiccups the game.
                                                if changed_band
                                                    && !matched
                                                    && lines
                                                        .iter()
                                                        .any(|l| chat_ocr::mentions_spell(l))
                                                {
                                                    let lines2 = chat_ocr::ocr_bgra_mode(
                                                        cw_i,
                                                        ch_i,
                                                        &crop.bgra,
                                                        1,
                                                    );
                                                    let events2 =
                                                        chat_ocr::parse_spell_lines(&lines2);
                                                    let (m2, changed2) = apply_chat_events(
                                                        &events2,
                                                        stats.game_time,
                                                    );
                                                    if changed2 {
                                                        log_line(&format!(
                                                            "chat spell events (pass2): {events2:?}"
                                                        ));
                                                    }
                                                    // Still nothing: try the
                                                    // near-white mask pass for
                                                    // bright-background frames.
                                                    if !m2
                                                        && lines2
                                                            .iter()
                                                            .chain(lines.iter())
                                                            .any(|l| {
                                                                chat_ocr::mentions_spell(l)
                                                            })
                                                    {
                                                        let lines3 =
                                                            chat_ocr::ocr_bgra_mode(
                                                                cw_i,
                                                                ch_i,
                                                                &crop.bgra,
                                                                2,
                                                            );
                                                        let events3 = chat_ocr::parse_spell_lines(
                                                            &lines3,
                                                        );
                                                        let (_m3, changed3) =
                                                            apply_chat_events(
                                                                &events3,
                                                                stats.game_time,
                                                            );
                                                        if changed3 {
                                                            log_line(&format!(
                                                                "chat spell events (pass3): {events3:?}"
                                                            ));
                                                        } else if !_m3 {
                                                            // Final fallback: raw frame, no mask.
                                                            let lines4 =
                                                                chat_ocr::ocr_bgra_mode(
                                                                    cw_i,
                                                                    ch_i,
                                                                    &crop.bgra,
                                                                    3,
                                                                );
                                                            let events4 =
                                                                chat_ocr::parse_spell_lines(
                                                                    &lines4,
                                                                );
                                                            let (_m4, changed4) =
                                                                apply_chat_events(
                                                                    &events4,
                                                                    stats.game_time,
                                                                );
                                                            if changed4 {
                                                                log_line(&format!(
                                                                    "chat spell events (raw): {events4:?}"
                                                                ));
                                                            }
                                                            // Warm-colour mask: red
                                                            // champion names + orange
                                                            // spell names on chat pings.
                                                            let mut lines5: Vec<String> =
                                                                Vec::new();
                                                            if !_m4 {
                                                                lines5 =
                                                                    chat_ocr::ocr_bgra_mode(
                                                                        cw_i,
                                                                        ch_i,
                                                                        &crop.bgra,
                                                                        4,
                                                                    );
                                                                let events5 =
                                                                    chat_ocr::parse_spell_lines(
                                                                        &lines5,
                                                                    );
                                                                let (_m5, changed5) =
                                                                    apply_chat_events(
                                                                        &events5,
                                                                        stats.game_time,
                                                                    );
                                                                if changed5 {
                                                                    log_line(&format!(
                                                                        "chat spell events (warm): {events5:?}"
                                                                    ));
                                                                } else if changed_band {
                                                                    let mut seen: Vec<String> =
                                                                        Vec::new();
                                                                    for l in lines
                                                                        .iter()
                                                                        .chain(lines2.iter())
                                                                        .chain(lines3.iter())
                                                                        .chain(lines4.iter())
                                                                        .chain(lines5.iter())
                                                                    {
                                                                        if chat_ocr
                                                                            ::mentions_spell(
                                                                                l,
                                                                            )
                                                                        {
                                                                            seen.push(
                                                                                l.clone(),
                                                                            );
                                                                        }
                                                                    }
                                                                    log_line(&format!(
                                                                        "chat spell OCR unmatched: {seen:?}"
                                                                    ));
                                                                }
                                                            } else if changed_band {
                                                                let mut seen: Vec<String> =
                                                                    Vec::new();
                                                                for l in lines
                                                                    .iter()
                                                                    .chain(lines2.iter())
                                                                    .chain(lines3.iter())
                                                                    .chain(lines4.iter())
                                                                {
                                                                    if chat_ocr
                                                                        ::mentions_spell(l)
                                                                    {
                                                                        seen.push(l.clone());
                                                                    }
                                                                }
                                                                log_line(&format!(
                                                                    "chat spell OCR unmatched: {seen:?}"
                                                                ));
                                                            }
                                                        } else if changed_band {
                                                            let mut seen: Vec<String> =
                                                                Vec::new();
                                                            for l in lines
                                                                .iter()
                                                                .chain(lines2.iter())
                                                                .chain(lines3.iter())
                                                            {
                                                                if chat_ocr::mentions_spell(l) {
                                                                    seen.push(l.clone());
                                                                }
                                                            }
                                                            log_line(&format!(
                                                                "chat spell OCR unmatched: {seen:?}"
                                                            ));
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            // Minimap matching is the heavy part: run it ~2x/s
                            // instead of 5x/s to keep CPU tiny.
                            let ghosts_on = std::env::var_os("LLH_NO_MINIMAP").is_none()
                                && config().lock().unwrap().ghosts;
                            if tick % 2 == 0 && ghosts_on {
                                let (mrect, ghosts) = minimap::update(
                                    &client,
                                    &mut tracker,
                                    &stats.enemies,
                                    &stats.dead_enemies,
                                    Instant::now(),
                                );
                                let mut guard = shared_for_thread.lock().unwrap();
                                guard.map_rect = mrect.map(|r| (r.x, r.y, r.w, r.h));
                                guard.ghosts = ghosts;
                                guard.stats = Some(stats);
                                guard.error = None;
                            } else if !ghosts_on {
                                let mut guard = shared_for_thread.lock().unwrap();
                                guard.ghosts.clear();
                                guard.map_rect = None;
                                guard.stats = Some(stats);
                                guard.error = None;
                            } else {
                                let mut guard = shared_for_thread.lock().unwrap();
                                guard.stats = Some(stats);
                                guard.error = None;
                            }
                        }
                        Err(error) => {
                            let mut guard = shared_for_thread.lock().unwrap();
                            guard.stats = None;
                            guard.error = Some(error);
                            guard.ghosts.clear();
                            guard.map_rect = None;
                        }
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            });
        }

        unsafe {
            let hinstance = GetModuleHandleW(std::ptr::null());
            let class_name = wide("LightLolHelperOverlay");
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: LoadIconW(hinstance, 1 as *const u16),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);

            let title = wide("lightlolhelper");
            load_pos();
            load_spell_pos();
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                40,
                40,
                330,
                84,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                eprintln!("failed to create overlay window");
                std::process::exit(1);
            }
            HWND_STORE.store(hwnd as isize, Ordering::SeqCst);
            let _ = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, GetWindowLongPtrW(hwnd, GWL_EXSTYLE));
            if demo {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            } else {
                ShowWindow(hwnd, SW_HIDE);
            }
            SetTimer(hwnd, 1, 100, None);
            // Settings app lives for as long as the overlay does (and is
            // recreated on every launch; stale windows from earlier runs closed).
            if !demo {
                close_settings_windows();
                unsafe { spawn_settings_child() };
            }

            // Second window: click-through ghost markers pinned over the minimap.
            {
            let ghost_class = wide("LightLolHelperMapGhosts");
            let gw = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(ghost_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: std::ptr::null_mut(),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: ghost_class.as_ptr(),
            };
            RegisterClassW(&gw);
            let ghost_title = wide("lightlolhelper-map");
            let ghost_hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                ghost_class.as_ptr(),
                ghost_title.as_ptr(),
                WS_POPUP,
                0,
                0,
                100,
                100,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            );
            // Big ghost window is unused now; create a pool of 5 small
            // per-ghost layered windows instead (much lighter for DWM).
            let mut slots = Vec::new();
            for _ in 0..5 {
                let slot = CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    ghost_class.as_ptr(),
                    ghost_title.as_ptr(),
                    WS_POPUP,
                    0,
                    0,
                    100,
                    56,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    hinstance,
                    std::ptr::null(),
                );
                if !slot.is_null() {
                    slots.push(slot as isize);
                }
            }
            *GHOST_SLOTS.lock().unwrap() = slots;
            let _ = ghost_hwnd;
            }

            // Opaque summoner spell cooldown buttons (clickable, no activation).
            {
                let sp_class = wide("LightLolHelperSpellTimers");
                let sw = WNDCLASSW {
                    style: 0x0008, // CS_DBLCLKS: needed for WM_LBUTTONDBLCLK
                    lpfnWndProc: Some(spell_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinstance,
                    hIcon: std::ptr::null_mut(),
                    hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                    hbrBackground: std::ptr::null_mut(),
                    lpszMenuName: std::ptr::null(),
                    lpszClassName: sp_class.as_ptr(),
                };
                RegisterClassW(&sw);
                let sp_title = wide("lightlolhelper-spells");
                let sp_hwnd = CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    sp_class.as_ptr(),
                    sp_title.as_ptr(),
                    WS_POPUP,
                    0,
                    0,
                    SPELL_W,
                    SPELL_PAD_Y * 2 + SPELL_ROW_H * 5,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    hinstance,
                    std::ptr::null(),
                );
                if !sp_hwnd.is_null() {
                    SPELL_HWND.store(sp_hwnd as isize, Ordering::SeqCst);
                    SetTimer(sp_hwnd, 2, 250, None);
                }
            }

            // Permanent taskbar button: tiny visible owner window titled
            // "LOL Helper" with the app icon (off-screen, never painted).
            {
                let tb_class = wide("LOLHelperTaskbar");
                let tw = WNDCLASSW {
                    style: 0,
                    lpfnWndProc: Some(taskbar_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinstance,
                    hIcon: LoadIconW(hinstance, 1 as *const u16),
                    hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                    hbrBackground: std::ptr::null_mut(),
                    lpszMenuName: std::ptr::null(),
                    lpszClassName: tb_class.as_ptr(),
                };
                RegisterClassW(&tw);
                let tb_title = wide("LOL Helper");
                let tb_hwnd = CreateWindowExW(
                    WS_EX_APPWINDOW,
                    tb_class.as_ptr(),
                    tb_title.as_ptr(),
                    WS_POPUP,
                    -32000,
                    -32000,
                    1,
                    1,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    hinstance,
                    std::ptr::null(),
                );
                if !tb_hwnd.is_null() {
                    let big = LoadImageW(
                        hinstance,
                        1 as *const u16,
                        IMAGE_ICON,
                        0,
                        0,
                        LR_DEFAULTCOLOR,
                    );
                    let small = LoadImageW(
                        hinstance,
                        1 as *const u16,
                        IMAGE_ICON,
                        16,
                        16,
                        LR_DEFAULTCOLOR,
                    );
                    SendMessageW(tb_hwnd, WM_SETICON, 1, big as isize);
                    SendMessageW(tb_hwnd, WM_SETICON, 0, small as isize);
                    ShowWindow(tb_hwnd, SW_SHOWNOACTIVATE);
                }
            }

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            KillTimer(hwnd, 1);
            // Releasing the job object kills the settings app with us.
            let job = {
                let mut j = SETTINGS_JOB.lock().unwrap();
                std::mem::replace(&mut *j, 0)
            };
            if job != 0 {
                unsafe { windows_sys::Win32::Foundation::CloseHandle(job as _) };
            }
            let _ = &mut msg;
        }
    }
}

// ---------------------------------------------------------------------------
// Update checker: queries the GitHub releases API and can download + launch
// the latest setup exe (which reinstalls over this version).
// ---------------------------------------------------------------------------
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const GITHUB_REPO: &str = "2-TOUCH/lightlolhelper";

fn parse_version(s: &str) -> (u32, u32, u32) {
    let t = s.trim().trim_start_matches(['v', 'V']);
    let nums: Vec<u32> = t
        .split('.')
        .map(|p| {
            p.chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<u32>()
                .unwrap_or(0)
        })
        .collect();
    (
        nums.first().copied().unwrap_or(0),
        nums.get(1).copied().unwrap_or(0),
        nums.get(2).copied().unwrap_or(0),
    )
}

fn update_client(timeout_secs: u64) -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .user_agent(format!("LightLoLHelper/{APP_VERSION}"))
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .expect("failed to build update client")
}

/// Returns (latest version, setup exe download url).
fn fetch_latest_release() -> Result<(String, String), String> {
    let client = update_client(8);
    let mut req = client.get(format!(
        "https://api.github.com/repos/{GITHUB_REPO}/releases/latest"
    ));
    if let Ok(tok) = std::env::var("GITHUB_TOKEN").or_else(|_| std::env::var("GH_TOKEN")) {
        if !tok.trim().is_empty() {
            req = req.header("Authorization", format!("Bearer {}", tok.trim()));
        }
    }
    let resp = req.send().map_err(|e| format!("network error: {e}"))?;
    if resp.status() == 404 {
        return Err("release not found (is the GitHub repository private?)".to_string());
    }
    if !resp.status().is_success() {
        return Err(format!("GitHub returned {}", resp.status()));
    }
    let json: serde_json::Value = resp.json().map_err(|e| format!("bad JSON: {e}"))?;
    let tag = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if tag.is_empty() {
        return Err("no tag_name in release".to_string());
    }
    let url = json
        .get("assets")
        .and_then(|a| a.as_array())
        .and_then(|arr| {
            arr.iter().find_map(|asset| {
                let name = asset.get("name").and_then(|n| n.as_str()).unwrap_or("");
                if name.starts_with("LightLoLHelper-Setup-") && name.ends_with(".exe") {
                    asset
                        .get("browser_download_url")
                        .and_then(|u| u.as_str())
                        .map(|s| s.to_string())
                } else {
                    None
                }
            })
        })
        .ok_or_else(|| "no setup exe attached to the latest release".to_string())?;
    Ok((tag, url))
}

fn update_available(latest_tag: &str) -> bool {
    parse_version(latest_tag) > parse_version(APP_VERSION)
}

fn download_and_launch_setup(url: &str) -> Result<(), String> {
    let client = update_client(180);
    let mut req = client.get(url);
    if let Ok(tok) = std::env::var("GITHUB_TOKEN").or_else(|_| std::env::var("GH_TOKEN")) {
        if !tok.trim().is_empty() {
            req = req.header("Authorization", format!("Bearer {}", tok.trim()));
        }
    }
    let bytes = req
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.bytes())
        .map_err(|e| format!("download failed: {e}"))?;
    if bytes.len() < 1_000_000 {
        return Err("downloaded file looks wrong (too small)".to_string());
    }
    let path = std::env::temp_dir().join("LightLoLHelper-Setup-update.exe");
    std::fs::write(&path, &bytes).map_err(|e| format!("cannot write installer: {e}"))?;
    // Launch elevated (the setup requires admin); it will stop us and install.
    let ps = format!(
        "Start-Process -Verb RunAs -FilePath '{}'",
        path.display().to_string().replace('\'', "''")
    );
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps])
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| format!("cannot launch installer: {e}"))?;
    }
    #[cfg(not(windows))]
    let _ = ps;
    Ok(())
}

#[cfg(windows)]
fn msg_box(text: &str, caption: &str, flags: u32) -> i32 {
    let t: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let c: Vec<u16> = caption.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
            std::ptr::null_mut(),
            t.as_ptr(),
            c.as_ptr(),
            flags,
        )
    }
}

#[cfg(not(windows))]
fn msg_box(text: &str, _caption: &str, _flags: u32) -> i32 {
    println!("{text}");
    0
}

/// Interactive update check used by `--update` (from the settings button) and
/// the background auto-check. MB_YESNO=4, MB_OK=0, IDYES=6.
fn interactive_update_check() {
    match fetch_latest_release() {
        Ok((tag, url)) => {
            if update_available(&tag) {
                let r = msg_box(
                    &format!(
                        "LOL Helper {tag} is available (you have v{APP_VERSION}).\n\nDownload and install it now?",
                    ),
                    "LOL Helper Update",
                    0x24, // MB_YESNO | MB_ICONQUESTION
                );
                if r == 6 {
                    match download_and_launch_setup(&url) {
                        Ok(()) => {
                            log_line(&format!("update to {tag} launched"));
                            std::process::exit(0);
                        }
                        Err(e) => {
                            msg_box(
                                &format!("Update failed: {e}"),
                                "LOL Helper Update",
                                0x10,
                            );
                        }
                    }
                }
            } else {
                msg_box(
                    &format!("You are on the latest version (v{APP_VERSION})."),
                    "LOL Helper Update",
                    0x40,
                );
            }
        }
        Err(e) => {
            msg_box(
                &format!("Could not check for updates: {e}"),
                "LOL Helper Update",
                0x30,
            );
        }
    }
}

fn write_ppm(path: &str, crop: &pixels::Crop) {
    let mut ppm = format!("P6\n{} {}\n255\n", crop.width, crop.height).into_bytes();
    for i in 0..crop.width * crop.height {
        ppm.push(crop.bgra[i * 4 + 2]);
        ppm.push(crop.bgra[i * 4 + 1]);
        ppm.push(crop.bgra[i * 4]);
    }
    let _ = std::fs::write(path, ppm);
}

fn test_cs_mode() {
    // Calibration helper: only acts when the game window is in front, prints
    // what the pixel reader sees, and saves frames as PPM for inspection.
    use std::io::Write;
    let mut n = 0u32;
    loop {
        let title = pixels::foreground_title();
        if title.to_lowercase().contains("league of legends") {
            let crop = pixels::grab_cs_region();
            let cs = crop.as_ref().and_then(pixels::read_cs);
            println!("GAME fg='{title}' pixelCS={cs:?}");
            let _ = std::io::stdout().flush();
            if let Some(crop) = crop {
                write_ppm("tests/game-crop.ppm", &crop);
                println!("  crop {}x{} saved", crop.width, crop.height);
                let _ = std::io::stdout().flush();
            }
            if n % 8 == 0 {
                if let Some(full) = pixels::grab_screen() {
                    write_ppm("tests/game-full.ppm", &full);
                    println!("  full {}x{} saved", full.width, full.height);
                    let _ = std::io::stdout().flush();
                }
            }
            n += 1;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

fn main() {
    // Match GDI screen grabs and Win32 window coordinates: physical pixels.
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
        // Same explicit AppUserModelID as the settings window (settings.ps1):
        // Windows then groups the overlay's taskbar button and the settings
        // window under one app entry.
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn SetCurrentProcessExplicitAppUserModelID(app_id: *const u16) -> i32;
        }
        let app_id: Vec<u16> = "LightLoLHelper\0".encode_utf16().collect();
        let _ = SetCurrentProcessExplicitAppUserModelID(app_id.as_ptr());
    }
    let args: Vec<String> = std::env::args().collect();
    let demo = args.iter().any(|a| a == "--demo");
    if args.iter().any(|a| a == "--ghost-demo") {
        // Test harness: show one fake 32%-alpha ring slot + map rect.
        let mut icon = vec![0u8; minimap::ICON_DRAW * minimap::ICON_DRAW * 4];
        let n = minimap::ICON_DRAW;
        for y in 0..n {
            for x in 0..n {
                let dx = x as f32 - n as f32 / 2.0;
                let dy = y as f32 - n as f32 / 2.0;
                if dx * dx + dy * dy < (n as f32 * 0.45).powi(2) {
                    let i = (y * n + x) * 4;
                    icon[i] = 60;      // B premultiplied
                    icon[i + 1] = 200; // G
                    icon[i + 2] = 255; // R
                    icon[i + 3] = 82;  // A (~32%)
                }
            }
        }
        let mut g = shared().lock().unwrap();
        g.demo = true;
        g.ghosts = vec![minimap::GhostView {
            name: "Test".into(),
            letter: "T".into(),
            x: 0.5,
            y: 0.5,
            age_s: 10,
            visible: false,
            icon: Some(Arc::new(icon)),
        }];
        g.map_rect = Some((200, 200, 611, 611));
        drop(g);
        #[cfg(windows)]
        overlay::run(true);
        return;
    }
    if args.iter().any(|a| a == "--check-update") {
        let (code, msg) = match fetch_latest_release() {
            Ok((tag, url)) => {
                if update_available(&tag) {
                    (2, format!("update available: {tag} ({url})"))
                } else {
                    (0, format!("up to date (v{APP_VERSION})"))
                }
            }
            Err(e) => (1, format!("error: {e}")),
        };
        log_line(&format!("check-update: {msg}"));
        let _ = std::fs::write(
            std::env::temp_dir().join("lolhelper-update-check.txt"),
            &msg,
        );
        std::process::exit(code);
    }
    if args.iter().any(|a| a == "--update") {
        interactive_update_check();
        return;
    }
    if args.iter().any(|a| a == "--settings") {
        if let Some(script) = settings_script_path() {
            let _ = std::process::Command::new("powershell")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                .arg(script)
                .spawn();
        } else {
            log_line("settings.ps1 not found");
        }
        return;
    }
    if args.iter().any(|a| a == "--ocr-test") {
        // --ocr-test <png> : run the chat OCR + spell-line parser on an image.
        let i = args.iter().position(|a| a == "--ocr-test").unwrap();
        let file = args[i + 1].clone();
        match image::open(&file) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let mut bgra = rgba.into_raw();
                for px in bgra.chunks_exact_mut(4) {
                    px.swap(0, 2);
                }
                let lines = chat_ocr::ocr_bgra(w as i32, h as i32, &bgra);
                for l in &lines {
                    println!("{l}");
                }
                println!("events: {:?}", chat_ocr::parse_spell_lines(&lines));
                let lines2 = chat_ocr::ocr_bgra_mode(w as i32, h as i32, &bgra, 1);
                println!("--- pass2 (autocontrast) ---");
                for l in &lines2 {
                    println!("{l}");
                }
                println!("events2: {:?}", chat_ocr::parse_spell_lines(&lines2));
                let lines4 = chat_ocr::ocr_bgra_mode(w as i32, h as i32, &bgra, 4);
                println!("--- warm mask ---");
                for l in &lines4 {
                    println!("{l}");
                }
                println!("events4: {:?}", chat_ocr::parse_spell_lines(&lines4));
            }
            Err(e) => println!("open failed: {e}"),
        }
        return;
    }
    if args.iter().any(|a| a == "--read-crop") {
        // --read-crop <raw BGRA file> <width> <height>
        let i = args.iter().position(|a| a == "--read-crop").unwrap();
        let file = args[i + 1].clone();
        let w: usize = args[i + 2].parse().unwrap();
        let h: usize = args[i + 3].parse().unwrap();
        let bgra = std::fs::read(file).unwrap();
        let crop = pixels::Crop { width: w, height: h, bgra };
        println!("{:?}", pixels::read_cs(&crop));
        return;
    } else if args.iter().any(|a| a == "--test-cs") {
        test_cs_mode();
    } else if args.iter().any(|a| a == "--console") {
        console_mode(demo);
    } else {
        #[cfg(windows)]
        {
            // Single instance: a second launch would stack two overlays.
            unsafe {
                let name: Vec<u16> = "Local\\LightLoLHelperOverlay\0".encode_utf16().collect();
                let _h = windows_sys::Win32::System::Threading::CreateMutexW(
                    std::ptr::null(),
                    1,
                    name.as_ptr(),
                );
                if windows_sys::Win32::Foundation::GetLastError() == 183 {
                    log_line("another instance is already running; exiting");
                    std::process::exit(0);
                }
            }
            log_line("lightlolhelper starting");
        }
        #[cfg(windows)]
        overlay::run(demo);
        #[cfg(not(windows))]
        {
            eprintln!("overlay is Windows-only; use --console");
            std::process::exit(1);
        }
    }
}
