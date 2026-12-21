//! The player and its modeless tools are separate top-level windows. Only the game owns a surface.
use crate::custom_event::RuffleEvent;
mod panel_ui;

use crate::wx_features::{Features, game_ui::GameUi, workshop::WorkshopRunner};
use panel_ui::{Command as PanelCommand, PanelUi};
use crate::wx_services::ToolsService;
use crate::player::PlayerController;
use crate::gui::{GuiController, MovieView};
use ruffle_render_wgpu::{aoqi::BitmapUpscale, backend::WgpuRenderBackend};
use ruffle_core::events::KeyDescriptor;
use ruffle_core::PlayerEvent;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::{fs, io};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::platform::windows::WindowAttributesExtWindows;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowAttributes};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateFontIndirectW, DeleteObject, GetMonitorInfoW, HFONT, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow, SystemParametersInfoForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus, VK_SHIFT};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, SetWindowPlacement, WINDOWPLACEMENT, GetWindowLongW, GWL_EXSTYLE, GWL_STYLE, IsIconic, IsZoomed, SetWindowPos, ShowWindow, SW_HIDE, SW_RESTORE, SW_SHOWNA,
    SWP_NOACTIVATE, SWP_NOSENDCHANGING, SWP_NOZORDER, WM_NCDESTROY, WM_SIZING, WS_CAPTION, WMSZ_LEFT, WMSZ_RIGHT,
    WMSZ_TOP, WMSZ_BOTTOM, WMSZ_TOPLEFT, WMSZ_TOPRIGHT, WMSZ_BOTTOMLEFT, WMSZ_BOTTOMRIGHT,
    BN_CLICKED, CreateWindowExW, DestroyWindow, GetWindowLongPtrW, MoveWindow, SendMessageW, SetPropW,
    GWLP_HINSTANCE, NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS, WM_COMMAND, WM_KEYDOWN, WM_KILLFOCUS,
    WM_SETFOCUS, WM_SETFONT, WS_CHILD, WS_CLIPCHILDREN, WS_TABSTOP, WS_VISIBLE,
};

const PANEL_HTML: &str = include_str!("wx_panel/index.html");
const BATTLE_ICONS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/battle_icons.rs"));
const PANEL_URL: &str = "wx://localhost/index.html";
// The locked Wry Windows backend maps the custom scheme to this local origin.
const PANEL_ORIGIN_URL: &str = "http://wx.localhost/index.html";
pub const AOLA_STAGE_WIDTH: u32 = 960;
pub const AOLA_STAGE_HEIGHT: u32 = 560;
const WINDOW_SCALE_FILE: &str = "player-window-scale.txt";
const SIZING_SUBCLASS: usize = 0x5758;
const TOOLBAR_HEIGHT: f64 = 36.0;
const MAX_POSTER_REQUEST_BYTES: usize = 32 * 1024 * 1024 + 16 * 1024;
const MAX_REQUEST_BYTES: usize = 512 * 1024;
const MAX_QUEUED_REQUESTS: usize = 16;

fn panel_response(method: &wry::http::Method, path: &str) -> wry::http::Response<Cow<'static, [u8]>> {
    let resource = if method == wry::http::Method::GET {
        match path {
            "/index.html" => Some(("text/html; charset=utf-8", PANEL_HTML.as_bytes())),
            "/battle-assets/names.json" => Some(("application/json", &include_bytes!("../assets/battle-assistant/names.json")[..])),
            _ => BATTLE_ICONS.binary_search_by(|(url, _)| url.cmp(&path)).ok()
                .map(|i| ("image/png", BATTLE_ICONS[i].1)),
        }
    } else { None };
    let (mime, bytes) = resource.unwrap_or(("text/plain", &[]));
    wry::http::Response::builder()
        .status(if resource.is_some() { 200 } else { 404 })
        .header("Content-Type", mime)
        .header("Content-Security-Policy", "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-src 'none'")
        .body(Cow::Borrowed(bytes)).unwrap()
}

const BITMAP_UPSCALE_FILE: &str = "player-bitmap-upscale.txt";
const RCAS_SHARPNESS_FILE: &str = "player-rcas-sharpness.txt";
const FRAME_RATE_FILE: &str = "player-frame-rate.txt";
// The legacy directory name exists only for the one-time settings migration.
const LEGACY_TOOLS_DIRECTORY: &str = concat!("my", "pro");

fn features_directory(root: &Path) -> io::Result<PathBuf> {
    let current = root.join("wx");
    let previous = root.join(LEGACY_TOOLS_DIRECTORY);
    if !current.try_exists()? && previous.try_exists()? {
        if !fs::metadata(&previous)?.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotADirectory, "old tools settings"));
        }
        if let Err(error) = fs::rename(&previous, &current)
            && !current.is_dir()
        {
            return Err(error);
        }
    }
    Ok(current)
}

fn panel_frame_rate(rate: u64) -> Option<u16> {
    match rate {
        60 | 90 | 120 => Some(rate as u16),
        _ => None,
    }
}

pub fn saved_frame_rate(root: &Path) -> f64 {
    std::fs::read_to_string(root.join(FRAME_RATE_FILE)).ok()
        .and_then(|raw| raw.trim().parse().ok())
        .and_then(panel_frame_rate)
        .map_or(60.0, f64::from)
}

pub fn saved_bitmap_upscale(root: &Path) -> BitmapUpscale {
    fs::read_to_string(root.join(BITMAP_UPSCALE_FILE)).ok()
        .and_then(|s| BitmapUpscale::parse_setting(&s))
        .unwrap_or_else(|| BitmapUpscale::from_setting(std::env::var("AOQI_BITMAP_UPSCALE").ok().as_deref()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RcasPreset {
    Off,
    Low,
    Medium,
}

impl RcasPreset {
    fn from_setting(value: Option<&str>) -> Option<Self> {
        match value?.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Self::Off),
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self { Self::Off => "off", Self::Low => "low", Self::Medium => "medium" }
    }

    pub fn sharpness(self) -> f32 {
        match self { Self::Off => 0.0, Self::Low => 0.25, Self::Medium => 0.50 }
    }
}

pub fn saved_rcas_preset(root: &Path) -> RcasPreset {
    let file = fs::read_to_string(root.join(RCAS_SHARPNESS_FILE)).ok();
    RcasPreset::from_setting(file.as_deref())
        .or_else(|| RcasPreset::from_setting(std::env::var("AOLA_BLIT_RCAS").ok().as_deref()))
        .unwrap_or(RcasPreset::Off)
}

fn save_bitmap_upscale(current: &mut BitmapUpscale, path: &Path, payload: &Value) -> Result<(), String> {
    let value = payload["mode"].as_str();
    let mode = value.and_then(BitmapUpscale::parse_setting)
        .filter(|m| Some(m.as_setting()) == value)
        .ok_or("InvalidArguments: expected off, pixel or easu")?;
    crate::aoqi_storage::atomic_write(path, mode.as_setting().as_bytes())?;
    *current = mode;
    Ok(())
}

fn save_rcas_preset(current: &mut RcasPreset, path: &Path, payload: &Value) -> Result<(), String> {
    let value = payload["preset"].as_str();
    let preset = RcasPreset::from_setting(value)
        .filter(|p| Some(p.as_str()) == value)
        .ok_or("InvalidArguments: expected off, low or medium")?;
    crate::aoqi_storage::atomic_write(path, preset.as_str().as_bytes())?;
    *current = preset;
    Ok(())
}

fn apply_bitmap_upscale(movie: &mut ruffle_core::Player, mode: BitmapUpscale) {
    <dyn std::any::Any>::downcast_mut::<WgpuRenderBackend<MovieView>>(movie.renderer_mut())
        .expect("desktop movie uses WGPU").set_bitmap_upscale(mode);
}

pub fn enabled() -> bool {
    std::env::var_os("AOLA_WX_TOOLS").as_deref() == Some(std::ffi::OsStr::new("1"))
}

pub fn is_embedded_game(window: &Window) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowLongW, GWL_STYLE, WS_CHILD};
    enabled() && unsafe { GetWindowLongW(hwnd(window), GWL_STYLE) as u32 } & WS_CHILD != 0
}

fn toolbar_height(scale: f64) -> u32 {
    (TOOLBAR_HEIGHT * scale).round() as u32
}

fn valid_window_scale(scale: f64) -> bool {
    matches!(scale, 1.25 | 1.5 | 1.75)
}

pub fn saved_window_scale(root: &Path) -> f64 {
    fs::read_to_string(root.join(WINDOW_SCALE_FILE)).ok()
        .and_then(|s| s.trim().parse().ok())
        .filter(|&scale| valid_window_scale(scale))
        .unwrap_or(1.5)
}

pub fn window_size_for_scale(scale: f64) -> (u32, u32) {
    let scale = if valid_window_scale(scale) { scale } else { 1.5 };
    ((f64::from(AOLA_STAGE_WIDTH) * scale) as u32, (f64::from(AOLA_STAGE_HEIGHT) * scale) as u32)
}

fn fit_game_size_in_work_area(desired: (u32, u32), work: (u32, u32), frame: (u32, u32),
                              toolbar: u32, min_game: (u32, u32)) -> (u32, u32) {
    let w = work.0.saturating_sub(frame.0).max(1);
    let h = work.1.saturating_sub(frame.1.saturating_add(toolbar)).max(1);
    let desired = (desired.0.max(min_game.0), desired.1.max(min_game.1));
    if desired.0 <= w && desired.1 <= h {
        return desired;
    }
    let units = (f64::from(w) / 12.0).min(f64::from(h) / 7.0);
    // Below one 12x7 unit, use the nearest nonempty physical-pixel rectangle.
    let units = if units >= 1.0 { units.floor() } else { units };
    ((12.0 * units).round().max(1.0) as u32, (7.0 * units).round().max(1.0) as u32)
}

fn centered_origin(work: RECT, width: i32, height: i32) -> (i32, i32) {
    (work.left + (work.right - work.left - width).max(0) / 2,
     work.top + (work.bottom - work.top - height).max(0) / 2)
}

fn constrain_sizing_rect(edge: u32, rect: &mut RECT, frame_w: i32, frame_h: i32, toolbar: i32,
                         min_game_w: i32, min_game_h: i32) {
    let extra_h = frame_h + toolbar;
    let mut w = rect.right - rect.left - frame_w;
    let mut h = rect.bottom - rect.top - extra_h;
    match edge {
        WMSZ_TOP | WMSZ_BOTTOM => {
            h = h.max(min_game_h);
            w = (h * 12 + 3) / 7;
        }
        WMSZ_LEFT | WMSZ_RIGHT => {
            w = w.max(min_game_w);
            h = (w * 7 + 6) / 12;
        }
        WMSZ_TOPLEFT | WMSZ_TOPRIGHT | WMSZ_BOTTOMLEFT | WMSZ_BOTTOMRIGHT => {
            // Project the proposed corner onto the aspect ray, then round to physical pixels.
            let t = (12.0 * f64::from(w) + 7.0 * f64::from(h)) / (12.0 * 12.0 + 7.0 * 7.0);
            let t = t.max(f64::from(min_game_w) / 12.0).max(f64::from(min_game_h) / 7.0);
            w = (12.0 * t).round() as i32;
            h = (w * 7 + 6) / 12;
        }
        _ => return,
    }
    if matches!(edge, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT) {
        rect.left = rect.right - w - frame_w;
    } else {
        rect.right = rect.left + w + frame_w;
    }
    if matches!(edge, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT) {
        rect.top = rect.bottom - h - extra_h;
    } else {
        rect.bottom = rect.top + h + extra_h;
    }
}

// Frame metrics and toolbar must use the DPI of the parent HWND, including during a monitor move.
fn frame_metrics(window: HWND) -> io::Result<(u32, u32, u32)> {
    let dpi = match unsafe { GetDpiForWindow(window) } { 0 => 96, dpi => dpi };
    let mut rect = RECT::default();
    let ok = unsafe {
        AdjustWindowRectExForDpi(&mut rect, GetWindowLongW(window, GWL_STYLE) as u32, 0,
            GetWindowLongW(window, GWL_EXSTYLE) as u32, dpi)
    };
    if ok == 0 { return Err(io::Error::last_os_error()); }
    Ok(((rect.right - rect.left) as u32, (rect.bottom - rect.top) as u32, dpi))
}

unsafe extern "system" fn parent_sizing(window: HWND, msg: u32, w: WPARAM, l: LPARAM, id: usize, _: usize) -> LRESULT {
    if msg == WM_NCDESTROY {
        unsafe { RemoveWindowSubclass(window, Some(parent_sizing), id); }
    } else if msg == WM_SIZING && l != 0
        && unsafe { IsZoomed(window) == 0 && GetWindowLongW(window, GWL_STYLE) as u32 & WS_CAPTION != 0
            && GetKeyState(i32::from(VK_SHIFT)) >= 0 }
        && let Ok((fw, fh, dpi)) = frame_metrics(window)
    {
        let bar = toolbar_height(f64::from(dpi) / 96.0);
        constrain_sizing_rect(w as u32, unsafe { &mut *(l as *mut RECT) }, fw as i32, fh as i32, bar as i32, 480, 280);
        return 1;
    }
    unsafe { DefSubclassProc(window, msg, w, l) }
}

pub(crate) fn apply_window_scale(parent: &Window, scale: f64, inset_dip: f64) -> io::Result<(u32, u32)> {
    apply_window_scale_to_hwnd(hwnd(parent), scale, inset_dip)
}

fn apply_window_scale_to_hwnd(window: HWND, scale: f64, inset_dip: f64) -> io::Result<(u32, u32)> {
    let (fw, fh, dpi) = frame_metrics(window)?;
    let inset = (inset_dip * f64::from(dpi) / 96.0).round() as u32;
    let mut info = MONITORINFO::default();
    info.cbSize = std::mem::size_of_val(&info) as u32;
    if unsafe { GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let work = info.rcWork;
    let (w, h) = (work.right - work.left, work.bottom - work.top);
    let game = fit_game_size_in_work_area(window_size_for_scale(scale), (w as u32, h as u32), (fw, fh), inset, (480, 280));
    let (outer_w, outer_h) = ((game.0 + fw) as i32, (game.1 + fh + inset) as i32);
    let (x, y) = centered_origin(work, outer_w, outer_h);
    let mut flags = SWP_NOZORDER | SWP_NOACTIVATE;
    if game.0 < 480 || game.1 < 280 {
        // DefWindowProc would otherwise enlarge this preset to the interactive tracking minimum.
        flags |= SWP_NOSENDCHANGING;
    }
    if unsafe { SetWindowPos(window, std::ptr::null_mut(), x, y, outer_w, outer_h, flags) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(game)
}

fn window_placement(window: HWND) -> io::Result<WINDOWPLACEMENT> {
    let mut placement = WINDOWPLACEMENT::default();
    placement.length = std::mem::size_of_val(&placement) as u32;
    if unsafe { GetWindowPlacement(window, &mut placement) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(placement)
}

fn resize_windowed(window: HWND, current: &mut f64, path: &Path, scale: f64) -> Result<(), String> {
    let placement = window_placement(window).map_err(|err| err.to_string())?;
    commit_window_scale(current, path, scale, || {
        unsafe {
            if IsIconic(window) != 0 { ShowWindow(window, SW_RESTORE); }
            // A minimized window may restore to maximized first.
            if IsZoomed(window) != 0 { ShowWindow(window, SW_RESTORE); }
        }
        apply_window_scale_to_hwnd(window, scale, TOOLBAR_HEIGHT).map(|_| ())
    }, || {
        if unsafe { SetWindowPlacement(window, &placement) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    })
}

// Publish the preset only after both the native resize and atomic file replacement succeed.
fn commit_window_scale(
    current: &mut f64, path: &Path, scale: f64,
    resize: impl FnOnce() -> io::Result<()>, restore: impl FnOnce() -> io::Result<()>,
) -> Result<(), String> {
    let result = resize().map_err(|err| err.to_string()).and_then(|()| {
        crate::aoqi_storage::atomic_write(path, scale.to_string().as_bytes())
    });
    if let Err(err) = result {
        restore().map_err(|rollback| format!("{err} (window restore failed: {rollback})"))?;
        return Err(err);
    }
    *current = scale;
    Ok(())
}

struct Request<'a> {
    protocol_version: u64,
    bridge_generation: u64,
    request_id: &'a str,
    session_id: Option<&'a str>,
    command: &'a str,
    payload: &'a Value,
}

impl<'a> Request<'a> {
    fn parse(input: &'a Value) -> Option<Self> {
        let obj = input.as_object()?;
        if obj.len() != 6 { return None; }
        let session = obj.get("sessionId")?;
        Some(Self {
            protocol_version: obj.get("protocolVersion")?.as_u64()?,
            bridge_generation: obj.get("bridgeGeneration")?.as_u64()?,
            request_id: obj.get("requestId")?.as_str()?,
            session_id: if session.is_null() { None } else { Some(session.as_str()?) },
            command: obj.get("command")?.as_str()?,
            payload: obj.get("payload")?,
        })
    }
}

pub struct ToolsHost {
    input: Option<GameInput>,
    panel_ui: PanelUi,
    toolbar: Toolbar,
    pub parent: Arc<Window>,
    ready: u64,
    last_request: u64,
    session: Option<Option<i64>>,
    event_sequence: u64,
    background_revision: u32,
    visual_morph_revision: u64,
    visual_spine_generation: Option<u64>,
    backpack_list_effects_simplified: bool,
    next_native_auto_sample: Instant,
    window_scale_path: PathBuf,
    window_scale: f64,
    min_toolbar_height: u32,
    frame_rate_path: PathBuf,
    changed_frame_rate: Option<u16>,
    bitmap_upscale: BitmapUpscale,
    bitmap_upscale_path: PathBuf,
    rcas_preset: RcasPreset,
    rcas_preset_path: PathBuf,
    services: ToolsService,
    lineups: crate::wx_features::lineups::Lineups,
    features: Features,
    game_ui: GameUi,
    workshop: WorkshopRunner,
}

// winit combines WM_ACTIVATE and WM_SETFOCUS for top-level focus notifications.
// WS_CHILD receives WM_SETFOCUS directly, including transitions to the tool WebView.
struct GameInput {
    window: Arc<Window>,
    proxy: Box<EventLoopProxy<RuffleEvent>>,
    keys: Vec<KeyDescriptor>,
    buttons: Vec<MouseButton>,
}

fn hwnd(window: &Window) -> HWND {
    let RawWindowHandle::Win32(handle) = window.window_handle().expect("live game child").as_raw() else { unreachable!() };
    handle.hwnd.get() as HWND
}

struct Toolbar {
    bar: HWND,
    button: HWND,
    font: HFONT,
    dpi: u32,
    proxy: Box<EventLoopProxy<RuffleEvent>>,
}

unsafe extern "system" fn toolbar_event(window: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, data: usize) -> LRESULT {
    let event = if msg == WM_COMMAND && (w & 0xffff) == 1 && (w >> 16) == BN_CLICKED as usize {
        Some(RuffleEvent::WxOpenPanel)
    } else if msg == WM_KEYDOWN && w == windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_F8 as usize {
        if l & (1 << 30) != 0 { return 0; }
        Some(RuffleEvent::WxTogglePanel)
    } else {
        None
    };
    if let Some(event) = event {
        let proxy = unsafe { &*(data as *const EventLoopProxy<RuffleEvent>) };
        let _ = proxy.send_event(event);
        return 0;
    }
    unsafe { DefSubclassProc(window, msg, w, l) }
}

impl Toolbar {
    fn new(parent: &Window, proxy: EventLoopProxy<RuffleEvent>) -> anyhow::Result<Self> {
        use std::ptr::null_mut;
        let owner = hwnd(parent);
        let instance = unsafe { GetWindowLongPtrW(owner, GWLP_HINSTANCE) } as _;
        let bar = unsafe { CreateWindowExW(0, w!("STATIC"), w!(""), WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
            0, 0, 1, 1, owner, null_mut(), instance, null_mut()) };
        anyhow::ensure!(!bar.is_null(), "Unable to create player toolbar");
        let button = unsafe { CreateWindowExW(0, w!("BUTTON"), w!("功能面板"), WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            0, 0, 1, 1, bar, 1usize as _, instance, null_mut()) };
        let toolbar = Self { bar, button, font: null_mut(), dpi: 0, proxy: Box::new(proxy) };
        anyhow::ensure!(!button.is_null(), "Unable to create tools button");
        let id = &*toolbar.proxy as *const _ as usize;
        for window in [bar, button] {
            anyhow::ensure!(unsafe { SetWindowSubclass(window, Some(toolbar_event), id, id) } != 0,
                "Unable to handle tools button");
        }
        Ok(toolbar)
    }

    fn layout(&mut self, width: u32, height: u32, scale: f64) {
        let dpi = (96.0 * scale).round() as u32;
        let px = |value: f64| (value * scale).round() as i32;
        unsafe {
            if self.dpi != dpi {
                self.dpi = dpi;
                let mut metrics = NONCLIENTMETRICSW::default();
                metrics.cbSize = std::mem::size_of_val(&metrics) as u32;
                if SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS, metrics.cbSize, (&mut metrics as *mut NONCLIENTMETRICSW).cast(), 0, dpi) != 0 {
                    let font = CreateFontIndirectW(&metrics.lfMessageFont);
                    if !font.is_null() {
                        SendMessageW(self.button, WM_SETFONT, font as usize, 1);
                        if !self.font.is_null() { DeleteObject(self.font); }
                        self.font = font;
                    }
                }
            }
            MoveWindow(self.bar, 0, 0, width as i32, height as i32, 1);
            MoveWindow(self.button, px(6.0), px(4.0), px(100.0), px(28.0), 1);
        }
    }
}

impl Drop for Toolbar {
    fn drop(&mut self) {
        let id = &*self.proxy as *const _ as usize;
        unsafe {
            for window in [self.button, self.bar] {
                if !window.is_null() { RemoveWindowSubclass(window, Some(toolbar_event), id); }
            }
            DestroyWindow(self.bar);
            if !self.font.is_null() { DeleteObject(self.font); }
        }
    }
}

unsafe extern "system" fn child_focus(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, data: usize) -> LRESULT {
    if msg == WM_SETFOCUS || msg == WM_KILLFOCUS {
        // GameInput owns the boxed proxy until the subclass is removed.
        let proxy = unsafe { &*(data as *const EventLoopProxy<RuffleEvent>) };
        let _ = proxy.send_event(RuffleEvent::WxGameFocus(msg == WM_SETFOCUS));
    }
    unsafe { DefSubclassProc(hwnd, msg, w, l) }
}

impl Drop for GameInput {
    fn drop(&mut self) {
        let id = &*self.proxy as *const _ as usize;
        unsafe { RemoveWindowSubclass(hwnd(&self.window), Some(child_focus), id); }
    }
}

impl Drop for ToolsHost {
    fn drop(&mut self) {
        unsafe { RemoveWindowSubclass(hwnd(&self.parent), Some(parent_sizing), SIZING_SUBCLASS); }
    }
}

impl ToolsHost {
    pub fn new(event_loop: &ActiveEventLoop, proxy: EventLoopProxy<RuffleEvent>, root: PathBuf,
               attributes: WindowAttributes) -> anyhow::Result<Self> {
        let features_root = features_directory(&root)?;
        let parent = Arc::new(event_loop.create_window(attributes.clone()
            .with_clip_children(true)
            .with_title("奥拉星 · WX 播放器"))?);
        let min_toolbar_height = toolbar_height(parent.scale_factor());
        parent.set_min_inner_size(Some(PhysicalSize::new(480, 280 + min_toolbar_height)));
        let window_scale = saved_window_scale(&root);
        apply_window_scale(&parent, window_scale, TOOLBAR_HEIGHT)?;
        anyhow::ensure!(unsafe { SetPropW(hwnd(&parent), w!("AolaRuffleWindowRole"), 1usize as _) } != 0,
            "Unable to mark player window role");
        let toolbar = Toolbar::new(&parent, proxy.clone())?;
        let instance = unsafe { GetWindowLongPtrW(hwnd(&parent), GWLP_HINSTANCE) } as usize;
        let panel_ui = PanelUi::new(root.join("wx-webview"), instance, proxy)?;
        anyhow::ensure!(unsafe { SetWindowSubclass(hwnd(&parent), Some(parent_sizing), SIZING_SUBCLASS, 0) } != 0,
            "Unable to constrain WX player resizing");
        Ok(Self { input: None, panel_ui, toolbar, parent,
            window_scale_path: root.join(WINDOW_SCALE_FILE), window_scale, min_toolbar_height,
            ready: 0, last_request: 0, session: None, event_sequence: 0,
            background_revision: 0, visual_morph_revision: 0, visual_spine_generation: None, backpack_list_effects_simplified: false,
            services: ToolsService::new(root.clone()),
            next_native_auto_sample: Instant::now(),
            bitmap_upscale: saved_bitmap_upscale(&root),
            bitmap_upscale_path: root.join(BITMAP_UPSCALE_FILE),
            rcas_preset: saved_rcas_preset(&root),
            rcas_preset_path: root.join(RCAS_SHARPNESS_FILE),
            frame_rate_path: root.join(FRAME_RATE_FILE), changed_frame_rate: None,
            lineups: crate::wx_features::lineups::Lineups::new(features_root.clone()),
            game_ui: GameUi::new(features_root.clone()),
            features: Features::new(features_root), workshop: WorkshopRunner::default() })
    }

    pub fn child_attributes(&self, attributes: WindowAttributes) -> anyhow::Result<WindowAttributes> {
        let handle = self.parent.window_handle()?.as_raw();
        let size = self.parent.inner_size();
        let bar = toolbar_height(self.parent.scale_factor());
        // App keeps this parent alive until after the child GUI, surface and PlayerController are dropped.
        Ok(unsafe { attributes.with_parent_window(Some(handle)) }
            .with_position(PhysicalPosition::new(0, bar as i32))
            .with_inner_size(PhysicalSize::new(size.width, size.height.saturating_sub(bar).max(1)))
            .with_decorations(false).with_resizable(false).with_skip_taskbar(true)
            .with_min_inner_size(PhysicalSize::new(1, 1)).with_clip_children(true))
    }

    pub fn attach_game(&mut self, window: Arc<Window>, proxy: EventLoopProxy<RuffleEvent>) -> anyhow::Result<()> {
        let input = GameInput { window, proxy: Box::new(proxy), keys: Vec::new(), buttons: Vec::new() };
        let id = &*input.proxy as *const _ as usize;
        // Registration and drop occur on the winit owner thread, while the HWND is alive.
        anyhow::ensure!(unsafe { SetWindowSubclass(hwnd(&input.window), Some(child_focus), id, id) } != 0,
            "Unable to track native game focus");
        self.input = Some(input);
        Ok(())
    }

    pub fn track_input(&mut self, event: &WindowEvent) {
        let Some(input) = &mut self.input else { return };
        match event {
            WindowEvent::KeyboardInput { event, .. } => {
                let key = crate::util::winit_input_to_ruffle_key_descriptor(event);
                input.keys.retain(|held| held.physical_key != key.physical_key);
                if event.state == ElementState::Pressed { input.keys.push(key); }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                input.buttons.retain(|b| b != button);
                if *state == ElementState::Pressed {
                    unsafe { SetFocus(hwnd(&input.window)); }
                    input.buttons.push(*button);
                }
            }
            _ => {}
        }
    }

    pub fn focus_changed(&mut self, player: &PlayerController, focused: bool, pos: (f64, f64)) {
        let Some(input) = &mut self.input else { return };
        if !focused {
            for key in input.keys.drain(..) { player.handle_event(PlayerEvent::KeyUp { key }); }
            for b in input.buttons.drain(..) {
                use ruffle_core::events::MouseButton as Button;
                let button = match b {
                    MouseButton::Left => Button::Left, MouseButton::Middle => Button::Middle,
                    MouseButton::Right => Button::Right, _ => Button::Unknown,
                };
                player.handle_event(PlayerEvent::MouseUp { x:pos.0, y:pos.1, button });
            }
        }
        player.handle_event(if focused { PlayerEvent::FocusGained } else { PlayerEvent::FocusLost });
    }

    pub fn layout(&mut self, game: &Window) {
        let scale = self.parent.scale_factor();
        let fullscreen = self.parent.fullscreen().is_some();
        let toolbar = toolbar_height(scale);
        if !fullscreen && toolbar != self.min_toolbar_height {
            self.min_toolbar_height = toolbar;
            self.parent.set_min_inner_size(Some(PhysicalSize::new(480, 280 + toolbar)));
        }
        let size = self.parent.inner_size();
        if size.width == 0 || size.height == 0 || self.parent.is_minimized() == Some(true) { return; }
        unsafe { ShowWindow(self.toolbar.bar, if fullscreen { SW_HIDE } else { SW_SHOWNA }); }
        let bar = if fullscreen { 0 } else {
            let bar = toolbar.min(size.height.saturating_sub(1));
            self.toolbar.layout(size.width, bar, scale);
            bar
        };
        unsafe { MoveWindow(hwnd(game), 0, bar as i32, size.width as i32, (size.height - bar) as i32, 1); }
    }

    pub fn exit_fullscreen(&mut self, game: &Window, player: &PlayerController) {
        self.parent.set_fullscreen(None);
        self.layout(game);
        game.request_redraw();
        if let Some(mut movie) = player.get() { movie.set_fullscreen(false); }
    }

    fn set_window_scale(&mut self, scale: f64, game: &Window, player: &PlayerController) -> Result<Value, String> {
        // Leaving fullscreen reveals winit's saved normal rectangle and maximized state.
        let was_minimized = self.parent.is_minimized() == Some(true);
        let fullscreen = self.parent.fullscreen();
        self.parent.set_fullscreen(None);
        let result = resize_windowed(hwnd(&self.parent), &mut self.window_scale, &self.window_scale_path, scale);
        if result.is_err() {
            if fullscreen.is_some() {
                self.parent.set_fullscreen(fullscreen);
                if was_minimized { self.parent.set_minimized(true); }
            }
        } else if fullscreen.is_some() && let Some(mut movie) = player.get() {
            movie.set_fullscreen(false);
        }
        self.layout(game);
        game.request_redraw();
        result?;
        let size = game.inner_size();
        Ok(json!({"windowScale":scale,"viewport":{"width":size.width,"height":size.height}}))
    }

    pub fn open(&self) {
        self.panel_ui.send(PanelCommand::Open);
    }

    pub fn toggle(&self) {
        self.panel_ui.send(PanelCommand::Toggle);
    }

    pub fn focus_game(&self, game: &Window) {
        if self.parent.is_minimized() != Some(true) {
            self.parent.focus_window();
            unsafe { SetFocus(hwnd(game)); }
        }
    }

    pub fn page_ready(&mut self, generation: u64) {
        if generation == 0 || generation != self.panel_ui.generation() || generation == self.ready { return; }
        self.ready = generation;
        self.last_request = 0;
        self.panel_ui.send(PanelCommand::Ready(generation));
    }

    fn session_name(session: Option<i64>) -> String {
        session.map_or_else(|| "idle".into(), |id| format!("game-{id}"))
    }

    pub fn sync_session(&mut self, player: &PlayerController) {
        let current = player.session_id();
        self.game_ui.sync(player);
        let now = Instant::now();
        if now >= self.next_native_auto_sample {
            self.next_native_auto_sample = now + Duration::from_millis(250);
            if let Some(mut movie) = player.get() && movie.battle_input_waiting() {
                Self::native_auto_result(&mut movie, "getNativeAutoBattle", None);
            }
        }
        let revision = crate::wx_features::background::revision();
        if revision != self.background_revision {
            if let Some(mut movie) = player.get() {
                movie.try_call_internal_interface("aolaRefreshBattleBackground", []);
                self.background_revision = revision;
            }
        }
        let visual_revision = ruffle_core::wx_observer::morph_rule_snapshot().revision;
        let spine_generation = ruffle_core::aola_h5_pet::generation();
        if (visual_revision != self.visual_morph_revision
            || spine_generation != self.visual_spine_generation)
            && !crate::wx_services::in_battle()
            && let Some(mut movie) = player.get()
        {
            movie.try_call_internal_interface("onAolaWxVisualRefresh", []);
            self.visual_morph_revision = visual_revision;
            self.visual_spine_generation = spine_generation;
        }
        let simplify_list = crate::wx_features::backpack_list_effects_simplified();
        if simplify_list != self.backpack_list_effects_simplified && let Some(mut movie) = player.get() {
            movie.try_call_internal_interface("onAolaWxBackpackListEffectsRefresh", []);
            self.backpack_list_effects_simplified = simplify_list;
        }
        if self.session != Some(current) {
            self.lineups.reset();
            self.workshop = WorkshopRunner::default();
        }
        self.lineups.tick(player,crate::wx_services::in_battle);
        if self.session == Some(current) { return; }
        self.session = Some(current);
        if crate::aola_host::enabled() && let Some(mut movie) = player.get() {
            apply_bitmap_upscale(&mut movie, self.bitmap_upscale);
        }
        if let Some(rate) = self.changed_frame_rate && let Some(mut movie) = player.get() {
            movie.set_forced_frame_rate(rate);
        }
        if let Some(input) = &mut self.input {
            input.keys.clear();
            input.buttons.clear();
        }
        let id = Self::session_name(current);
        self.services.set_session(&id);
        self.features.set_session(&id);
        if self.ready > 0 && self.ready == self.panel_ui.generation() {
            self.event_sequence += 1;
            self.deliver(&json!({"protocolVersion":1,"kind":"event","event":"session.changed","seq":self.event_sequence,
                "bridgeGeneration":self.ready,"sessionId":id,"payload":{"sessionId":id}}));
        }
    }

    pub fn stop(&mut self) {
        self.ready = 0;
        self.workshop = WorkshopRunner::default();
        self.panel_ui.shutdown();
        self.lineups.reset();
        self.services.set_session("idle");
        self.features.set_session("idle");
    }

    fn deliver(&self, value: &Value) {
        self.panel_ui.send(PanelCommand::DeliverJson(self.ready, value.to_string()));
    }

    fn snapshot(&self, player: &PlayerController, game: &Window, session: &str) -> Value {
        let state = player.get().map(|p| (p.is_playing(), p.performance_stats().frames, p.base_frame_rate()));
        let playing = state.map(|s| s.0);
        let mut capabilities = json!({});
        for name in ["session.pause","session.resume","session.frameRate.set","panel.hide","panel.reload","battle.auto.read","battle.auto.set",
            "game.panels","game.panel.open","theme.read","theme.apply","workshop.readOwnBag","lineups.read","lineups.template","lineups.inspect","lineups.refresh","lineups.save","lineups.restore"] {
            let available = matches!(name,"panel.hide"|"panel.reload"|"game.panels") || playing.is_some();
            capabilities[name] = json!({"available":available,"reason":if available {""} else {"游戏尚未载入"}});
        }
        let workshop_ready = playing.is_some() && Self::workshop_ready(player);
        capabilities["workshop.start"] = json!({"available":workshop_ready,
            "reason":if workshop_ready {""} else {"游戏 Socket 尚未就绪"}});
        for name in ["workshop.stop", "workshop.status", "window.scale.set"] {
            capabilities[name] = json!({"available":true,"reason":""});
        }
        if crate::aola_host::enabled() {
            for name in ["render.upscale.set", "render.rcas.set"] {
                capabilities[name] = json!({"available":true,"reason":""});
            }
        }
        for additional in [self.services.capabilities(), self.features.capabilities()] {
            if let Some(items) = additional.as_object() {
                capabilities.as_object_mut().unwrap().extend(items.clone());
            }
        }
        let size = game.inner_size();
        let patch_mismatches: Vec<_> = ruffle_core::wx_observer::patch_version_mismatches().into_iter()
            .map(|item| json!({"resource":item.resource,"officialVersion":item.official_version,"localVersion":item.local_version}))
            .collect();
        json!({"sessionId":session,"hasMovie":playing.is_some(),"playing":playing.unwrap_or(false),
            "logicalFrames":state.map(|s| s.1),"targetFps":state.map(|s| s.2),
            "bitmapUpscale":self.bitmap_upscale.as_setting(),"rcasSharpness":self.rcas_preset.as_str(),
            "windowScale":self.window_scale,"fullscreen":self.parent.fullscreen().is_some(),
            "workshopRunning":self.workshop.is_running(),
            "patchVersionMismatches":patch_mismatches,
            "viewport":{"width":size.width,"height":size.height},"capabilities":capabilities,
            "coreBuild":concat!("Ruffle ",env!("CARGO_PKG_VERSION"))})
    }

    fn native_auto_result(
        movie: &mut ruffle_core::Player,
        callback: &str,
        arg: Option<ruffle_core::external::Value>,
    ) -> Option<ruffle_core::external::Value> {
        use ruffle_core::external::Value as Flash;
        let result = movie.try_call_internal_interface(callback, arg);
        let enabled = matches!(&result, Some(Flash::Object(state)) if state.get("enabled") == Some(&Flash::Bool(true)));
        movie.set_battle_native_auto_enabled(enabled);
        result
    }

    fn native_auto(player: &PlayerController, command: &str, payload: &Value) -> Result<Value, String> {
        use ruffle_core::external::Value as Flash;
        let (callback, arg) = if command == "battle.auto.set" {
            let enabled = payload["enabled"].as_bool().ok_or("InvalidArguments: expected enabled")?;
            ("setNativeAutoBattle", Some(Flash::Bool(enabled)))
        } else { ("getNativeAutoBattle", None) };
        if let Some(Flash::Object(result)) = player.get().and_then(|mut p| Self::native_auto_result(&mut p, callback, arg)) {
            if let Some(Flash::String(status)) = result.get("status") {
                let enabled = match result.get("enabled") { Some(Flash::Bool(flag)) => Some(*flag), _ => None };
                let changed = matches!(result.get("changed"), Some(Flash::Bool(true)));
                return Ok(json!({"status":status,"enabled":enabled,"changed":changed}));
            }
        }
        Ok(json!({"status":"unavailable","enabled":null,"changed":false}))
    }

    fn workshop_ready(player: &PlayerController) -> bool {
        use ruffle_core::external::Value as Flash;
        matches!(player.get().and_then(|mut p| p.try_call_internal_interface("onAolaWorkshopReady", [])),
            Some(Flash::Bool(true)))
    }

    pub fn tick_workshop(&mut self, player: &PlayerController) -> Option<Instant> {
        use ruffle_core::external::Value as Flash;
        if self.session != Some(player.session_id()) {
            self.workshop = WorkshopRunner::default();
            return None;
        }
        if !self.workshop.is_running() { return None; }
        self.workshop.tick(Instant::now(), crate::wx_services::in_battle(), |step| {
            let result = player.get().and_then(|mut movie| movie.try_call_internal_interface(
                "onAolaWorkshopSend", [Flash::String(step.to_string())],
            ));
            let Some(Flash::String(text)) = result else { return Err("游戏发包入口尚未就绪".into()); };
            let reply: Value = serde_json::from_str(&text).map_err(|_| "无法读取游戏发送结果")?;
            if reply["ok"] == true { return Ok(()); }
            Err(match reply["reason"].as_str() {
                Some("SocketUnavailable") => "游戏发包入口尚未就绪",
                Some("NotConnected") => "游戏 Socket 已断开",
                Some("InvalidPayload") => "游戏拒绝了发送参数",
                _ => "游戏发送失败",
            }.into())
        });
        self.workshop.next_wake()
    }

    pub fn request(&mut self, generation: u64, body: &str, player: &PlayerController, gui: &GuiController) {
        let game = gui.window();
        self.panel_ui.request_received(body.len());
        if generation == 0 || generation != self.ready || generation != self.panel_ui.generation() { return; }
        let Ok(input) = serde_json::from_str::<Value>(body) else { return };
        let Some(req) = Request::parse(&input) else { return };
        if req.bridge_generation != generation { return; }
        let Some(seq) = req.request_id.strip_prefix("ui-").and_then(|n| n.parse::<u64>().ok()) else { return };
        if seq <= self.last_request { return; }
        self.last_request = seq;
        self.sync_session(player);
        let session = Self::session_name(player.session_id());
        let result = if req.protocol_version != 1 {
            Err("UnsupportedProtocolVersion".into())
        } else if (body.len() > MAX_REQUEST_BYTES && req.command != "morph.models.importPoster") || !req.payload.is_object() {
            Err("InvalidArguments".into())
        } else if req.command != "app.snapshot" && req.session_id != Some(session.as_str()) {
            Err("StaleContext".into())
        } else { match req.command {
            "app.snapshot" => Ok(self.snapshot(player, game, &session)),
            "render.upscale.set" if crate::aola_host::enabled() =>
                save_bitmap_upscale(&mut self.bitmap_upscale, &self.bitmap_upscale_path, req.payload).map(|()| {
                    if let Some(mut movie) = player.get() {
                        apply_bitmap_upscale(&mut movie, self.bitmap_upscale);
                        movie.render();
                    }
                    game.request_redraw();
                    json!({"bitmapUpscale":self.bitmap_upscale.as_setting()})
                }),
            "render.rcas.set" if crate::aola_host::enabled() =>
                save_rcas_preset(&mut self.rcas_preset, &self.rcas_preset_path, req.payload).map(|()| {
                    gui.set_rcas_sharpness(self.rcas_preset.sharpness());
                    game.request_redraw();
                    json!({"rcasSharpness":self.rcas_preset.as_str()})
                }),
            "window.scale.set" => req.payload["scale"].as_f64().filter(|&s| valid_window_scale(s))
                .ok_or_else(|| "InvalidArguments: expected 1.25, 1.5 or 1.75".to_string())
                .and_then(|scale| self.set_window_scale(scale, game, player)),
            "session.pause" | "session.resume" => player.get().map(|mut p| {
                p.set_is_playing(req.command == "session.resume");
                json!({"playing":p.is_playing()})
            }).ok_or_else(|| "NotInGame".to_string()),
            "session.frameRate.set" => (|| {
                let rate = req.payload["targetFps"].as_u64().and_then(panel_frame_rate)
                    .ok_or("InvalidArguments: expected 60, 90 or 120 FPS")?;
                let mut movie = player.get().ok_or("NotInGame")?;
                crate::aoqi_storage::atomic_write(&self.frame_rate_path, rate.to_string().as_bytes())?;
                movie.set_forced_frame_rate(rate);
                self.changed_frame_rate = Some(rate);
                Ok(json!({"targetFps": movie.base_frame_rate()}))
            })(),
            "panel.hide" | "panel.reload" => Ok(json!({})),
            "battle.auto.read" | "battle.auto.set" => Self::native_auto(player, req.command, req.payload),
            "workshop.start" if Self::workshop_ready(player) => self.workshop.start(req.payload, Instant::now()),
            "workshop.start" => Err("NotReady: 游戏 Socket 尚未就绪".into()),
            "workshop.stop" => Ok(self.workshop.stop()),
            "workshop.status" => Ok(self.workshop.status()),
            "workshop.readOwnBag" => crate::wx_features::workshop::validate(req.payload).and_then(|script| {
                if script["canReadOwnBag"]!=true { return Err("InvalidArguments: 此文本没有单一的自身背包读取操作".into()); }
                self.lineups.command("lineups.refresh",&json!({}),player,crate::wx_services::in_battle())
                    .unwrap_or_else(||Err("UnsupportedCapability".into()))
            }),
            name @ ("game.panels" | "game.panel.open" | "theme.read" | "theme.apply") =>
                self.game_ui.command(player,name,req.payload).unwrap_or_else(|| Err("UnsupportedCapability".into())),
            name @ ("lineups.read" | "lineups.template" | "lineups.inspect" | "lineups.refresh" | "lineups.save" | "lineups.restore") =>
                self.lineups.command(name,req.payload,player,crate::wx_services::in_battle()).unwrap_or_else(|| Err("UnsupportedCapability".into())),
            name => self.services.command(name, req.payload)
                .or_else(|| self.features.command(name, req.payload))
                .unwrap_or_else(|| Err("UnsupportedCapability".into())),
        }};
        let success = result.is_ok();
        if success && req.command == "settings.patch" && req.payload["values"].get("battleInputNormalFps").is_some()
            && let Some(mut movie) = player.get()
        {
            movie.apply_dynamic_frame_rate();
        }
        let mut response = json!({"protocolVersion":1,"kind":"response","requestId":req.request_id,
            "sessionId":session,"bridgeGeneration":generation,"ok":success});
        match result {
            Ok(value) => response["result"] = value,
            Err(message) => {
                let code = message.split_once(':').map_or(message.as_str(), |(code, _)| code);
                response["error"] = json!({"code":code,"message":message});
            }
        }
        self.deliver(&response);
        if success {
            match req.command {
                "panel.hide" => self.panel_ui.send(PanelCommand::Hide),
                "panel.reload" => self.panel_ui.send(PanelCommand::Reload),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_render_presets_use_file_then_environment_then_off() {
        // Run with a controlled environment without mutating this multithreaded test process.
        const CASE: &str = "WX_TEST_RENDER_PRESET_CASE";
        let Ok(case) = std::env::var(CASE) else {
            for case in ["absent", "configured"] {
                let mut child = std::process::Command::new(std::env::current_exe().expect("test binary"));
                child.args(["--exact", "wx_host::tests::saved_render_presets_use_file_then_environment_then_off"])
                    .env(CASE, case).env_remove("AOQI_BITMAP_UPSCALE").env_remove("AOLA_BLIT_RCAS");
                if case == "configured" {
                    child.env("AOQI_BITMAP_UPSCALE", "easu").env("AOLA_BLIT_RCAS", "medium");
                }
                let output = child.output().expect("isolated settings test");
                assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
            }
            return;
        };
        let root = std::env::temp_dir().join(format!("wx-render-presets-{}", std::process::id()));
        fs::create_dir(&root).expect("settings directory");
        let fallback = if case == "configured" { (BitmapUpscale::Easu, RcasPreset::Medium) }
                       else { (BitmapUpscale::Off, RcasPreset::Off) };
        let load = || (saved_bitmap_upscale(&root), saved_rcas_preset(&root));
        assert_eq!(load(), fallback);
        fs::write(root.join(BITMAP_UPSCALE_FILE), "bad").expect("write corrupt preset");
        fs::write(root.join(RCAS_SHARPNESS_FILE), "bad").expect("write corrupt preset");
        assert_eq!(load(), fallback);
        for (raw, mode) in [(" OFF ", BitmapUpscale::Off), ("0", BitmapUpscale::Off),
            ("pixel", BitmapUpscale::PixelArt), ("pixel-art", BitmapUpscale::PixelArt),
            ("1", BitmapUpscale::PixelArt), ("2", BitmapUpscale::Easu), ("easu", BitmapUpscale::Easu)] {
            fs::write(root.join(BITMAP_UPSCALE_FILE), raw).expect("write preset fixture");
            assert_eq!(saved_bitmap_upscale(&root), mode);
        }
        for (raw, preset, strength) in [("off", RcasPreset::Off, 0.0), (" low ", RcasPreset::Low, 0.25),
                                         ("medium", RcasPreset::Medium, 0.5)] {
            fs::write(root.join(RCAS_SHARPNESS_FILE), raw).expect("write preset fixture");
            assert_eq!(saved_rcas_preset(&root), preset);
            assert_eq!(preset.sharpness(), strength);
        }
        fs::remove_dir_all(root).expect("remove test settings");
    }

    #[test]
    fn render_ipc_accepts_only_canonical_presets_and_commits_after_write() {
        let root = std::env::temp_dir().join(format!("wx-render-ipc-{}", std::process::id()));
        fs::create_dir(&root).expect("settings directory");
        let (mut mode, mut preset) = (BitmapUpscale::Off, RcasPreset::Off);
        let bitmap_path = root.join(BITMAP_UPSCALE_FILE);
        let rcas_path = root.join(RCAS_SHARPNESS_FILE);
        save_bitmap_upscale(&mut mode, &bitmap_path, &json!({"mode":"pixel"})).expect("save canonical pixel preset");
        save_rcas_preset(&mut preset, &rcas_path, &json!({"preset":"low"})).expect("save canonical low preset");
        for value in [json!(null), json!(1), json!("1"), json!("pixel-art"), json!(" medium "), json!("OFF")] {
            assert!(save_bitmap_upscale(&mut mode, &bitmap_path, &json!({"mode":value})).expect_err("noncanonical preset must be rejected").starts_with("InvalidArguments"));
            assert!(save_rcas_preset(&mut preset, &rcas_path, &json!({"preset":value})).expect_err("noncanonical preset must be rejected").starts_with("InvalidArguments"));
        }
        // Replacing a directory with a settings file fails, including on Windows.
        assert!(save_bitmap_upscale(&mut mode, &root, &json!({"mode":"easu"})).is_err());
        assert!(save_rcas_preset(&mut preset, &root, &json!({"preset":"medium"})).is_err());
        assert_eq!((mode, preset), (BitmapUpscale::PixelArt, RcasPreset::Low));
        assert_eq!(fs::read_to_string(bitmap_path).expect("read saved bitmap preset"), "pixel");
        assert_eq!(fs::read_to_string(rcas_path).expect("read saved RCAS preset"), "low");
        fs::remove_dir_all(root).expect("remove test settings");
    }

    #[test]
    fn wx_settings_migrate_once_and_keep_an_existing_destination() {
        let root = std::env::temp_dir().join(format!("aola-wx-migration-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        let previous = root.join(LEGACY_TOOLS_DIRECTORY);
        let current = root.join("wx");
        assert_eq!(features_directory(&root).unwrap(), current);
        fs::create_dir_all(previous.join("lineups")).unwrap();
        let files = [("display.json", "saved settings"), ("morph.json", "saved rules"),
            ("battle-background.jpg", "saved background"), ("lineups/plan.json", "saved lineup")];
        for (name, data) in files {
            fs::write(previous.join(name), data).unwrap();
        }
        assert_eq!(features_directory(&root).unwrap(), current);
        assert!(!previous.exists());
        for (name, data) in files {
            assert_eq!(fs::read_to_string(current.join(name)).unwrap(), data);
        }
        fs::create_dir(&previous).unwrap();
        fs::write(previous.join("display.json"), "old version").unwrap();
        assert_eq!(features_directory(&root).unwrap(), current);
        assert_eq!(fs::read_to_string(current.join("display.json")).unwrap(), "saved settings");
        assert_eq!(fs::read_to_string(previous.join("display.json")).unwrap(), "old version");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn aola_panel_frame_rate_falls_back_and_restores_saved_targets() {
        let root = std::env::temp_dir().join(format!("aola-rate-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        assert_eq!(saved_frame_rate(&root), 60.0);
        for (stored, expected) in [("90", 90.0), ("120", 120.0), ("144", 60.0), ("broken", 60.0)] {
            crate::aoqi_storage::atomic_write(&root.join(FRAME_RATE_FILE), stored.as_bytes()).unwrap();
            assert_eq!(saved_frame_rate(&root), expected);
        }
        std::fs::remove_file(root.join(FRAME_RATE_FILE)).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn wx_panel_serves_only_embedded_battle_assets() {
        use wry::http::{Method, StatusCode};

        let png = panel_response(&Method::GET, "/battle-assets/equipment/10227.png");
        assert_eq!(png.status(), StatusCode::OK);
        assert_eq!(png.headers()["Content-Type"], "image/png");
        assert!(png.body().starts_with(b"\x89PNG\r\n\x1a\n"));
        let names = panel_response(&Method::GET, "/battle-assets/names.json");
        assert_eq!(names.headers()["Content-Type"], "application/json");
        let catalog: Value = serde_json::from_slice(names.body()).unwrap();
        assert_eq!(catalog["equipment:10227"], "鹿鸣仙风王者战剑LV3");
        for path in ["/battle-assets/pet/0.png", "/battle-assets/../index.html", "/unlisted"] {
            assert_eq!(panel_response(&Method::GET, path).status(), StatusCode::NOT_FOUND);
        }
        assert_eq!(panel_response(&Method::POST, "/index.html").status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn window_scale_presets_and_corrupt_settings() {
        let root = std::env::temp_dir().join(format!("wx-scale-test-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join(WINDOW_SCALE_FILE);
        assert_eq!(saved_window_scale(&root), 1.5);
        for (stored, scale, size) in [("1.25", 1.25, (1200,700)), ("1.50\n", 1.5, (1440,840)),
            ("1.75", 1.75, (1680,980)), ("2", 1.5, (1440,840)), ("bad", 1.5, (1440,840))] {
            fs::write(&path, stored).unwrap();
            assert_eq!(saved_window_scale(&root), scale);
            assert_eq!(window_size_for_scale(scale), size);
        }
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn window_presets_fit_inside_frame_and_toolbar_in_work_area() {
        for (work, expected) in [((1920,1152),(1680,980)), ((1300,1100),(1284,749)),
            ((1920,800),(1224,714)), ((496,365),(480,280))] {
            let size = fit_game_size_in_work_area((1680,980), work, (16,40), 45, (480,280));
            assert_eq!(size, expected);
            assert_eq!(size.0 * 7, size.1 * 12);
            assert!(size.0 + 16 <= work.0 && size.1 + 85 <= work.1);
        }
    }

    #[test]
    fn small_work_area_caps_the_game_minimum_and_centers_inside_the_monitor() {
        let work = RECT { left: -800, top: 48, right: 0, bottom: 368 };
        let frame = (16, 40);
        let menu = 24;
        let game = fit_game_size_in_work_area((1440, 840), (800, 320), frame, menu, (480, 280));
        assert_eq!(game, (432, 252));
        let (width, height) = ((game.0 + frame.0) as i32, (game.1 + frame.1 + menu) as i32);
        let (x, y) = centered_origin(work, width, height);
        assert_eq!((x, y, width, height), (-624, 50, 448, 316));
        assert!(x >= work.left && y >= work.top && x + width <= work.right && y + height <= work.bottom);

        // Even if the decorations alone exhaust the monitor, keep the origin on the work area.
        assert_eq!(fit_game_size_in_work_area((1440, 840), (15, 60), frame, menu, (480, 280)), (1, 1));
        assert_eq!(centered_origin(work, 801, 325), (work.left, work.top));
    }

    #[test]
    fn standalone_menu_is_part_of_the_work_area_fit() {
        let work = (1456, 880);
        let frame = (16, 40);
        let desired = (1440, 840);
        assert_eq!(fit_game_size_in_work_area(desired, work, frame, 0, (480,280)), desired);
        // At 125% DPI a 24-DIP menu occupies 30 physical pixels.
        let (w, h) = fit_game_size_in_work_area(desired, work, frame, 30, (480,280));
        assert_eq!((w, h), (1380, 805));
        assert!(h + 30 + frame.1 <= work.1);
    }

    #[test]
    fn all_sizing_edges_keep_the_opposite_edge_or_corner_anchored() {
        for (width, height) in [(1017, 654), (50, 45)] {
            for edge in [WMSZ_LEFT, WMSZ_RIGHT, WMSZ_TOP, WMSZ_BOTTOM, WMSZ_TOPLEFT, WMSZ_TOPRIGHT,
                         WMSZ_BOTTOMLEFT, WMSZ_BOTTOMRIGHT] {
                let mut r = RECT { left: -100, top: 50, right: width - 100, bottom: height + 50 };
                let before = r;
                constrain_sizing_rect(edge, &mut r, 16, 40, 45, 480, 280);
                let (w, h) = (r.right - r.left - 16, r.bottom - r.top - 85);
                assert!(w >= 480 && h >= 280 && (w * 7 - h * 12).abs() <= 6);
                if matches!(edge, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT) {
                    assert_eq!(r.right, before.right);
                } else { assert_eq!(r.left, before.left); }
                if matches!(edge, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT) {
                    assert_eq!(r.bottom, before.bottom);
                } else { assert_eq!(r.top, before.top); }
            }
        }
    }

    #[test]
    fn both_axes_drive_corner_resizing() {
        let (fw, fh, bar) = (16, 40, 45);
        let base = RECT { left: 40, top: 70, right: 40 + 1200 + fw, bottom: 70 + 700 + fh + bar };
        for edge in [WMSZ_TOPLEFT, WMSZ_TOPRIGHT, WMSZ_BOTTOMLEFT, WMSZ_BOTTOMRIGHT] {
            let left = matches!(edge, WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT);
            let top = matches!(edge, WMSZ_TOPLEFT | WMSZ_TOPRIGHT);
            for (dx, dy) in [(96, 0), (0, 96), (-96, 0), (0, -96)] {
                let mut r = base;
                if left { r.left -= dx; } else { r.right += dx; }
                if top { r.top -= dy; } else { r.bottom += dy; }
                constrain_sizing_rect(edge, &mut r, fw, fh, bar, 480, 280);
                let (w, h) = (r.right - r.left - fw, r.bottom - r.top - fh - bar);
                assert_eq!((w - 1200).signum(), (dx + dy).signum());
                assert_eq!((h - 700).signum(), (dx + dy).signum());
                assert!((7 * w - 12 * h).abs() <= 6);
                assert!(if left { r.right == base.right } else { r.left == base.left });
                assert!(if top { r.bottom == base.bottom } else { r.top == base.top });
            }
        }
    }

    #[test]
    fn failed_window_resize_rolls_back_before_publishing_or_saving() {
        let root = std::env::temp_dir().join(format!("wx-rollback-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("timestamp").as_nanos()));
        fs::create_dir(&root).expect("settings directory");
        let path = root.join(WINDOW_SCALE_FILE);
        fs::write(&path, "1.25").expect("previous preset");
        let mut current = saved_window_scale(&root);
        let restored = std::cell::Cell::new(false);
        let result = commit_window_scale(&mut current, &path, 1.75,
            || Err(io::Error::other("simulated resize failure")), || { restored.set(true); Ok(()) });
        assert!(result.is_err() && restored.get());
        assert_eq!(current, 1.25);
        assert_eq!(fs::read_to_string(&path).expect("saved preset"), "1.25");

        restored.set(false);
        let result = commit_window_scale(&mut current, &root.join("missing").join(WINDOW_SCALE_FILE), 1.75,
            || Ok(()), || { restored.set(true); Ok(()) });
        assert!(result.is_err() && restored.get());
        assert_eq!(current, 1.25);
        assert_eq!(saved_window_scale(&root), 1.25);

        commit_window_scale(&mut current, &path, 1.75, || Ok(()), || panic!("unexpected rollback"))
            .expect("commit resized window");
        assert_eq!(current, 1.75);
        assert_eq!(saved_window_scale(&root), current);
        fs::remove_file(path).expect("remove test preference");
        fs::remove_dir(root).expect("remove test directory");
    }

    #[test]
    fn minimized_preset_updates_normal_placement_and_rolls_back_failed_persistence() {
        use std::ptr::null_mut;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
        };

        struct TestWindow(HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) { unsafe { DestroyWindow(self.0); } }
        }
        let window = TestWindow(unsafe { CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"), w!("WX preset test"), WS_OVERLAPPEDWINDOW, 20, 20, 320, 210,
            null_mut(), null_mut(), null_mut(), null_mut()) });
        assert!(!window.0.is_null(), "{}", io::Error::last_os_error());
        let normal_rect = || {
            let r = window_placement(window.0).expect("window placement").rcNormalPosition;
            (r.left, r.top, r.right, r.bottom)
        };
        let original = normal_rect();
        let root = std::env::temp_dir().join(format!("wx-minimized-scale-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("timestamp").as_nanos()));
        fs::create_dir(&root).expect("settings directory");
        let path = root.join(WINDOW_SCALE_FILE);
        fs::write(&path, "1.25").expect("previous preset");
        let mut current = saved_window_scale(&root);

        for maximized in [false, true] {
            unsafe {
                if maximized { ShowWindow(window.0, SW_SHOWMAXIMIZED); }
                ShowWindow(window.0, SW_SHOWMINNOACTIVE);
            }
            assert_ne!(unsafe { IsIconic(window.0) }, 0);
            let missing = root.join("missing").join(WINDOW_SCALE_FILE);
            assert!(resize_windowed(window.0, &mut current, &missing, 1.5).is_err());
            assert_eq!((current, saved_window_scale(&root)), (1.25, 1.25));
            assert_ne!(unsafe { IsIconic(window.0) }, 0, "rollback must re-minimize");
            assert_eq!(normal_rect(), original);
            unsafe { ShowWindow(window.0, SW_RESTORE); }
            assert_eq!(unsafe { IsZoomed(window.0) } != 0, maximized);
        }

        // Compare a preset applied from minimized/maximized with the normal-window result.
        unsafe { ShowWindow(window.0, SW_SHOWMINNOACTIVE); }
        resize_windowed(window.0, &mut current, &path, 1.5).expect("apply preset while minimized");
        assert_eq!((current, saved_window_scale(&root)), (1.5, 1.5));
        assert_eq!(unsafe { IsIconic(window.0) | IsZoomed(window.0) }, 0);
        let applied = normal_rect();
        assert_ne!(applied, original);
        unsafe { ShowWindow(window.0, SW_SHOWMINNOACTIVE); ShowWindow(window.0, SW_RESTORE); }
        assert_eq!(normal_rect(), applied);
        apply_window_scale_to_hwnd(window.0, 1.5, TOOLBAR_HEIGHT).expect("normal-window preset");
        assert_eq!(normal_rect(), applied);
        fs::remove_file(path).expect("remove preset");
        fs::remove_dir(root).expect("remove settings directory");
    }

    #[test]
    fn wx_toolbar_scales_in_physical_pixels() {
        for (scale, bar) in [(1.0,36),(1.25,45),(1.5,54),(2.0,72)] {
            assert_eq!(toolbar_height(scale), bar);
        }
    }
}
