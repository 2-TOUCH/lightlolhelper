#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// lightlolhelper â€” a very lightweight CS & gold overlay for League of Legends.
//
//   lightlolhelper.exe            always-on-top click-through overlay (Win32 GDI)
//   lightlolhelper.exe --demo     overlay with fake data (to check the UI)
//   lightlolhelper.exe --console  plain console line every second
//
// Reads only Riot's official Live Client Data API on https://127.0.0.1:2999.

mod data;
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
    }
}

/// Override the API's floored creep score with the exact HUD value when
/// the pixel reader can see the game.
pub fn apply_pixel_cs(stats: &mut LiveStats) {
    // Only when a League game window exists (don't read random desktop pixels).
    if pixels::league_hwnd().is_null() {
        return;
    }
    if let Some(crop) = pixels::grab_cs_region() {
        if let Some(cs) = pixels::read_cs(&crop) {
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
        TRANSPARENT, TextOutW,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::Foundation::{POINT, SIZE};
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
    use windows_sys::Win32::UI::WindowsAndMessaging::LoadIconW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        LoadCursorW, SetCursor, IDC_ARROW, IDC_SIZENWSE, WM_SETCURSOR,
    };
    use windows_sys::Win32::Graphics::Gdi::{DrawTextW, DT_CENTER, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetForegroundWindow,
        GetMessageW, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, IsIconic, IsWindowVisible,
        KillTimer, LWA_ALPHA, MSG, PostQuitMessage, RegisterClassW, SWP_NOACTIVATE, SWP_NOSIZE,
        SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos,
        ULW_ALPHA, UpdateLayeredWindow,
        ShowWindow, TranslateMessage, WM_DESTROY, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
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
                                let x = cx + (px * cw as f64).round() as i32;
                                let y = cy + (py * ch as f64).round() as i32;
                                let cfg_now = config().lock().unwrap().clone();
                                let s = dpi_scale(hwnd) * cfg_now.font_scale;
                                let lines_now = build_lines(&shared().lock().unwrap(), &cfg_now);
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
                SourceConstantAlpha: 255,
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
        let slots = GHOST_SLOTS.lock().unwrap().clone();
        let mut keys = SLOT_KEYS.lock().unwrap();
        if keys.len() != slots.len() {
            keys.resize(slots.len(), String::new());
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
                    // Age is quantised to 5 s buckets so each ghost only
                    // re-uploads about once every five seconds.
                    let age = (g.age_s / 5) * 5;
                    let key = format!("{rx},{ry},{rw},{rh},{:.4},{:.4},{age}", g.x, g.y);
                    if keys[i] != key {
                        keys[i] = key;
                        let size = minimap::ICON_DRAW as f32;
                        let x = rx + (g.x * rw as f32 - size / 2.0) as i32;
                        let y = ry + (g.y * rh as f32 - size / 2.0) as i32;
                        if let Some(icon) = &g.icon {
                            unsafe {
                                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                                let shown_age = if age == 0 { g.age_s } else { age };
                                slot_present(hwnd, x, y, shown_age, icon);
                            }
                        }
                    }
                }
                _ => {
                    if !keys[i].is_empty() {
                        keys[i].clear();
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
