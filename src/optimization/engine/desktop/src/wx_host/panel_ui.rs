use super::{MAX_QUEUED_REQUESTS, MAX_REQUEST_BYTES, MAX_POSTER_REQUEST_BYTES, PANEL_ORIGIN_URL, PANEL_URL, panel_response};
use crate::custom_event::RuffleEvent;
use std::io;
use std::num::NonZeroIsize;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::{
    Arc, mpsc,
    atomic::{AtomicU64, AtomicUsize, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WAIT_OBJECT_0, WPARAM};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_F8;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;
use winit::event_loop::EventLoopProxy;
use winit::raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

pub(super) enum Command {
    Open,
    Hide,
    Toggle,
    Reload,
    Ready(u64),
    DeliverJson(u64, String),
    Layout,
    Shutdown,
}

#[derive(Default)]
struct Requests {
    generation: AtomicU64,
    queued: AtomicUsize,
    queued_bytes: AtomicUsize,
}

// Winit 0.30 rejects a second EventLoop even with with_any_thread.
// A native message pump provides a separate owner thread for the HWND and WebView.
struct WakeEvent(usize);

impl WakeEvent {
    fn raw(&self) -> HANDLE { self.0 as HANDLE }
}

impl Drop for WakeEvent {
    fn drop(&mut self) { unsafe { CloseHandle(self.raw()); } }
}

struct Commands {
    sender: mpsc::Sender<Command>,
    wake: Arc<WakeEvent>,
}

impl Commands {
    fn send(&self, command: Command) {
        if self.sender.send(command).is_ok() {
            unsafe { SetEvent(self.wake.raw()); }
        }
    }
}

pub(super) struct PanelUi {
    commands: Arc<Commands>,
    requests: Arc<Requests>,
    thread: Option<JoinHandle<()>>,
    finished: mpsc::Receiver<()>,
}

impl PanelUi {
    pub(super) fn new(root: PathBuf, instance: usize, game: EventLoopProxy<RuffleEvent>) -> anyhow::Result<Self> {
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        if event.is_null() { return Err(io::Error::last_os_error().into()); }
        let (sender, queue) = mpsc::channel();
        let commands = Arc::new(Commands { sender, wake: Arc::new(WakeEvent(event as usize)) });
        let notifier = commands.clone();
        let requests = Arc::new(Requests::default());
        let callback_state = requests.clone();
        let (ready, startup) = mpsc::sync_channel(1);
        let (finished, finished_rx) = mpsc::channel();
        let thread = thread::Builder::new().name("wx-panel-ui".into()).spawn(move || {
            let _lifetime = finished;
            let window = match create_panel_window(instance as HINSTANCE, &notifier) {
                Ok(window) => window,
                Err(error) => {
                    let _ = ready.send(Err(error.to_string()));
                    return;
                }
            };
            if ready.send(Ok(())).is_err() { return; }
            let mut panel = PanelWindow {
                web: None,
                context: WebContext::new(Some(root)),
                window,
                game,
                requests: callback_state,
                visible: false,
                shown: false,
            };
            panel.run(&notifier.wake, queue);
        })?;
        startup.recv_timeout(Duration::from_secs(2))?.map_err(anyhow::Error::msg)?;
        Ok(Self { commands, requests, thread: Some(thread), finished: finished_rx })
    }

    pub(super) fn send(&self, command: Command) {
        self.commands.send(command);
    }

    pub(super) fn generation(&self) -> u64 {
        self.requests.generation.load(Ordering::Acquire)
    }

    pub(super) fn request_received(&self, size: usize) {
        self.requests.queued_bytes.fetch_sub(size, Ordering::Relaxed);
        self.requests.queued.fetch_sub(1, Ordering::Relaxed);
    }

    pub(super) fn shutdown(&mut self) {
        let Some(thread) = self.thread.take() else { return };
        self.send(Command::Shutdown);
        if self.finished.recv_timeout(Duration::from_millis(300)) == Err(mpsc::RecvTimeoutError::Timeout) {
            tracing::warn!("WX panel shutdown exceeded 300 ms");
        } else {
            let _ = thread.join();
        }
    }
}

impl Drop for PanelUi {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct NativeWindow(HWND);

impl HasWindowHandle for NativeWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let handle = Win32WindowHandle::new(NonZeroIsize::new(self.0 as isize).ok_or(HandleError::Unavailable)?);
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

impl Drop for NativeWindow {
    fn drop(&mut self) { unsafe { DestroyWindow(self.0); } }
}

const STYLE: WINDOW_STYLE = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;

fn outer_size(width: i32, height: i32, dpi: u32) -> (i32, i32) {
    let dpi = dpi.max(96);
    let mut rect = RECT { left: 0, top: 0, right: width * dpi as i32 / 96, bottom: height * dpi as i32 / 96 };
    unsafe { AdjustWindowRectExForDpi(&mut rect, STYLE, 0, 0, dpi); }
    (rect.right - rect.left, rect.bottom - rect.top)
}

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // The userdata only sends commands. Wry initialization can reenter the
    // window procedure while the event loop has a mutable borrow of PanelWindow.
    if msg == WM_NCCREATE {
        let init = unsafe { &*(lparam as *const CREATESTRUCTW) };
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, init.lpCreateParams as isize); }
    }
    let notifier = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Commands).as_ref() };
    match msg {
        WM_CLOSE => {
            if let Some(notifier) = notifier { notifier.send(Command::Hide); }
            return 0;
        }
        WM_KEYDOWN if wparam == VK_F8 as usize && lparam & (1 << 30) == 0 => {
            if let Some(notifier) = notifier { notifier.send(Command::Hide); }
            return 0;
        }
        WM_SIZE => {
            if let Some(notifier) = notifier { notifier.send(Command::Layout); }
        }
        WM_DPICHANGED => {
            let rect = unsafe { &*(lparam as *const RECT) };
            unsafe {
                SetWindowPos(hwnd, null_mut(), rect.left, rect.top, rect.right - rect.left,
                    rect.bottom - rect.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            return 0;
        }
        WM_GETMINMAXINFO => {
            let bounds = unsafe { &mut *(lparam as *mut MINMAXINFO) };
            let (width, height) = outer_size(440, 360, unsafe { GetDpiForWindow(hwnd) });
            bounds.ptMinTrackSize.x = width;
            bounds.ptMinTrackSize.y = height;
            return 0;
        }
        WM_NCDESTROY => unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0); },
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn create_panel_window(instance: HINSTANCE, notifier: &Commands) -> anyhow::Result<NativeWindow> {
    let class = WNDCLASSW {
        lpfnWndProc: Some(panel_proc),
        hInstance: instance,
        hIcon: unsafe { LoadIconW(instance, 1usize as _) },
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        lpszClassName: w!("AolaWxPanelUi"),
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 { return Err(io::Error::last_os_error().into()); }
    // The default describes the entire window in physical pixels, including its frame.
    let (width, height) = (800, 1000);
    let hwnd = unsafe {
        CreateWindowExW(0, class.lpszClassName, w!("功能面板"), STYLE, CW_USEDEFAULT, CW_USEDEFAULT,
            width, height, null_mut(), null_mut(), instance, notifier as *const Commands as _)
    };
    if hwnd.is_null() { return Err(io::Error::last_os_error().into()); }
    let window = NativeWindow(hwnd);
    anyhow::ensure!(unsafe { SetPropW(hwnd, w!("AolaRuffleWindowRole"), 2usize as _) } != 0,
        "Unable to mark WX panel window role");
    Ok(window)
}

struct PanelWindow {
    // Drop the WebView and its context before destroying its native parent.
    web: Option<WebView>,
    context: WebContext,
    window: NativeWindow,
    game: EventLoopProxy<RuffleEvent>,
    requests: Arc<Requests>,
    visible: bool,
    shown: bool,
}

impl PanelWindow {
    fn ensure_web(&mut self) -> anyhow::Result<()> {
        if self.web.is_some() { return Ok(()); }
        let navigating = self.requests.clone();
        let load_proxy = self.game.clone();
        let requests = self.requests.clone();
        let proxy = self.game.clone();
        self.web = Some(WebViewBuilder::new_with_web_context(&mut self.context)
            .with_custom_protocol("wx".into(), |_, req| panel_response(req.method(), req.uri().path()))
            .with_url(PANEL_URL)
            .with_visible(false)
            .with_focused(false)
            .with_devtools(false)
            .with_navigation_handler(|url| url == PANEL_URL || url == PANEL_ORIGIN_URL)
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_on_page_load_handler(move |phase, _| match phase {
                PageLoadEvent::Started => { navigating.generation.fetch_add(1, Ordering::Release); }
                PageLoadEvent::Finished => {
                    let _ = load_proxy.send_event(RuffleEvent::WxPageReady(navigating.generation.load(Ordering::Acquire)));
                }
            })
            .with_ipc_handler(move |request| {
                let size = request.body().len();
                if request.uri().to_string() == PANEL_ORIGIN_URL && size <= MAX_POSTER_REQUEST_BYTES
                    && requests.queued_bytes.load(Ordering::Relaxed) + size <= MAX_POSTER_REQUEST_BYTES + MAX_REQUEST_BYTES * MAX_QUEUED_REQUESTS
                    && requests.queued.load(Ordering::Relaxed) < MAX_QUEUED_REQUESTS
                {
                    requests.queued_bytes.fetch_add(size, Ordering::Relaxed);
                    requests.queued.fetch_add(1, Ordering::Relaxed);
                    let generation = requests.generation.load(Ordering::Acquire);
                    if proxy.send_event(RuffleEvent::WxRequest(generation, request.into_body())).is_err() {
                        requests.queued_bytes.fetch_sub(size, Ordering::Relaxed);
                        requests.queued.fetch_sub(1, Ordering::Relaxed);
                    }
                }
            })
            .build_as_child(&self.window)?);
        Ok(())
    }

    fn layout(&mut self) {
        let Some(web) = &self.web else { return };
        let mut rect = RECT::default();
        unsafe { GetClientRect(self.window.0, &mut rect); }
        let shown = self.visible && rect.right > 0 && rect.bottom > 0
            && unsafe { IsIconic(self.window.0) } == 0;
        if self.shown != shown {
            self.shown = shown;
            let _ = web.set_visible(shown);
            let _ = web.evaluate_script(if shown { "window.wxVisible?.(true)" } else { "window.wxVisible?.(false)" });
        }
        if shown {
            let _ = web.set_bounds(Rect {
                position: wry::dpi::PhysicalPosition::new(0, 0).into(),
                size: wry::dpi::PhysicalSize::new(rect.right as u32, rect.bottom as u32).into(),
            });
        }
    }

    fn open(&mut self) {
        if let Err(error) = self.ensure_web() {
            tracing::error!("Unable to open Wx tools: {error}");
            return;
        }
        self.visible = true;
        unsafe {
            ShowWindow(self.window.0, if IsIconic(self.window.0) != 0 { SW_RESTORE } else { SW_SHOW });
            SetForegroundWindow(self.window.0);
        }
        self.layout();
        if let Some(web) = &self.web { let _ = web.focus(); }
    }

    fn hide(&mut self) {
        if !self.visible { return; }
        self.visible = false;
        self.layout();
        unsafe { ShowWindow(self.window.0, SW_HIDE); }
        let _ = self.game.send_event(RuffleEvent::WxPanelHidden);
    }

    fn run(&mut self, wake: &WakeEvent, queue: mpsc::Receiver<Command>) {
        loop {
            let handle = wake.raw();
            let result = unsafe { MsgWaitForMultipleObjectsEx(1, &handle, INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            if result != WAIT_OBJECT_0 && result != WAIT_OBJECT_0 + 1 {
                tracing::error!("WX panel message wait failed: {}", io::Error::last_os_error());
                return;
            }
            while let Ok(command) = queue.try_recv() {
                if matches!(command, Command::Shutdown) { return; }
                self.command(command);
            }
            let mut message = MSG::default();
            // Return to the command queue even if input keeps arriving.
            for _ in 0..128 {
                if unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } == 0 { break; }
                if message.message == WM_QUIT { return; }
                unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Open => self.open(),
            Command::Hide => self.hide(),
            Command::Toggle if self.shown => self.hide(),
            Command::Toggle => self.open(),
            Command::Reload => { if let Some(web) = &self.web { let _ = web.reload(); } }
            Command::Ready(generation) if generation == self.requests.generation.load(Ordering::Acquire) => {
                if let Some(web) = &self.web {
                    let _ = web.evaluate_script(&format!(
                        "window.wxGeneration={generation};if(!{})window.wxVisible?.(false);window.dispatchEvent(new Event('wx-ready'));", self.shown
                    ));
                }
            }
            Command::DeliverJson(generation, body) if generation == self.requests.generation.load(Ordering::Acquire) => {
                if let Some(web) = &self.web { let _ = web.evaluate_script(&format!("window.wxReceive?.({body})")); }
            }
            Command::Ready(_) | Command::DeliverJson(..) => {}
            Command::Layout => self.layout(),
            Command::Shutdown => {}
        }
    }
}
