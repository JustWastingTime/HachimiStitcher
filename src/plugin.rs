//! Hachimi plugin entry point, menu UI and capture state machine (Windows).
//!
//! Uses these Hachimi APIs: log, menu section + basic widgets, notifications,
//! data path and the present callback, plus read-only il2cpp lookups for the
//! effective skill points header (see `game.rs`). No interceptor hooks and
//! no writes to game memory.

use std::ffi::{c_char, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyNameTextW, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_MOUSE, MAPVK_VK_TO_VSC,
    MOUSEEVENTF_WHEEL, MOUSEINPUT, VIRTUAL_KEY, VK_ESCAPE, VK_RIGHT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetCursorPos, GetForegroundWindow, PostMessageW, SetCursorPos, WM_KEYDOWN, WM_KEYUP,
};

use crate::capture::{game_window, Grabber};
use crate::session::Session;

// ---------------------------------------------------------------- Hachimi API

type GetApiFn = extern "C" fn(name: *const c_char) -> *mut c_void;
type UiFn = unsafe extern "C" fn(ui: *mut c_void, text: *const c_char) -> bool;
type MenuSectionCb = extern "C" fn(ui: *mut c_void, userdata: *mut c_void);
type UiCb = extern "C" fn(ui: *mut c_void, userdata: *mut c_void);
type PresentCb = unsafe extern "C" fn(swapchain: *mut c_void, userdata: *mut c_void);

#[repr(i32)]
pub enum InitResult {
    Error = 0,
    Ok = 1,
}

struct Api {
    log: unsafe extern "C" fn(level: i32, target: *const c_char, message: *const c_char),
    register_menu_section: unsafe extern "C" fn(cb: Option<MenuSectionCb>, userdata: *mut c_void) -> bool,
    show_notification: unsafe extern "C" fn(message: *const c_char) -> bool,
    register_present: unsafe extern "C" fn(cb: Option<PresentCb>, userdata: *mut c_void) -> bool,
    get_base_dir: unsafe extern "C" fn() -> *const c_char,
    heading: UiFn,
    label: UiFn,
    small: UiFn,
    button: UiFn,
    separator: unsafe extern "C" fn(ui: *mut c_void) -> bool,
    checkbox: unsafe extern "C" fn(ui: *mut c_void, text: *const c_char, value: *mut bool) -> bool,
    slider_u32: unsafe extern "C" fn(ui: *mut c_void, text: *const c_char, value: *mut u32, min: u32, max: u32) -> bool,
    text_edit: unsafe extern "C" fn(ui: *mut c_void, buffer: *mut c_char, buffer_len: usize) -> bool,
    collapsing: unsafe extern "C" fn(
        ui: *mut c_void,
        id: *const c_char,
        text: *const c_char,
        default_open: bool,
        cb: Option<UiCb>,
        userdata: *mut c_void,
    ) -> bool,
}

static API: OnceLock<Api> = OnceLock::new();

fn api() -> &'static Api {
    API.get().expect("plugin not initialized")
}

unsafe fn load(get_api: GetApiFn, name: &CStr) -> Option<*mut c_void> {
    let p = get_api(name.as_ptr());
    (!p.is_null()).then_some(p)
}

macro_rules! sym {
    ($get:expr, $name:literal) => {
        match load($get, $name) {
            Some(p) => std::mem::transmute(p),
            None => return None,
        }
    };
}

unsafe fn load_api(g: GetApiFn) -> Option<Api> {
    Some(Api {
        log: sym!(g, c"log"),
        register_menu_section: sym!(g, c"gui_register_menu_section"),
        show_notification: sym!(g, c"gui_show_notification"),
        register_present: sym!(g, c"hachimi_register_present_callback"),
        get_base_dir: sym!(g, c"hachimi_get_base_dir"),
        heading: sym!(g, c"gui_ui_heading"),
        label: sym!(g, c"gui_ui_label"),
        small: sym!(g, c"gui_ui_small"),
        button: sym!(g, c"gui_ui_button"),
        separator: sym!(g, c"gui_ui_separator"),
        checkbox: sym!(g, c"gui_ui_checkbox"),
        slider_u32: sym!(g, c"gui_ui_slider_u32"),
        text_edit: sym!(g, c"gui_ui_text_edit_singleline"),
        collapsing: sym!(g, c"gui_ui_collapsing_header"),
    })
}

fn cs(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}

pub(crate) fn log(msg: &str) {
    log_info(msg)
}

fn log_info(msg: &str) {
    unsafe { (api().log)(3, c"longshot".as_ptr(), cs(msg).as_ptr()) }
}

fn notify(msg: &str) {
    log_info(msg);
    unsafe { (api().show_notification)(cs(msg).as_ptr()) };
}

/// Hachimi's own folder (next to its config.json). Never the game's data folder.
fn hachimi_dir() -> PathBuf {
    let p = unsafe { (api().get_base_dir)() };
    if p.is_null() {
        return PathBuf::from(".");
    }
    PathBuf::from(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
}

/// Where screenshots go: the folder chosen in Settings, else the default.
fn output_dir(s: &Settings) -> PathBuf {
    let custom = s.save_dir.trim().trim_matches('"');
    if custom.is_empty() {
        default_output_dir()
    } else {
        PathBuf::from(expand_env(custom))
    }
}

/// Expand `%NAME%` environment variables, e.g. `%USERPROFILE%\Desktop`.
fn expand_env(path: &str) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some(start) = rest.find('%') {
        let Some(len) = rest[start + 1..].find('%') else { break };
        let name = &rest[start + 1..start + 1 + len];
        out.push_str(&rest[..start]);
        match std::env::var(name) {
            Ok(v) if !name.is_empty() => out.push_str(&v),
            _ => out.push_str(&rest[start..start + len + 2]),
        }
        rest = &rest[start + len + 2..];
    }
    out.push_str(rest);
    out
}

/// Pictures\Long Screenshots, else Hachimi's folder.
fn default_output_dir() -> PathBuf {
    match std::env::var_os("USERPROFILE") {
        Some(home) if PathBuf::from(&home).join("Pictures").is_dir() => {
            PathBuf::from(home).join("Pictures").join("Long Screenshots")
        }
        _ => hachimi_dir().join("longshot"),
    }
}

#[no_mangle]
pub extern "C" fn hachimi_init_v3(get_api: GetApiFn, _version: i32) -> InitResult {
    let Some(a) = (unsafe { load_api(get_api) }) else {
        return InitResult::Error;
    };
    let _ = API.set(a);
    if !crate::game::init(get_api) {
        log_info("Some il2cpp functions are missing; effective skill points are disabled.");
    }
    let api = api();
    unsafe {
        if !(api.register_present)(Some(on_present), std::ptr::null_mut()) {
            log_info("Present callback unavailable (not Windows?); long screenshots disabled.");
            return InitResult::Error;
        }
        (api.register_menu_section)(Some(on_menu), std::ptr::null_mut());
    }
    {
        let mut st = STATE.lock().unwrap();
        st.settings = Settings::load();
        st.dir_bufs[0] = to_buf(&st.settings.save_dir);
    }
    log_info("Long screenshot plugin loaded.");
    InitResult::Ok
}

// ---------------------------------------------------------------- settings

#[derive(Clone)]
struct Settings {
    /// Where the wheel is aimed when the mouse wasn't moved, in % of the game window.
    scroll_x_pct: u32,
    scroll_y_pct: u32,
    wheel_notches: u32,
    settle_ms: u32,
    manual_interval_ms: u32,
    /// Save folder; empty means the default (Pictures\Long Screenshots).
    save_dir: String,
    /// Also copy each saved screenshot to the clipboard.
    copy_to_clipboard: bool,
    /// Hotkeys as Windows virtual-key codes: [manual capture, auto-scroll screenshot]. 0 = none.
    keys: [u16; 2],
    /// Add "Effective Skill Points" to screenshots of an uma's Skills tab.
    sp_header: bool,
}

const DEFAULT_KEYS: [u16; 2] = [0x77 /* F8 */, 0x78 /* F9 */];
const KEY_ACTIONS: [&str; 2] = ["Manual capture (you scroll)", "Take screenshot (auto-scroll)"];

const DIR_BUF_LEN: usize = 520;

fn to_buf(s: &str) -> [u8; DIR_BUF_LEN] {
    let mut b = [0u8; DIR_BUF_LEN];
    let bytes = s.as_bytes();
    let n = bytes.len().min(DIR_BUF_LEN - 1);
    b[..n].copy_from_slice(&bytes[..n]);
    b
}

fn from_buf(b: &[u8; DIR_BUF_LEN]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(DIR_BUF_LEN);
    String::from_utf8_lossy(&b[..end]).into_owned()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            scroll_x_pct: 29,
            scroll_y_pct: 65,
            wheel_notches: 2,
            settle_ms: 400,
            manual_interval_ms: 120,
            save_dir: String::new(),
            copy_to_clipboard: true,
            keys: DEFAULT_KEYS,
            sp_header: true,
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        hachimi_dir().join("longshot.cfg")
    }

    fn load() -> Self {
        let mut s = Self::default();
        if let Ok(text) = std::fs::read_to_string(Self::path()) {
            for line in text.lines() {
                let Some((k, v)) = line.split_once('=') else { continue };
                let v = v.trim();
                match k.trim() {
                    "scroll_x_pct" => s.scroll_x_pct = v.parse().unwrap_or(s.scroll_x_pct).clamp(1, 99),
                    "scroll_y_pct" => s.scroll_y_pct = v.parse().unwrap_or(s.scroll_y_pct).clamp(1, 99),
                    "wheel_notches" => s.wheel_notches = v.parse().unwrap_or(s.wheel_notches).clamp(1, 10),
                    "settle_ms" => s.settle_ms = v.parse().unwrap_or(s.settle_ms).clamp(100, 2000),
                    "save_dir" => s.save_dir = v.to_string(),
                    "copy_to_clipboard" => s.copy_to_clipboard = v != "false",
                    "sp_header" => s.sp_header = v != "false",
                    "manual_key" => s.keys[0] = v.parse().unwrap_or(s.keys[0]),
                    "auto_key" => s.keys[1] = v.parse().unwrap_or(s.keys[1]),
                    "manual_interval_ms" => {
                        s.manual_interval_ms = v.parse().unwrap_or(s.manual_interval_ms).clamp(50, 1000)
                    }
                    _ => {}
                }
            }
        }
        s
    }

    fn save(&self) {
        let text = format!(
            "scroll_x_pct={}\nscroll_y_pct={}\nwheel_notches={}\nsettle_ms={}\nmanual_interval_ms={}\nmanual_key={}\nauto_key={}\ncopy_to_clipboard={}\nsp_header={}\nsave_dir={}\n",
            self.scroll_x_pct,
            self.scroll_y_pct,
            self.wheel_notches,
            self.settle_ms,
            self.manual_interval_ms,
            self.keys[0],
            self.keys[1],
            self.copy_to_clipboard,
            self.sp_header,
            self.save_dir.replace(['\r', '\n'], "")
        );
        let _ = std::fs::write(Self::path(), text);
    }
}

// ---------------------------------------------------------------- state

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Manual,
    Auto,
}

enum Mode {
    Idle,
    /// Started from the menu: give the user time to close it and hover the list.
    Countdown { kind: Kind, until: Instant, click_pos: Option<(i32, i32)> },
    Manual { next_grab: Instant },
    Auto { next_step: Instant, steps: u32, awaiting: bool },
    /// Stitching in the background.
    Saving,
}

struct State {
    settings: Settings,
    mode: Mode,
    session: Option<Session>,
    grabber: Grabber,
    keys_down: [bool; 2],
    status: String,
    error_shown: bool,
    /// Game window seen in the last present call.
    hwnd: isize,
    /// Hotkey slot waiting for a new key press, if any.
    rebinding: Option<usize>,
    /// Key states when rebinding started, so only a fresh press counts.
    rebind_prev: Option<[bool; 256]>,
    /// Text box contents for the save folder (two, so "Use default" can reset the box).
    dir_bufs: [[u8; DIR_BUF_LEN]; 2],
    dir_idx: usize,
}

static STATE: Mutex<State> = Mutex::new(State {
    settings: Settings {
        scroll_x_pct: 29,
        scroll_y_pct: 65,
        wheel_notches: 2,
        settle_ms: 400,
        manual_interval_ms: 120,
        save_dir: String::new(),
        copy_to_clipboard: true,
        keys: DEFAULT_KEYS,
        sp_header: true,
    },
    rebinding: None,
    rebind_prev: None,
    dir_bufs: [[0; DIR_BUF_LEN]; 2],
    dir_idx: 0,
    hwnd: 0,
    mode: Mode::Idle,
    session: None,
    grabber: Grabber::new(),
    keys_down: [false; 2],
    status: String::new(),
    error_shown: false,
});

const MAX_AUTO_STEPS: u32 = 400;

fn timestamp() -> String {
    let t = unsafe { GetLocalTime() };
    format!(
        "longshot_{:04}{:02}{:02}_{:02}{:02}{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

impl State {
    fn is_busy(&self) -> bool {
        !matches!(self.mode, Mode::Idle)
    }

    fn begin(&mut self, kind: Kind, delay: Duration, from_menu: bool) {
        if self.is_busy() {
            return;
        }
        let click_pos = from_menu.then(cursor_pos).flatten();
        self.mode = Mode::Countdown { kind, until: Instant::now() + delay, click_pos };
        self.error_shown = false;
    }

    fn start_now(&mut self, kind: Kind, click_pos: Option<(i32, i32)>) {
        // Started from the menu button and the mouse is still where the button was:
        // aim at the game's scrollable panel (left side of the window by default).
        if kind == Kind::Auto {
            if let (Some((cx, cy)), Some((x, y))) = (click_pos, cursor_pos()) {
                if (x - cx).abs() < 12 && (y - cy).abs() < 12 {
                    aim_cursor(HWND(self.hwnd as *mut c_void), self.settings.scroll_x_pct, self.settings.scroll_y_pct);
                }
            }
        }
        let out = output_dir(&self.settings);
        let after_save: Option<crate::session::AfterSave> = self.settings.copy_to_clipboard.then(|| {
            Box::new(|img: &crate::stitch::Frame, path: &std::path::Path| {
                crate::clipboard::copy_image(img, path).map(|()| " Copied to clipboard.".to_string())
            }) as crate::session::AfterSave
        });
        let before_save: Option<crate::session::BeforeSave> = self.settings.sp_header.then(|| {
            // Look the uma up now, while its screen is open; the answer is
            // collected when the image is ready.
            crate::game::request();
            Box::new(add_effective_sp) as crate::session::BeforeSave
        });
        self.session = Some(Session::start(out, timestamp(), before_save, after_save));
        let now = Instant::now();
        self.mode = match kind {
            Kind::Manual => {
                notify(&format!(
                    "Long screenshot: scroll down now. Press {} again to finish.",
                    key_name(self.settings.keys[0])
                ));
                Mode::Manual { next_grab: now }
            }
            Kind::Auto => {
                notify(&format!(
                    "Taking long screenshot: auto-scrolling to the end of the list. Press {} to stop early.",
                    key_name(self.settings.keys[1])
                ));
                Mode::Auto { next_step: now, steps: 0, awaiting: false }
            }
        };
    }

    fn stop_and_save(&mut self) {
        match self.mode {
            Mode::Countdown { .. } => {
                self.mode = Mode::Idle;
            }
            Mode::Manual { .. } | Mode::Auto { .. } => {
                if let Some(s) = &mut self.session {
                    s.finish();
                }
                self.grabber.release();
                self.mode = Mode::Saving;
            }
            _ => {}
        }
    }

    fn cancel(&mut self) {
        if let Some(s) = &mut self.session {
            s.cancel();
        }
        self.session = None;
        self.grabber.release();
        self.mode = Mode::Idle;
        notify("Long screenshot cancelled.");
    }

    fn grab_and_push(&mut self, swapchain: *mut c_void) -> bool {
        match unsafe { self.grabber.grab(swapchain) } {
            Ok(frame) => self.session.as_ref().is_some_and(|s| s.try_push(frame)),
            Err(e) => {
                if !self.error_shown {
                    notify(&format!("Long screenshot capture failed: {e}"));
                    self.error_shown = true;
                }
                self.cancel();
                false
            }
        }
    }

    fn drain_messages(&mut self) {
        let Some(session) = &self.session else { return };
        let msgs: Vec<String> = std::mem::take(&mut *session.status.messages.lock().unwrap());
        for m in &msgs {
            notify(m);
        }
        if let Some(last) = msgs.last() {
            self.status = last.clone();
        }
        let stop = session.status.stop_requested.load(Ordering::SeqCst);
        let finished = session.status.finished.load(Ordering::SeqCst);
        if stop && matches!(self.mode, Mode::Manual { .. } | Mode::Auto { .. }) {
            self.stop_and_save();
        }
        if finished {
            self.session = None;
            self.mode = Mode::Idle;
        }
    }

    fn tick(&mut self, swapchain: *mut c_void, hwnd: HWND) {
        self.hwnd = hwnd.0 as isize;
        self.poll_hotkeys(hwnd);
        self.drain_messages();
        let now = Instant::now();
        match self.mode {
            Mode::Countdown { kind, until, click_pos } if now >= until => self.start_now(kind, click_pos),
            Mode::Manual { next_grab } if now >= next_grab => {
                self.grab_and_push(swapchain);
                if let Mode::Manual { next_grab } = &mut self.mode {
                    *next_grab = now + Duration::from_millis(self.settings.manual_interval_ms as u64);
                }
            }
            Mode::Auto { next_step, steps, awaiting } if now >= next_step => {
                let Some(session) = &self.session else { return };
                let st = session.status.clone();
                if awaiting && st.in_flight.load(Ordering::SeqCst) > 0 {
                    return; // wait until the worker has looked at the last frame
                }
                if awaiting && st.still_streak.load(Ordering::SeqCst) >= 2 {
                    notify("Reached the end of the list.");
                    self.stop_and_save();
                    return;
                }
                if steps >= MAX_AUTO_STEPS {
                    self.stop_and_save();
                    return;
                }
                if !self.grab_and_push(swapchain) {
                    return; // worker busy; try again next frame
                }
                send_wheel(self.settings.wheel_notches, hwnd);
                self.mode = Mode::Auto {
                    next_step: now + Duration::from_millis(self.settings.settle_ms as u64),
                    steps: steps + 1,
                    awaiting: true,
                };
            }
            _ => {}
        }
    }

    fn poll_hotkeys(&mut self, hwnd: HWND) {
        let focused = unsafe { GetForegroundWindow() } == hwnd;
        if self.rebinding.is_some() {
            self.poll_rebind(focused);
            return;
        }
        for (i, key) in self.settings.keys.into_iter().enumerate() {
            let down = focused && key != 0 && key_down(VIRTUAL_KEY(key));
            let pressed = down && !self.keys_down[i];
            self.keys_down[i] = down;
            if !pressed {
                continue;
            }
            let kind = if i == 0 { Kind::Manual } else { Kind::Auto };
            match self.mode {
                Mode::Idle => self.begin(kind, Duration::from_millis(if kind == Kind::Auto { 300 } else { 0 }), false),
                Mode::Saving => notify("Still saving the last long screenshot..."),
                _ => self.stop_and_save(),
            }
        }
    }
}

impl State {
    fn start_rebind(&mut self, slot: usize) {
        self.rebinding = Some(slot);
        self.rebind_prev = None;
    }

    /// Wait for a fresh key press and bind it. Esc cancels.
    fn poll_rebind(&mut self, focused: bool) {
        let Some(slot) = self.rebinding else { return };
        let mut now = [false; 256];
        if focused {
            for vk in 0x08..0xFFu16 {
                now[vk as usize] = key_down(VIRTUAL_KEY(vk));
            }
        }
        let Some(prev) = self.rebind_prev.replace(now) else { return };
        let Some(vk) = (0x08..0xFFu16).find(|&vk| now[vk as usize] && !prev[vk as usize] && bindable(vk)) else {
            return;
        };
        self.rebinding = None;
        if vk == VK_ESCAPE.0 {
            return;
        }
        if vk == menu_toggle_key() {
            notify(&format!("{} opens the Hachimi menu, pick another key.", key_name(vk)));
            return;
        }
        let other = 1 - slot;
        if self.settings.keys[other] == vk {
            // Swap, so both actions stay bound.
            self.settings.keys[other] = self.settings.keys[slot];
        }
        self.settings.keys[slot] = vk;
        self.settings.save();
        // Don't treat the key that was just bound as a hotkey press.
        self.keys_down[slot] = true;
    }
}

/// Keys that make sense as hotkeys: no mouse buttons and no bare Shift/Ctrl/Alt/Win.
fn bindable(vk: u16) -> bool {
    !matches!(vk, 0x01..=0x07 | 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

/// Readable name of a virtual-key code, e.g. "F9", "Num 5", "Page Up".
fn key_name(vk: u16) -> String {
    if vk == 0 {
        return "(none)".into();
    }
    if (0x70..=0x87).contains(&vk) {
        return format!("F{}", vk - 0x6F);
    }
    unsafe {
        let scan = MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC);
        let extended = matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x6F | 0x90 | 0xA3 | 0xA5);
        let lparam = ((scan as i32) << 16) | if extended { 1 << 24 } else { 0 };
        let mut buf = [0u16; 64];
        let n = GetKeyNameTextW(lparam, &mut buf);
        if scan != 0 && n > 0 {
            return String::from_utf16_lossy(&buf[..n as usize]);
        }
    }
    format!("Key 0x{vk:02X}")
}

fn cursor_pos() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok().map(|_| (p.x, p.y))
}

fn aim_cursor(hwnd: HWND, x_pct: u32, y_pct: u32) {
    let mut r = RECT::default();
    unsafe {
        if GetClientRect(hwnd, &mut r).is_err() {
            return;
        }
        let mut p = POINT {
            x: (r.right - r.left) * x_pct as i32 / 100,
            y: (r.bottom - r.top) * y_pct as i32 / 100,
        };
        if ClientToScreen(hwnd, &mut p).as_bool() {
            let _ = SetCursorPos(p.x, p.y);
        }
    }
}

/// Hachimi's menu toggle key, from its config.json (default: Right arrow).
fn menu_toggle_key() -> u16 {
    let default = VK_RIGHT.0;
    let Ok(text) = std::fs::read_to_string(hachimi_dir().join("config.json")) else { return default };
    let Some(i) = text.find("\"menu_open_key\"") else { return default };
    let rest = &text[i + "\"menu_open_key\"".len()..];
    let digits: String = rest
        .trim_start_matches(|c: char| c == ':' || c.is_whitespace())
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().unwrap_or(default)
}

/// Close Hachimi's menu the same way its hotkey does. Hachimi handles this key
/// itself and does not pass it on to the game.
fn close_hachimi_menu(hwnd: HWND) {
    if hwnd.0.is_null() {
        return;
    }
    let key = menu_toggle_key() as usize;
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(key), LPARAM(1));
        let _ = PostMessageW(Some(hwnd), WM_KEYUP, WPARAM(key), LPARAM((1 | (1 << 30) | (1 << 31)) as isize));
    }
}

fn open_folder(dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::process::Command::new("explorer.exe").arg(dir).spawn();
}

fn key_down(key: VIRTUAL_KEY) -> bool {
    (unsafe { GetAsyncKeyState(key.0 as i32) } as u16 & 0x8000) != 0
}

/// Ordinary OS mouse-wheel input (scroll down), same as a macro tool would send.
fn send_wheel(notches: u32, hwnd: HWND) {
    if unsafe { GetForegroundWindow() } != hwnd {
        return; // never send input to another app
    }
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: (-120i32 * notches as i32) as u32,
                dwFlags: MOUSEEVENTF_WHEEL,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
}

// ---------------------------------------------------------------- effective SP

/// Skill costs from master.mdb, loaded once.
static SKILLS: Mutex<Option<(PathBuf, std::sync::Arc<crate::skill_sp::SkillTable>)>> = Mutex::new(None);

fn skill_table(path: &std::path::Path) -> Result<std::sync::Arc<crate::skill_sp::SkillTable>, String> {
    let mut cached = SKILLS.lock().unwrap();
    if let Some((p, t)) = &*cached {
        if p == path {
            return Ok(t.clone());
        }
    }
    let t = std::sync::Arc::new(crate::skill_sp::SkillTable::load(path)?);
    log_info(&format!("Loaded {} skills from {}", t.len(), path.display()));
    *cached = Some((path.to_path_buf(), t.clone()));
    Ok(t)
}

/// Runs on the worker before saving: adds the header when the image shows an
/// uma's Skills tab. Returns a note for the save message.
fn add_effective_sp(img: &mut crate::stitch::Frame) -> String {
    if crate::header::find_skills_tab(img).is_none() {
        return String::new();
    }
    let result = crate::game::wait_result(Duration::from_secs(3)).and_then(|viewed| {
        let table = skill_table(&viewed.master_mdb)?;
        let (total, unknown) = table.total(&viewed.skill_ids);
        log_info(&format!(
            "Effective SP {total} from {} skills ({unknown} unknown), found at {}",
            viewed.skill_ids.len(),
            viewed.source
        ));
        let out = crate::header::add_sp_header(img, &crate::skill_sp::thousands(total))
            .ok_or_else(|| "couldn't place the header".to_string())?;
        *img = out;
        Ok(total)
    });
    match result {
        Ok(total) => format!(" Effective skill points: {}.", crate::skill_sp::thousands(total)),
        Err(e) => {
            log_info(&format!("Effective SP not added: {e}"));
            format!(" Couldn't add effective skill points: {e}.")
        }
    }
}

// ---------------------------------------------------------------- callbacks

unsafe extern "C" fn on_present(swapchain: *mut c_void, _userdata: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Ok(mut state) = STATE.try_lock() else { return };
        let Some(hwnd) = game_window(swapchain) else { return };
        state.tick(swapchain, hwnd);
    }));
}

extern "C" fn on_menu(ui: *mut c_void, _userdata: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe { draw_menu(ui) }));
}

unsafe fn draw_menu(ui: *mut c_void) {
    let a = api();
    let Ok(mut st) = STATE.lock() else { return };
    (a.heading)(ui, c"Long Screenshot".as_ptr());

    match st.mode {
        Mode::Idle => {
            if (a.button)(ui, c"Take Screenshot".as_ptr()) {
                close_hachimi_menu(HWND(st.hwnd as *mut c_void));
                st.begin(Kind::Auto, Duration::from_millis(800), true);
            }
        }
        Mode::Saving => {
            (a.label)(ui, c"Stitching and saving...".as_ptr());
        }
        _ => {
            let kept = st.session.as_ref().map_or(0, |s| s.status.kept.load(Ordering::SeqCst));
            (a.label)(ui, cs(&format!("Capturing... {kept} frames")).as_ptr());
            if (a.button)(ui, c"Stop and save".as_ptr()) {
                st.stop_and_save();
            }
            if (a.button)(ui, c"Cancel".as_ptr()) {
                st.cancel();
            }
        }
    }
    if !st.status.is_empty() {
        (a.small)(ui, cs(&st.status).as_ptr());
    }
    if (a.button)(ui, c"Open screenshots folder".as_ptr()) {
        open_folder(&output_dir(&st.settings));
    }

    let ud = &mut *st as *mut State as *mut c_void;
    (a.collapsing)(ui, c"longshot_settings".as_ptr(), c"Settings".as_ptr(), false, Some(settings_body), ud);
    (a.separator)(ui);
}

extern "C" fn settings_body(ui: *mut c_void, ud: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        let a = api();
        (a.collapsing)(ui, c"longshot_keybinds".as_ptr(), c"Keybinds".as_ptr(), true, Some(keybinds_body), ud);
        (a.collapsing)(ui, c"longshot_save".as_ptr(), c"Saving".as_ptr(), true, Some(save_folder_body), ud);
        (a.collapsing)(ui, c"longshot_scroll".as_ptr(), c"Scrolling".as_ptr(), false, Some(scrolling_body), ud);
    }));
}

extern "C" fn keybinds_body(ui: *mut c_void, ud: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        let a = api();
        let st = &mut *(ud as *mut State);
        for slot in 0..2 {
            (a.label)(ui, cs(&format!("{}: {}", KEY_ACTIONS[slot], key_name(st.settings.keys[slot]))).as_ptr());
            if st.rebinding == Some(slot) {
                (a.small)(ui, c"Press the new key now... (Esc to cancel)".as_ptr());
                if (a.button)(ui, c"Cancel".as_ptr()) {
                    st.rebinding = None;
                }
            } else if st.rebinding.is_none() && (a.button)(ui, c"Change".as_ptr()) {
                st.start_rebind(slot);
            }
        }
        if st.settings.keys != DEFAULT_KEYS && (a.button)(ui, c"Reset to F8 / F9".as_ptr()) {
            st.settings.keys = DEFAULT_KEYS;
            st.rebinding = None;
            st.settings.save();
        }
        (a.small)(ui, c"Hotkeys work in game while this menu is closed. Press the screenshot key again to stop early.".as_ptr());
    }));
}

extern "C" fn save_folder_body(ui: *mut c_void, ud: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        let a = api();
        let st = &mut *(ud as *mut State);
        let mut s = st.settings.clone();
        let mut changed = false;
        if (a.checkbox)(ui, c"Also copy the screenshot to the clipboard".as_ptr(), &mut s.copy_to_clipboard) {
            changed = true;
        }
        if (a.checkbox)(ui, c"Add effective skill points to Skills tab screenshots".as_ptr(), &mut s.sp_header) {
            changed = true;
        }
        (a.label)(ui, c"Save folder (leave empty for Pictures\\Long Screenshots):".as_ptr());
        // Hachimi keys the text box's state on the buffer's address, so edit the
        // buffer in place (it lives in the static state and never moves).
        let idx = st.dir_idx;
        let ptr = st.dir_bufs[idx].as_mut_ptr() as *mut c_char;
        if (a.text_edit)(ui, ptr, DIR_BUF_LEN) {
            s.save_dir = from_buf(&st.dir_bufs[idx]).trim().to_string();
            changed = true;
        }
        if !s.save_dir.is_empty() && (a.button)(ui, c"Use default folder".as_ptr()) {
            s.save_dir.clear();
            // Switch to the other buffer so the text box starts fresh (empty).
            st.dir_idx ^= 1;
            let other = st.dir_idx;
            st.dir_bufs[other] = [0; DIR_BUF_LEN];
            changed = true;
        }
        if changed {
            s.save();
            st.settings = s;
        }
        (a.small)(ui, cs(&format!("Saving to {}", output_dir(&st.settings).display())).as_ptr());
    }));
}

extern "C" fn scrolling_body(ui: *mut c_void, ud: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        let a = api();
        let st = &mut *(ud as *mut State);
        let mut s = st.settings.clone();
        let mut changed = false;
        changed |= (a.slider_u32)(ui, c"Scroll point X (% of window)".as_ptr(), &mut s.scroll_x_pct, 1, 99);
        changed |= (a.slider_u32)(ui, c"Scroll point Y (% of window)".as_ptr(), &mut s.scroll_y_pct, 1, 99);
        changed |= (a.slider_u32)(ui, c"Wheel notches per step".as_ptr(), &mut s.wheel_notches, 1, 10);
        changed |= (a.slider_u32)(ui, c"Wait after each step (ms)".as_ptr(), &mut s.settle_ms, 100, 2000);
        changed |= (a.slider_u32)(ui, c"Manual capture interval (ms)".as_ptr(), &mut s.manual_interval_ms, 50, 1000);
        if changed {
            s.save();
            st.settings = s;
        }
    }));
}
