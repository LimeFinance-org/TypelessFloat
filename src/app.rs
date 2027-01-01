use std::cell::RefCell;
use std::mem::size_of;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetClassNameW, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindow,
    GetWindowRect, IsWindowVisible, LoadCursorW, LoadIconW, PostMessageW, PostQuitMessage,
    RegisterClassW, SetCursor, SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow,
    TrackPopupMenuEx, TranslateMessage, GW_HWNDPREV, HTCLIENT, HTTRANSPARENT, HWND_TOPMOST,
    IDC_HAND, IDC_SIZEALL, KillTimer, MA_NOACTIVATE, MF_CHECKED, MF_GRAYED, MF_SEPARATOR,
    MF_STRING, MF_UNCHECKED, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SW_SHOWNOACTIVATE, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CAPTURECHANGED,
    WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ENDSESSION, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCHITTEST, WM_NULL, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{
    load_center, load_gesture_settings, load_mode, log_line, save_center, save_gesture_settings,
    save_mode, GestureSettings, StartButton, WorkMode,
};
use crate::gesture::{DblStartPollAction, ScreenPt};
use crate::hooks::{
    self, WM_APP_CLEAR_RECENT_SELECTION, WM_APP_DBLCLICK_START, WM_APP_DOUBLE_CLICK_STOP,
    WM_APP_HOLD_CANCELLED, WM_APP_IDLE_SELECTION_SNAPSHOT, WM_APP_POST_HOLD_RELEASED,
    WM_APP_PROBE_REQUEST,
};
use crate::mic_watcher::{MicStatus, MicWatcher};
use crate::onboarding::{
    find_typeless_onboarding_path, is_typeless_running, run_skip_onboarding,
};
use crate::render::{render_float_button, GdiplusGuard, IconSet, LayeredSurface};
use crate::ring_overlay::CursorRingOverlay;
use crate::settings_dialog::show_gesture_settings_dialog;
use crate::shortcut::ShortcutSpec;
use crate::toast::ToastOverlay;
use crate::uia::{self, UiaFocusService, WM_APP_PROBE_DONE, WM_APP_RESTORE_DONE};

const FLOAT_CLASS_NAME: &str = "TypelessFloatMainWnd";
const LOGICAL_CANVAS: f32 = 104.0;
const IDLE_ICON_SIZE: f32 = 42.0;
const ACTIVE_ICON_SIZE: f32 = 84.0;
const AUTO_STOP_SECS: u64 = 600;
const START_VERIFY_SECS: u64 = 2;
const STOP_VERIFY_SECS: u64 = 2;

const TIMER_MAIN_ID: usize = 1;
const TIMER_HOLD_ID: usize = 2;
const TIMER_HOVER_ID: usize = 3;
const TIMER_TOPMOST_ID: usize = 4;

const WM_APP_ONBOARDING_DONE: u32 = WM_APP + 30;
const WM_MOUSELEAVE: u32 = 0x02A3;

// Popup menu command IDs
const CMD_MODE_DICTATION: u32 = 1001;
const CMD_MODE_TRANSLATION: u32 = 1002;
const CMD_MODE_ASK: u32 = 1003;
const CMD_GESTURE_TOGGLE: u32 = 1010;
const CMD_GESTURE_SETTINGS: u32 = 1011;
const CMD_RELOAD_SHORTCUT: u32 = 1030;
const CMD_SKIP_ONBOARDING: u32 = 1031;
const CMD_EXIT: u32 = 1099;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionPhase {
    Idle,
    Starting,
    Active,
    Stopping,
}

struct FloatApp {
    hwnd: HWND,
    hinst: HINSTANCE,
    _gdiplus: GdiplusGuard,
    icons: Option<IconSet>,
    surface: Option<LayeredSurface>,
    ring: Option<CursorRingOverlay>,
    toast: Option<ToastOverlay>,
    uia: UiaFocusService,

    mode: WorkMode,
    pending_mode: Option<WorkMode>,
    gesture_settings: GestureSettings,

    dictation_shortcut: Option<ShortcutSpec>,
    dictation_notice: Option<String>,
    translation_shortcut: Option<ShortcutSpec>,
    translation_notice: Option<String>,
    ask_shortcut: Option<ShortcutSpec>,
    ask_notice: Option<String>,

    active_shortcut: Option<ShortcutSpec>,
    active_mode: WorkMode,
    session_target_id: Option<u64>,
    restoring_stop: bool,
    restore_req_id: u64,

    mic_watcher: MicWatcher,
    mic_feedback: bool,
    next_mic_rescan: Instant,
    next_mic_poll: Instant,

    phase: SessionPhase,
    phase_deadline: Instant,
    session_started_at: Instant,
    start_retries: u32,
    stop_retries: u32,
    auto_stop_attempted: bool,

    scale: f32,
    left: i32,
    top: i32,
    size_px: i32,
    center: POINT,
    visual_size: f32,

    mouse_down: bool,
    dragging: bool,
    drag_mouse_start: POINT,
    drag_win_start: POINT,
    hover_tracking: bool,

    main_timer_running: bool,
    hold_timer_running: bool,
    exit_stop_sent: bool,

    skipping_onboarding: Arc<AtomicBool>,
    onboarding_result: Arc<Mutex<Option<(String, bool)>>>,
}

thread_local! {
    static APP_STATE: RefCell<Option<FloatApp>> = const { RefCell::new(None) };
}

pub fn run() {
    let Some(gdiplus) = GdiplusGuard::init() else {
        log_line("GdiplusStartup failed");
        return;
    };

    let hinst: HINSTANCE = unsafe { GetModuleHandleW(None).unwrap_or_default().into() };
    let cls_w = to_wide(FLOAT_CLASS_NAME);
    let title_w = to_wide("Typeless 悬浮听写");

    unsafe {
        let icon = LoadIconW(hinst, PCWSTR(1 as *const u16)).ok();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(float_wndproc),
            hInstance: hinst,
            hIcon: icon.unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
            lpszClassName: PCWSTR(cls_w.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }

    let mode = load_mode();
    let gesture_settings = load_gesture_settings();
    let mic_watcher = MicWatcher::new();
    let mic_feedback = mic_watcher.available();
    log_line(&format!(
        "mic feedback: {}",
        if mic_feedback {
            format!("available ({} keys)", mic_watcher.key_count())
        } else {
            "unavailable".to_string()
        }
    ));

    let scale = system_scale();
    let size_px = scale_px(LOGICAL_CANVAS, scale);
    let initial_center = load_center()
        .filter(|&(x, y)| is_near_virtual_screen(x, y))
        .map(|(x, y)| POINT { x, y })
        .unwrap_or_else(default_center);
    let left = initial_center.x - size_px / 2;
    let top = initial_center.y - size_px / 2;

    let hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TOPMOST,
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP,
            left,
            top,
            size_px,
            size_px,
            None,
            None,
            hinst,
            None,
        )
    } {
        Ok(h) => h,
        Err(e) => {
            log_line(&format!("CreateWindowExW failed: {:?}", e));
            return;
        }
    };

    let icons = IconSet::load_embedded();
    let ring = CursorRingOverlay::new(hinst);
    let toast = ToastOverlay::new(hinst);
    let uia = UiaFocusService::new(uia::current_pid());

    let now = Instant::now();
    let mut app = FloatApp {
        hwnd,
        hinst,
        _gdiplus: gdiplus,
        icons,
        surface: None,
        ring,
        toast,
        uia,
        mode,
        pending_mode: None,
        gesture_settings,
        dictation_shortcut: None,
        dictation_notice: None,
        translation_shortcut: None,
        translation_notice: None,
        ask_shortcut: None,
        ask_notice: None,
        active_shortcut: None,
        active_mode: mode,
        session_target_id: None,
        restoring_stop: false,
        restore_req_id: 0,
        mic_watcher,
        mic_feedback,
        next_mic_rescan: now,
        next_mic_poll: now,
        phase: SessionPhase::Idle,
        phase_deadline: now,
        session_started_at: now,
        start_retries: 0,
        stop_retries: 0,
        auto_stop_attempted: false,
        scale,
        left,
        top,
        size_px,
        center: initial_center,
        visual_size: IDLE_ICON_SIZE,
        mouse_down: false,
        dragging: false,
        drag_mouse_start: POINT::default(),
        drag_win_start: POINT::default(),
        hover_tracking: false,
        main_timer_running: false,
        hold_timer_running: false,
        exit_stop_sent: false,
        skipping_onboarding: Arc::new(AtomicBool::new(false)),
        onboarding_result: Arc::new(Mutex::new(None)),
    };

    app.load_all_shortcuts(true);
    app.apply_real_dpi_and_bounds();
    app.render();

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            app.left,
            app.top,
            app.size_px,
            app.size_px,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        // Periodic topmost guard so other TopMost windows (e.g. scrcpy / Typeless) never permanently bury the button.
        let _ = SetTimer(hwnd, TIMER_TOPMOST_ID, 1200, None);
    }

    let hooks_ok = hooks::install(hwnd, app.gesture_settings);
    app.sync_hook_rect();
    log_line(&format!(
        "rust startup ready: hooks={} enabled={} start={}",
        hooks_ok,
        app.gesture_settings.enabled,
        app.gesture_settings.summary_label()
    ));

    APP_STATE.with(|cell| {
        *cell.borrow_mut() = Some(app);
    });

    // Standard Win32 message loop
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    hooks::uninstall();
    APP_STATE.with(|cell| {
        *cell.borrow_mut() = None;
    });
}

impl FloatApp {
    fn shortcut_for(&self, target: WorkMode) -> Option<&ShortcutSpec> {
        match target {
            WorkMode::Dictation => self.dictation_shortcut.as_ref(),
            WorkMode::Translation => self.translation_shortcut.as_ref(),
            WorkMode::AskAnything => self.ask_shortcut.as_ref(),
        }
    }

    fn notice_for(&self, target: WorkMode) -> Option<&str> {
        match target {
            WorkMode::Dictation => self.dictation_notice.as_deref(),
            WorkMode::Translation => self.translation_notice.as_deref(),
            WorkMode::AskAnything => self.ask_notice.as_deref(),
        }
    }

    fn session_shortcut(&self) -> Option<ShortcutSpec> {
        self.active_shortcut
            .clone()
            .or_else(|| self.shortcut_for(self.mode).cloned())
    }

    fn anchor_rect(&self) -> (i32, i32, i32, i32) {
        (self.left, self.top, self.size_px, self.size_px)
    }

    fn sync_hook_rect(&self) {
        hooks::set_float_rect(
            self.left,
            self.top,
            self.left + self.size_px,
            self.top + self.size_px,
        );
    }

    fn ensure_main_timer(&mut self) {
        if !self.main_timer_running {
            unsafe {
                let _ = SetTimer(self.hwnd, TIMER_MAIN_ID, 40, None);
            }
            self.main_timer_running = true;
        }
    }

    fn stop_main_timer_if_idle(&mut self) {
        let toast_active = self.toast.as_ref().map_or(false, |t| t.is_visible());
        let animating = (self.visual_size - IDLE_ICON_SIZE).abs() > 0.05;
        if self.phase == SessionPhase::Idle && !animating && !toast_active && self.main_timer_running
        {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_MAIN_ID);
            }
            self.main_timer_running = false;
        }
    }

    fn ensure_hold_timer(&mut self) {
        if !self.hold_timer_running {
            unsafe {
                let _ = SetTimer(self.hwnd, TIMER_HOLD_ID, 16, None);
            }
            self.hold_timer_running = true;
        }
    }

    fn stop_hold_timer(&mut self) {
        if self.hold_timer_running {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_HOLD_ID);
            }
            self.hold_timer_running = false;
        }
    }

    fn show_toast(&mut self, msg: &str, is_warning: bool, duration_ms: u64) {
        if is_warning {
            log_line(&format!("warn: {}", msg));
        }
        let anchor = self.anchor_rect();
        if let Some(ref mut toast) = self.toast {
            toast.show(anchor, msg, is_warning, duration_ms);
            self.ensure_main_timer();
        }
    }

    fn warn(&mut self, msg: &str) {
        self.show_toast(msg, true, 2400);
    }

    fn load_all_shortcuts(&mut self, log_initial: bool) {
        let prev_d = self.dictation_shortcut.as_ref().map(|s| s.raw.clone());
        let prev_t = self.translation_shortcut.as_ref().map(|s| s.raw.clone());
        let prev_a = self.ask_shortcut.as_ref().map(|s| s.raw.clone());

        let json = ShortcutSpec::read_settings_json();
        let (d_spec, d_notice) = ShortcutSpec::load_feature(
            json.as_deref(),
            "dictationMode",
            "听写",
            "LeftCtrl+LeftAlt",
        );
        let (t_spec, t_notice) = ShortcutSpec::load_feature(
            json.as_deref(),
            "translationMode",
            "翻译",
            "RightAlt+RightShift",
        );
        let (a_spec, a_notice) = ShortcutSpec::load_feature(
            json.as_deref(),
            "askAnythingMode",
            "询问",
            "RightAlt+Space",
        );

        self.dictation_shortcut = d_spec;
        self.dictation_notice = d_notice;
        self.translation_shortcut = t_spec;
        self.translation_notice = t_notice;
        self.ask_shortcut = a_spec;
        self.ask_notice = a_notice;

        if log_initial {
            if let Some(ref n) = self.dictation_notice {
                log_line(&format!("dictation shortcut: {}", n));
            }
            if let Some(ref s) = self.dictation_shortcut {
                log_line(&format!("dictation shortcut loaded: {} ({})", s.raw, s.display));
            }
            if let Some(ref n) = self.translation_notice {
                log_line(&format!("translation shortcut: {}", n));
            }
            if let Some(ref s) = self.translation_shortcut {
                log_line(&format!(
                    "translation shortcut loaded: {} ({})",
                    s.raw, s.display
                ));
            }
            if let Some(ref n) = self.ask_notice {
                log_line(&format!("ask shortcut: {}", n));
            }
            if let Some(ref s) = self.ask_shortcut {
                log_line(&format!("ask shortcut loaded: {} ({})", s.raw, s.display));
            }
            log_line(&format!("initial mode: {}", self.mode.label()));
        } else {
            if prev_d != self.dictation_shortcut.as_ref().map(|s| s.raw.clone()) {
                if let Some(ref s) = self.dictation_shortcut {
                    log_line(&format!("dictation shortcut synced: {} ({})", s.raw, s.display));
                }
            }
            if prev_t != self.translation_shortcut.as_ref().map(|s| s.raw.clone()) {
                if let Some(ref s) = self.translation_shortcut {
                    log_line(&format!(
                        "translation shortcut synced: {} ({})",
                        s.raw, s.display
                    ));
                }
            }
            if prev_a != self.ask_shortcut.as_ref().map(|s| s.raw.clone()) {
                if let Some(ref s) = self.ask_shortcut {
                    log_line(&format!("ask shortcut synced: {} ({})", s.raw, s.display));
                }
            }
        }
    }

    fn reload_shortcuts_user(&mut self) {
        let json = ShortcutSpec::read_settings_json();
        let (d_spec, d_notice) = ShortcutSpec::load_feature(
            json.as_deref(),
            "dictationMode",
            "听写",
            "LeftCtrl+LeftAlt",
        );
        let (t_spec, t_notice) = ShortcutSpec::load_feature(
            json.as_deref(),
            "translationMode",
            "翻译",
            "RightAlt+RightShift",
        );
        let (a_spec, a_notice) = ShortcutSpec::load_feature(
            json.as_deref(),
            "askAnythingMode",
            "询问",
            "RightAlt+Space",
        );

        if d_spec.is_some() {
            self.dictation_shortcut = d_spec;
        }
        self.dictation_notice = d_notice;
        if t_spec.is_some() {
            self.translation_shortcut = t_spec;
        }
        self.translation_notice = t_notice;
        if a_spec.is_some() {
            self.ask_shortcut = a_spec;
        }
        self.ask_notice = a_notice;

        let current = self.shortcut_for(self.mode).cloned();
        let notice = self.notice_for(self.mode).map(|s| s.to_string());
        if let Some(spec) = current {
            if let Some(n) = notice {
                self.warn(&n);
            } else {
                self.show_toast(
                    &format!("{}快捷键已更新：{}", self.mode.label(), spec.display),
                    false,
                    1800,
                );
            }
        } else {
            let msg = notice.unwrap_or_else(|| format!("没有可用的{}快捷键", self.mode.label()));
            self.warn(&msg);
        }
    }

    fn refresh_mic_feedback(&mut self, reason: &str) {
        let was_avail = self.mic_feedback;
        let added = self.mic_watcher.refresh();
        self.mic_feedback = self.mic_watcher.available();
        if !was_avail && self.mic_feedback {
            log_line(&format!(
                "mic feedback enabled ({}, {} keys)",
                reason,
                self.mic_watcher.key_count()
            ));
        } else if added && self.mic_feedback {
            log_line(&format!(
                "mic feedback updated ({}, {} keys)",
                reason,
                self.mic_watcher.key_count()
            ));
        }
    }

    fn set_session_target(&mut self, new_target: Option<u64>) {
        if let Some(old) = self.session_target_id.take() {
            if Some(old) != new_target {
                self.uia.release_target(old);
            }
        }
        self.session_target_id = new_target;
        if let Some(tid) = new_target {
            self.uia.promote_to_session(tid);
        }
    }

    fn start_session(&mut self, target_id: Option<u64>, triggered_by_left_hold: bool, source_tag: &str) {
        let Some(current) = self.shortcut_for(self.mode).cloned() else {
            let msg = self
                .notice_for(self.mode)
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("没有可用的{}快捷键", self.mode.label()));
            self.warn(&msg);
            if let Some(tid) = target_id {
                self.uia.release_target(tid);
            }
            return;
        };

        if !is_typeless_running() {
            self.warn("Typeless 没有运行");
            if let Some(tid) = target_id {
                self.uia.release_target(tid);
            }
            return;
        }

        if current.any_key_physically_down() {
            self.warn("请先松开正在按住的快捷键");
            if let Some(tid) = target_id {
                self.uia.release_target(tid);
            }
            return;
        }

        // If started via desktop floating button, capture current focused input box & selection now!
        let resolved_target = if target_id.is_some() {
            target_id
        } else {
            self.uia.capture_current_focus_sync(120)
        };

        self.refresh_mic_feedback("start");

        let now = Instant::now();
        if self.mic_feedback && self.mic_watcher.read() == MicStatus::Active {
            self.active_shortcut = Some(current);
            self.active_mode = self.mode;
            self.phase = SessionPhase::Active;
            self.session_started_at = now;
            self.start_retries = 0;
            self.auto_stop_attempted = false;
            self.set_session_target(resolved_target);
            hooks::set_session_active(true, triggered_by_left_hold);
            self.ensure_main_timer();
            self.render();
            self.warn("Typeless 已在录音，双击左键或点悬浮球结束");
            return;
        }

        if !current.tap() {
            self.warn("发送快捷键失败，请检查权限");
            if let Some(tid) = resolved_target {
                self.uia.release_target(tid);
            }
            return;
        }

        self.active_shortcut = Some(current.clone());
        self.active_mode = self.mode;
        self.session_started_at = now;
        self.start_retries = 0;
        self.auto_stop_attempted = false;
        self.restoring_stop = false;
        self.set_session_target(resolved_target);

        if self.mic_feedback {
            self.phase = SessionPhase::Starting;
            self.phase_deadline = now + Duration::from_secs(START_VERIFY_SECS);
            self.next_mic_poll = now;
        } else {
            self.phase = SessionPhase::Active;
            self.next_mic_rescan = now + Duration::from_millis(500);
        }

        hooks::set_session_active(true, triggered_by_left_hold);
        self.ensure_main_timer();
        self.ensure_hold_timer();
        log_line(&format!(
            "tap start ({}, source={}): {}{}",
            self.mode.label(),
            source_tag,
            current.raw,
            if self.mic_feedback { " (verify)" } else { "" }
        ));
        self.render();
    }

    fn toggle_from_button(&mut self) {
        match self.phase {
            SessionPhase::Idle => self.start_session(None, false, "button"),
            SessionPhase::Active => self.request_stop_with_focus_restore("button"),
            SessionPhase::Starting => self.toggle_pending_session(SessionPhase::Stopping),
            SessionPhase::Stopping => self.toggle_pending_session(SessionPhase::Starting),
        }
    }

    fn request_stop_with_focus_restore(&mut self, source: &str) {
        if self.restoring_stop {
            return;
        }
        if self.phase != SessionPhase::Active && self.phase != SessionPhase::Starting {
            return;
        }
        log_line(&format!("stop requested via {}", source));

        if let Some(tid) = self.session_target_id {
            self.restoring_stop = true;
            self.restore_req_id = self.restore_req_id.wrapping_add(1).max(1);
            self.uia
                .restore_session_async(tid, self.restore_req_id, self.hwnd);
        } else {
            self.execute_stop_tap();
        }
    }

    fn on_restore_done(&mut self, req_id: u64) {
        if !self.restoring_stop || req_id != self.restore_req_id {
            return;
        }
        self.restoring_stop = false;
        self.execute_stop_tap();
    }

    fn execute_stop_tap(&mut self) {
        if self.phase != SessionPhase::Active && self.phase != SessionPhase::Starting {
            return;
        }
        if !self.mic_feedback {
            self.refresh_mic_feedback("stop");
        }
        let Some(current) = self.session_shortcut() else {
            self.enter_idle();
            return;
        };
        if !current.tap() {
            self.warn("发送快捷键失败，请检查权限");
            return;
        }

        let now = Instant::now();
        self.stop_retries = 0;
        log_line(&format!(
            "tap stop ({}): {}{}",
            self.active_mode.label(),
            current.raw,
            if self.mic_feedback { " (verify)" } else { "" }
        ));

        if self.mic_feedback {
            self.phase = SessionPhase::Stopping;
            self.phase_deadline = now + Duration::from_secs(STOP_VERIFY_SECS);
            self.next_mic_poll = now;
            hooks::set_session_active(false, false);
        } else {
            self.enter_idle();
        }
        self.ensure_main_timer();
        self.render();
    }

    fn toggle_pending_session(&mut self, target: SessionPhase) {
        let Some(current) = self.session_shortcut() else {
            let msg = self
                .notice_for(self.active_mode)
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("没有可用的{}快捷键", self.active_mode.label()));
            self.warn(&msg);
            return;
        };
        if !current.tap() {
            self.warn("发送快捷键失败，请检查权限");
            return;
        }
        let now = Instant::now();
        self.phase = target;
        self.phase_deadline = now
            + Duration::from_secs(if target == SessionPhase::Starting {
                START_VERIFY_SECS
            } else {
                STOP_VERIFY_SECS
            });
        self.next_mic_poll = now;
        if target == SessionPhase::Starting {
            self.pending_mode = None;
            self.start_retries = 0;
            self.session_started_at = now;
            self.auto_stop_attempted = false;
            hooks::set_session_active(true, false);
        } else {
            self.stop_retries = 0;
            hooks::set_session_active(false, false);
        }
        self.ensure_main_timer();
        log_line(&format!(
            "tap toggle during verification: {:?} {}",
            target, current.raw
        ));
        self.render();
    }

    fn enter_idle(&mut self) {
        self.phase = SessionPhase::Idle;
        self.active_shortcut = None;
        self.restoring_stop = false;
        hooks::set_session_active(false, false);
        self.stop_hold_timer();
        if let Some(tid) = self.session_target_id.take() {
            self.uia.release_target(tid);
        }
        if let Some(queued) = self.pending_mode.take() {
            self.apply_mode(queued, true);
        }
        self.render();
    }

    fn update_session_from_mic(&mut self) {
        if !self.mic_feedback || self.phase == SessionPhase::Idle || self.restoring_stop {
            return;
        }
        let mut status = self.mic_watcher.read();
        let now = Instant::now();
        let current = self.session_shortcut();

        match self.phase {
            SessionPhase::Starting => {
                if status != MicStatus::Active && now >= self.phase_deadline {
                    self.refresh_mic_feedback("start verify");
                    status = self.mic_watcher.read();
                }
                if status == MicStatus::Active {
                    self.phase = SessionPhase::Active;
                    log_line("start confirmed");
                } else if now >= self.phase_deadline {
                    if status == MicStatus::Inactive && self.start_retries < 1 {
                        if let Some(spec) = current {
                            self.start_retries += 1;
                            if spec.tap() {
                                let retry_now = Instant::now();
                                self.phase_deadline =
                                    retry_now + Duration::from_secs(START_VERIFY_SECS);
                                self.next_mic_poll = retry_now;
                                log_line("retry start tap");
                            } else {
                                self.enter_idle();
                                self.warn("Typeless 没有开始，请再试一次");
                            }
                            return;
                        }
                    }
                    self.enter_idle();
                    log_line(&format!(
                        "start not confirmed, status={:?} retries={}",
                        status, self.start_retries
                    ));
                    self.warn("Typeless 没有开始，请再试一次");
                }
            }
            SessionPhase::Active => {
                if status == MicStatus::Inactive {
                    self.enter_idle();
                    log_line("mic stopped outside button");
                }
            }
            SessionPhase::Stopping => {
                if status == MicStatus::Inactive {
                    self.enter_idle();
                    log_line("stop confirmed");
                } else if now >= self.phase_deadline {
                    if status == MicStatus::Active && self.stop_retries < 1 {
                        if let Some(spec) = current {
                            self.stop_retries += 1;
                            if spec.tap() {
                                let retry_now = Instant::now();
                                self.phase_deadline =
                                    retry_now + Duration::from_secs(STOP_VERIFY_SECS);
                                self.next_mic_poll = retry_now;
                                log_line("retry stop tap");
                            } else {
                                self.pending_mode = None;
                                self.phase = SessionPhase::Active;
                                hooks::set_session_active(true, false);
                                self.warn("还没有结束，请再试一次");
                            }
                            return;
                        }
                    }
                    if status == MicStatus::Active {
                        self.pending_mode = None;
                        self.phase = SessionPhase::Active;
                        hooks::set_session_active(true, false);
                        log_line("stop not confirmed after retries");
                        self.warn("还没有结束，请再试一次");
                    } else {
                        self.enter_idle();
                        log_line("stop unverified, reset idle");
                    }
                }
            }
            SessionPhase::Idle => {}
        }
    }

    fn on_main_timer(&mut self) {
        let now = Instant::now();
        if !self.mic_feedback && self.phase != SessionPhase::Idle && now >= self.next_mic_rescan {
            self.next_mic_rescan = now + Duration::from_secs(1);
            self.refresh_mic_feedback("active poll");
            if self.mic_feedback {
                self.next_mic_poll = now;
            }
        }

        if self.mic_feedback && self.phase != SessionPhase::Idle && now >= self.next_mic_poll {
            self.next_mic_poll = now + Duration::from_millis(250);
            self.update_session_from_mic();
        }

        if self.phase == SessionPhase::Active
            && !self.auto_stop_attempted
            && now.duration_since(self.session_started_at).as_secs() >= AUTO_STOP_SECS
        {
            self.auto_stop_attempted = true;
            let ending_mode = self.active_mode;
            log_line("auto stop");
            self.request_stop_with_focus_restore("auto_stop");
            self.warn(&format!("已自动结束{}", ending_mode.label()));
        }

        let target_size = if self.phase == SessionPhase::Idle {
            IDLE_ICON_SIZE
        } else {
            ACTIVE_ICON_SIZE
        };
        let diff = target_size - self.visual_size;
        if diff.abs() > 0.35 {
            self.visual_size += diff * 0.22;
            self.render();
        } else if (self.visual_size - target_size).abs() > 0.001 {
            self.visual_size = target_size;
            self.render();
        }

        if let Some(ref mut toast) = self.toast {
            toast.poll_auto_hide();
        }

        self.stop_main_timer_if_idle();
    }

    fn on_hold_timer(&mut self) {
        let snap = hooks::poll_tick();

        if snap.click2_fallback_stop {
            self.request_stop_with_focus_restore("double_click_fallback");
        }

        match snap.dbl_start_action {
            DblStartPollAction::Start { target_id } => {
                if let Some(ref mut ring) = self.ring {
                    ring.hide();
                }
                self.start_session(Some(target_id), false, "dblclick_fallback");
                return;
            }
            DblStartPollAction::ReplayRightClick { .. } => {
                hooks::replay_right_click();
            }
            DblStartPollAction::None => {}
        }

        if let Some((target_id, start_btn)) = snap.triggered_hold {
            if let Some(ref mut ring) = self.ring {
                ring.hide();
            }
            let src = if start_btn == StartButton::Right {
                "right_hold"
            } else {
                "left_hold"
            };
            self.start_session(Some(target_id), start_btn == StartButton::Left, src);
            return;
        }

        if let Some(progress) = snap.progress {
            if let Some(ref mut ring) = self.ring {
                ring.update(snap.cursor_pt, progress, self.mode);
            }
        } else if !snap.active {
            if let Some(ref mut ring) = self.ring {
                ring.hide();
            }
            if self.phase == SessionPhase::Idle {
                self.stop_hold_timer();
            }
        }
    }

    fn switch_mode_to(&mut self, target: WorkMode) {
        if target == self.mode && self.pending_mode.is_none() {
            return;
        }
        if self.phase == SessionPhase::Stopping {
            self.pending_mode = if target == self.mode {
                None
            } else {
                Some(target)
            };
            log_line(&format!("mode switch queued: {}", target.label()));
            return;
        }
        if self.phase != SessionPhase::Idle {
            self.warn("请先结束当前录音再切换模式");
            return;
        }
        self.apply_mode(target, true);
    }

    fn apply_mode(&mut self, target: WorkMode, notify: bool) {
        if self.shortcut_for(target).is_none() {
            self.load_all_shortcuts(false);
        }
        let Some(spec) = self.shortcut_for(target).cloned() else {
            let msg = self
                .notice_for(target)
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("没有可用的{}快捷键", target.label()));
            self.warn(&msg);
            return;
        };
        let notice = self.notice_for(target).map(|s| s.to_string());
        self.mode = target;
        save_mode(target);
        self.render();
        log_line(&format!(
            "mode switched: {} ({} / {})",
            target.label(),
            spec.raw,
            spec.display
        ));
        if notify {
            if let Some(n) = notice {
                self.warn(&n);
            } else {
                self.show_toast(
                    &format!("已切换为{}（{}）", target.menu_title(), spec.display),
                    false,
                    1800,
                );
            }
        }
    }

    fn prepare_context_menu(
        &mut self,
    ) -> Option<(windows::Win32::UI::WindowsAndMessaging::HMENU, HWND)> {
        if self.phase == SessionPhase::Idle {
            self.load_all_shortcuts(false);
        }
        hooks::set_ui_modal_open(true);
        if let Some(ref mut ring) = self.ring {
            ring.hide();
        }
        if let Some(ref mut toast) = self.toast {
            toast.hide();
        }

        unsafe {
            let Ok(hmenu) = CreatePopupMenu() else {
                hooks::set_ui_modal_open(false);
                return None;
            };

            let mode_enabled =
                self.phase == SessionPhase::Idle || self.phase == SessionPhase::Stopping;
            for (cmd_id, m) in [
                (CMD_MODE_DICTATION, WorkMode::Dictation),
                (CMD_MODE_TRANSLATION, WorkMode::Translation),
                (CMD_MODE_ASK, WorkMode::AskAnything),
            ] {
                let selected = self.mode == m;
                let sc_text = self
                    .shortcut_for(m)
                    .map(|s| s.display.as_str())
                    .unwrap_or("快捷键暂不支持");
                let text = format!(
                    "{}{} · {}",
                    if selected { "● " } else { "○ " },
                    m.menu_title(),
                    sc_text
                );
                let mut flags = MF_STRING;
                if !mode_enabled {
                    flags |= MF_GRAYED;
                }
                append_menu_item(hmenu, flags, cmd_id as usize, &text);
            }

            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

            // Compact gesture toggle + Settings dialog entry
            let toggle_flags = MF_STRING
                | if self.gesture_settings.enabled {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                };
            let toggle_label = format!(
                "输入框手势启动（{}）",
                self.gesture_settings.summary_label()
            );
            append_menu_item(hmenu, toggle_flags, CMD_GESTURE_TOGGLE as usize, &toggle_label);
            append_menu_item(hmenu, MF_STRING, CMD_GESTURE_SETTINGS as usize, "手势设置…");

            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

            let reload_flags = MF_STRING
                | if self.phase == SessionPhase::Idle {
                    windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_FLAGS(0)
                } else {
                    MF_GRAYED
                };
            append_menu_item(
                hmenu,
                reload_flags,
                CMD_RELOAD_SHORTCUT as usize,
                "重新读取 Typeless 快捷键",
            );

            let skipping = self.skipping_onboarding.load(Ordering::SeqCst);
            let skip_text = if skipping {
                "正在跳过新手配置..."
            } else {
                "跳过新手配置"
            };
            let skip_flags = MF_STRING
                | if !skipping
                    && (self.phase == SessionPhase::Idle || self.phase == SessionPhase::Stopping)
                {
                    windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_FLAGS(0)
                } else {
                    MF_GRAYED
                };
            append_menu_item(hmenu, skip_flags, CMD_SKIP_ONBOARDING as usize, skip_text);

            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            append_menu_item(hmenu, MF_STRING, CMD_EXIT as usize, "退出");

            Some((hmenu, self.hwnd))
        }
    }

    fn apply_new_gesture_settings(&mut self, updated: GestureSettings) {
        self.gesture_settings = updated;
        save_gesture_settings(updated);
        hooks::update_settings(updated);
        log_line(&format!(
            "gesture settings updated: enabled={} start={}",
            updated.enabled,
            updated.summary_label()
        ));
        let msg = if updated.enabled {
            format!("已保存启动手势：{}", updated.summary_label())
        } else {
            "已关闭输入框手势启动".to_string()
        };
        self.show_toast(&msg, false, 2000);
    }

    fn finish_context_menu(&mut self, cmd: u32) {
        hooks::set_ui_modal_open(false);

        match cmd {
            CMD_MODE_DICTATION => self.switch_mode_to(WorkMode::Dictation),
            CMD_MODE_TRANSLATION => self.switch_mode_to(WorkMode::Translation),
            CMD_MODE_ASK => self.switch_mode_to(WorkMode::AskAnything),
            CMD_GESTURE_TOGGLE => {
                let mut next = self.gesture_settings;
                next.enabled = !next.enabled;
                self.gesture_settings = next;
                save_gesture_settings(next);
                hooks::update_settings(next);
                let msg = if next.enabled {
                    format!("已启用输入框手势（{}）", next.summary_label())
                } else {
                    "已关闭输入框手势启动".to_string()
                };
                log_line(&format!("gesture toggled: enabled={}", next.enabled));
                self.show_toast(&msg, false, 1800);
            }
            CMD_RELOAD_SHORTCUT => self.reload_shortcuts_user(),
            CMD_SKIP_ONBOARDING => self.start_skip_onboarding(),
            CMD_EXIT => {
                unsafe {
                    let _ = PostMessageW(self.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            _ => {}
        }
    }

    fn start_skip_onboarding(&mut self) {
        if self.skipping_onboarding.load(Ordering::SeqCst) {
            return;
        }
        if self.phase != SessionPhase::Idle {
            self.warn("请先结束当前录音，再点击跳过新手配置");
            return;
        }
        let Some(path) = find_typeless_onboarding_path() else {
            self.warn("未找到 Typeless 新手配置文件");
            return;
        };

        self.skipping_onboarding.store(true, Ordering::SeqCst);
        log_line(&format!("skip onboarding started: {}", path.display()));
        self.show_toast("正在跳过新手配置并重启 Typeless...", false, 2200);

        let flag = Arc::clone(&self.skipping_onboarding);
        let res_slot = Arc::clone(&self.onboarding_result);
        let hwnd_raw = self.hwnd.0 as usize;

        thread::spawn(move || {
            let outcome = run_skip_onboarding(path);
            if let Ok(mut guard) = res_slot.lock() {
                *guard = Some(outcome);
            }
            flag.store(false, Ordering::SeqCst);
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_raw as *mut _),
                    WM_APP_ONBOARDING_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    fn stop_for_exit(&mut self, forced: bool) {
        if self.exit_stop_sent {
            return;
        }
        self.exit_stop_sent = true;
        if !self.mic_feedback {
            self.refresh_mic_feedback(if forced { "shutdown" } else { "exit" });
        }
        if let Some(current) = self.session_shortcut() {
            let should_tap = if self.mic_feedback {
                self.mic_watcher.read() == MicStatus::Active
            } else {
                self.phase != SessionPhase::Idle
            };
            if should_tap {
                if current.tap() {
                    log_line(if forced {
                        "shutdown stop tap"
                    } else {
                        "exit stop tap"
                    });
                } else {
                    log_line("exit stop tap failed");
                }
            }
        }
        self.enter_idle();
    }

    fn apply_real_dpi_and_bounds(&mut self) {
        let dpi = window_dpi(self.hwnd);
        self.scale = (dpi as f32 / 96.0).clamp(0.75, 3.0);
        self.size_px = scale_px(LOGICAL_CANVAS, self.scale);
        self.center = clamp_center(self.center, self.size_px, self.scale);
        self.left = self.center.x - self.size_px / 2;
        self.top = self.center.y - self.size_px / 2;
        save_center(self.center.x, self.center.y);
        self.sync_hook_rect();
        self.raise_to_topmost();
    }

    fn handle_dpi_changed(&mut self, new_dpi: u32, suggested_rect: RECT) {
        if (72..=768).contains(&new_dpi) {
            self.scale = (new_dpi as f32 / 96.0).clamp(0.75, 3.0);
        }
        self.size_px = scale_px(LOGICAL_CANVAS, self.scale);
        let suggested_center = POINT {
            x: (suggested_rect.left + suggested_rect.right) / 2,
            y: (suggested_rect.top + suggested_rect.bottom) / 2,
        };
        self.center = clamp_center(suggested_center, self.size_px, self.scale);
        self.left = self.center.x - self.size_px / 2;
        self.top = self.center.y - self.size_px / 2;
        self.sync_hook_rect();
        self.render();
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                self.left,
                self.top,
                self.size_px,
                self.size_px,
                SWP_NOACTIVATE,
            );
        }
    }

    fn ensure_topmost_if_occluded(&self) {
        if is_occluded_by_other_window(self.hwnd) {
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    fn raise_to_topmost(&self) {
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    fn snap_to_nearest_screen(&mut self) {
        let cur_center = POINT {
            x: self.left + self.size_px / 2,
            y: self.top + self.size_px / 2,
        };
        let clamped = clamp_center(cur_center, self.size_px, self.scale);
        self.center = clamped;
        let nx = clamped.x - self.size_px / 2;
        let ny = clamped.y - self.size_px / 2;
        if nx != self.left || ny != self.top {
            self.left = nx;
            self.top = ny;
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    self.left,
                    self.top,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        self.sync_hook_rect();
        self.raise_to_topmost();
    }

    fn render(&mut self) {
        let px = self.size_px.max(48);
        let need_new = self
            .surface
            .as_ref()
            .map_or(true, |s| s.width != px || s.height != px);
        if need_new {
            self.surface = LayeredSurface::new(px, px);
        }
        if let Some(ref mut surf) = self.surface {
            render_float_button(
                surf,
                LOGICAL_CANVAS,
                self.scale,
                self.visual_size,
                self.mode,
                self.icons.as_ref(),
            );
            surf.present(self.hwnd, self.left, self.top, 255);
        }
    }
}

unsafe extern "system" fn float_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),

        WM_NCHITTEST => {
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let hit = APP_STATE.with(|cell| {
                let Ok(borrow) = cell.try_borrow() else {
                    return false;
                };
                let Some(app) = borrow.as_ref() else {
                    return false;
                };
                let cx = sx - app.left;
                let cy = sy - app.top;
                app.surface
                    .as_ref()
                    .map_or(false, |s| s.alpha_at(cx, cy) > 150)
            });
            return LRESULT(if hit { HTCLIENT as isize } else { HTTRANSPARENT as isize });
        }

        WM_SETCURSOR => {
            let is_drag = APP_STATE.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|b| b.as_ref().map(|a| a.dragging))
                    .unwrap_or(false)
            });
            let cursor = LoadCursorW(None, if is_drag { IDC_SIZEALL } else { IDC_HAND })
                .unwrap_or_default();
            SetCursor(cursor);
            return LRESULT(1);
        }

        WM_LBUTTONDOWN => {
            let should_capture = APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        let _ = KillTimer(hwnd, TIMER_HOVER_ID);
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        app.mouse_down = true;
                        app.dragging = false;
                        app.drag_mouse_start = pt;
                        app.drag_win_start = POINT {
                            x: app.left,
                            y: app.top,
                        };
                        return true;
                    }
                }
                false
            });
            // Call SetCapture outside APP_STATE borrow (it can synchronously dispatch WM_CAPTURECHANGED).
            if should_capture {
                SetCapture(hwnd);
            }
            return LRESULT(0);
        }

        WM_MOUSEMOVE => {
            let move_to: Option<(i32, i32)> = APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        if app.mouse_down {
                            let mut cur = POINT::default();
                            let _ = GetCursorPos(&mut cur);
                            let dx = cur.x - app.drag_mouse_start.x;
                            let dy = cur.y - app.drag_mouse_start.y;
                            if !app.dragging && (dx.abs() > 5 || dy.abs() > 5) {
                                app.dragging = true;
                                log_line("drag start");
                            }
                            if app.dragging {
                                let (vl, vt, vw, vh) = virtual_screen_bounds();
                                let visible = scale_px(24.0, app.scale);
                                let nx = (app.drag_win_start.x + dx)
                                    .clamp(vl - app.size_px + visible, vl + vw - visible);
                                let ny = (app.drag_win_start.y + dy).clamp(vt, vt + vh - visible);
                                app.left = nx;
                                app.top = ny;
                                app.center = POINT {
                                    x: nx + app.size_px / 2,
                                    y: ny + app.size_px / 2,
                                };
                                app.sync_hook_rect();
                                return Some((nx, ny));
                            }
                        } else if !app.hover_tracking {
                            app.hover_tracking = true;
                            let mut tme = TRACKMOUSEEVENT {
                                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: hwnd,
                                dwHoverTime: 0,
                            };
                            let _ = TrackMouseEvent(&mut tme);
                            let _ = SetTimer(hwnd, TIMER_HOVER_ID, 550, None);
                        }
                    }
                }
                None
            });
            // Call SetWindowPos outside APP_STATE borrow (it can synchronously dispatch WM_DPICHANGED/etc.).
            if let Some((nx, ny)) = move_to {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    nx,
                    ny,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            return LRESULT(0);
        }

        WM_MOUSELEAVE => {
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        app.hover_tracking = false;
                        let _ = KillTimer(hwnd, TIMER_HOVER_ID);
                    }
                }
            });
            return LRESULT(0);
        }

        WM_LBUTTONUP => {
            let release_info: Option<bool> = APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        if !app.mouse_down {
                            return None;
                        }
                        let was_dragging = app.dragging;
                        app.mouse_down = false;
                        app.dragging = false;
                        return Some(was_dragging);
                    }
                }
                None
            });
            // CRITICAL: ReleaseCapture() synchronously sends WM_CAPTURECHANGED to this wndproc!
            // Always invoke it while APP_STATE is NOT borrowed.
            if let Some(was_dragging) = release_info {
                let _ = ReleaseCapture();
                APP_STATE.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(app) = guard.as_mut() {
                            if was_dragging {
                                app.snap_to_nearest_screen();
                                save_center(app.center.x, app.center.y);
                                log_line(&format!("drag end {},{}", app.left, app.top));
                            } else {
                                app.toggle_from_button();
                            }
                        }
                    }
                });
            }
            return LRESULT(0);
        }

        WM_CAPTURECHANGED => {
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        app.mouse_down = false;
                        app.dragging = false;
                    }
                }
            });
            return LRESULT(0);
        }

        WM_RBUTTONUP => {
            // Strictly honor: right-click NEVER stops recording; only opens settings menu.
            // CRITICAL: Build HMENU inside borrow, then DROP borrow before modal TrackPopupMenuEx
            // so WM_NCHITTEST / WM_SETCURSOR / WM_TIMER can freely re-enter float_wndproc!
            let prepared = APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        let _ = KillTimer(hwnd, TIMER_HOVER_ID);
                        return app.prepare_context_menu();
                    }
                }
                None
            });
            if let Some((hmenu, owner_hwnd)) = prepared {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let _ = SetForegroundWindow(owner_hwnd);
                let chosen = TrackPopupMenuEx(
                    hmenu,
                    (TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
                    pt.x,
                    pt.y,
                    owner_hwnd,
                    None,
                );
                let _ = PostMessageW(owner_hwnd, WM_NULL, WPARAM(0), LPARAM(0));
                let _ = DestroyMenu(hmenu);
                let cmd = chosen.0 as u32;

                if cmd == CMD_GESTURE_SETTINGS {
                    // Keep hooks paused while the modal Settings dialog is open, with ZERO APP_STATE borrow held!
                    let dlg_ctx = APP_STATE.with(|cell| {
                        cell.try_borrow()
                            .ok()
                            .and_then(|g| g.as_ref().map(|a| (a.hinst, a.center, a.gesture_settings)))
                    });
                    let updated = dlg_ctx.and_then(|(hinst, center, cur)| {
                        show_gesture_settings_dialog(hinst, center, cur)
                    });
                    hooks::set_ui_modal_open(false);
                    if let Some(new_settings) = updated {
                        APP_STATE.with(|cell| {
                            if let Ok(mut guard) = cell.try_borrow_mut() {
                                if let Some(app) = guard.as_mut() {
                                    app.apply_new_gesture_settings(new_settings);
                                    app.raise_to_topmost();
                                }
                            }
                        });
                    } else {
                        APP_STATE.with(|cell| {
                            if let Ok(guard) = cell.try_borrow() {
                                if let Some(app) = guard.as_ref() {
                                    app.raise_to_topmost();
                                }
                            }
                        });
                    }
                } else {
                    APP_STATE.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() {
                            if let Some(app) = guard.as_mut() {
                                app.finish_context_menu(cmd);
                                app.raise_to_topmost();
                            }
                        }
                    });
                }
            }
            return LRESULT(0);
        }

        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as u32;
            let rect = *(lparam.0 as *const RECT);
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        app.handle_dpi_changed(new_dpi, rect);
                    }
                }
            });
            return LRESULT(0);
        }

        WM_TIMER => {
            let tid = wparam.0;
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        match tid {
                            TIMER_MAIN_ID => app.on_main_timer(),
                            TIMER_HOLD_ID => app.on_hold_timer(),
                            TIMER_TOPMOST_ID => app.ensure_topmost_if_occluded(),
                            TIMER_HOVER_ID => {
                                let _ = KillTimer(hwnd, TIMER_HOVER_ID);
                                if app.hover_tracking && !app.mouse_down && app.phase == SessionPhase::Idle {
                                    let sc = app
                                        .shortcut_for(app.mode)
                                        .map(|s| format!("（{}）", s.display))
                                        .unwrap_or_default();
                                    let hold_hint = if app.gesture_settings.enabled {
                                        format!(
                                            "\n输入框{}启动，任意处左键双击结束",
                                            app.gesture_settings.summary_label()
                                        )
                                    } else {
                                        String::new()
                                    };
                                    let tip = format!(
                                        "{}模式{}\n单击开始/结束，右键设置{}",
                                        app.mode.menu_title(),
                                        sc,
                                        hold_hint
                                    );
                                    app.show_toast(&tip, false, 3200);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            });
            return LRESULT(0);
        }

        WM_APP_PROBE_REQUEST => {
            let gen = wparam.0 as u64;
            let raw = lparam.0 as usize;
            let x = (raw & 0xFFFF) as u16 as i16 as i32;
            let y = ((raw >> 16) & 0xFFFF) as u16 as i16 as i32;
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        app.uia.probe_editable_async(gen, ScreenPt::new(x, y), hwnd);
                        app.ensure_hold_timer();
                    }
                }
            });
            return LRESULT(0);
        }

        WM_APP_PROBE_DONE => {
            let gen = wparam.0 as u64;
            let target_id = lparam.0 as u64;
            let verdict = if target_id > 0 { Some(target_id) } else { None };
            let (kept, replay_right) = hooks::apply_probe_result(gen, verdict);
            if replay_right.is_some() {
                hooks::replay_right_click();
            }
            if !kept {
                APP_STATE.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(app) = guard.as_mut() {
                            if let Some(tid) = verdict {
                                app.uia.release_target(tid);
                            }
                            if let Some(ref mut ring) = app.ring {
                                ring.hide();
                            }
                            if app.phase == SessionPhase::Idle {
                                app.stop_hold_timer();
                            }
                        }
                    }
                });
            }
            return LRESULT(0);
        }

        WM_APP_DBLCLICK_START => {
            let target_id = wparam.0 as u64;
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        if app.phase == SessionPhase::Idle {
                            let tid = if target_id > 0 { Some(target_id) } else { None };
                            let src = if app.gesture_settings.start_button == StartButton::Right {
                                "right_dblclick"
                            } else {
                                "left_dblclick"
                            };
                            app.start_session(tid, false, src);
                        } else if target_id > 0 {
                            app.uia.release_target(target_id);
                        }
                    }
                }
            });
            return LRESULT(0);
        }

        WM_APP_HOLD_CANCELLED => {
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        if let Some(ref mut ring) = app.ring {
                            ring.hide();
                        }
                        if app.phase == SessionPhase::Idle {
                            app.stop_hold_timer();
                        }
                    }
                }
            });
            return LRESULT(0);
        }

        WM_APP_POST_HOLD_RELEASED => {
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        if let Some(tid) = app.session_target_id {
                            app.uia.reapply_session_selection(tid);
                        }
                    }
                }
            });
            return LRESULT(0);
        }

        WM_APP_DOUBLE_CLICK_STOP => {
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        app.request_stop_with_focus_restore("double_click");
                    }
                }
            });
            return LRESULT(0);
        }

        WM_APP_RESTORE_DONE => {
            let req_id = wparam.0 as u64;
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        app.on_restore_done(req_id);
                    }
                }
            });
            return LRESULT(0);
        }

        WM_APP_IDLE_SELECTION_SNAPSHOT => {
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        if app.phase == SessionPhase::Idle {
                            app.uia.snapshot_idle_selection();
                        }
                    }
                }
            });
            return LRESULT(0);
        }

        WM_APP_CLEAR_RECENT_SELECTION => {
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        if app.phase == SessionPhase::Idle {
                            app.uia.clear_recent_selection();
                        }
                    }
                }
            });
            return LRESULT(0);
        }

        WM_APP_ONBOARDING_DONE => {
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        let result = app
                            .onboarding_result
                            .lock()
                            .ok()
                            .and_then(|mut g| g.take());
                        if let Some((msg, is_warn)) = result {
                            app.show_toast(&msg, is_warn, 2600);
                        }
                    }
                }
            });
            return LRESULT(0);
        }

        WM_ENDSESSION => {
            if wparam.0 != 0 {
                APP_STATE.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(app) = guard.as_mut() {
                            app.stop_for_exit(true);
                            save_center(app.center.x, app.center.y);
                        }
                    }
                });
            }
            return LRESULT(0);
        }

        WM_CLOSE => {
            let should_cancel = APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        if app.phase == SessionPhase::Starting || app.phase == SessionPhase::Stopping {
                            app.warn(&format!("请稍候，正在同步{}状态", app.active_mode.label()));
                            return true;
                        }
                        if app.phase == SessionPhase::Active {
                            app.stop_for_exit(false);
                        }
                        save_center(app.center.x, app.center.y);
                    }
                }
                false
            });
            if should_cancel {
                return LRESULT(0);
            }
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }

        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_MAIN_ID);
            let _ = KillTimer(hwnd, TIMER_HOLD_ID);
            let _ = KillTimer(hwnd, TIMER_HOVER_ID);
            let _ = KillTimer(hwnd, TIMER_TOPMOST_ID);
            PostQuitMessage(0);
            return LRESULT(0);
        }

        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn append_menu_item(
    hmenu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    flags: windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_FLAGS,
    id_or_sub: usize,
    text: &str,
) {
    let w = to_wide(text);
    let _ = AppendMenuW(hmenu, flags, id_or_sub, PCWSTR(w.as_ptr()));
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn scale_px(logical: f32, scale: f32) -> i32 {
    (logical * scale).round().max(1.0) as i32
}

fn window_dpi(hwnd: HWND) -> u32 {
    let d = unsafe { GetDpiForWindow(hwnd) };
    if (72..=768).contains(&d) {
        return d;
    }
    let s = unsafe { GetDpiForSystem() };
    if (72..=768).contains(&s) {
        return s;
    }
    96
}

fn system_scale() -> f32 {
    let d = unsafe { GetDpiForSystem() };
    if (72..=768).contains(&d) {
        (d as f32 / 96.0).clamp(0.75, 3.0)
    } else {
        1.0
    }
}

fn virtual_screen_bounds() -> (i32, i32, i32, i32) {
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

fn is_near_virtual_screen(x: i32, y: i32) -> bool {
    let (vl, vt, vw, vh) = virtual_screen_bounds();
    x > vl - 200 && x < vl + vw + 200 && y > vt - 200 && y < vt + vh + 200
}

fn default_center() -> POINT {
    let wa = monitor_work_area_at(POINT { x: 0, y: 0 });
    let s = system_scale();
    POINT {
        x: wa.right - (76.0 * s).round() as i32,
        y: wa.top + (wa.bottom - wa.top) / 2,
    }
}

fn monitor_work_area_at(pt: POINT) -> RECT {
    unsafe {
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            return mi.rcWork;
        }
    }
    RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    }
}

fn is_occluded_by_other_window(hwnd: HWND) -> bool {
    unsafe {
        let mut my_rect = RECT::default();
        if GetWindowRect(hwnd, &mut my_rect).is_err() {
            return false;
        }
        let mut cur = GetWindow(hwnd, GW_HWNDPREV).unwrap_or_default();
        let mut steps = 0usize;
        while !cur.0.is_null() && steps < 64 {
            steps += 1;
            if IsWindowVisible(cur).as_bool() {
                let mut r = RECT::default();
                if GetWindowRect(cur, &mut r).is_ok()
                    && r.left < my_rect.right
                    && r.right > my_rect.left
                    && r.top < my_rect.bottom
                    && r.bottom > my_rect.top
                {
                    let mut buf = [0u16; 64];
                    let len = GetClassNameW(cur, &mut buf);
                    let cls = if len > 0 {
                        String::from_utf16_lossy(&buf[..len as usize])
                    } else {
                        String::new()
                    };
                    // Never jump over active context menus (#32768) or our Settings dialog.
                    if cls == "#32768" || cls == "TypelessFloatSettingsDlg" {
                        return false;
                    }
                    // Ignore our own lightweight overlays and keep checking other windows.
                    if cls == "TypelessFloatRingOverlay" || cls == "TypelessFloatToastOverlay" {
                        cur = GetWindow(cur, GW_HWNDPREV).unwrap_or_default();
                        continue;
                    }
                    return true;
                }
            }
            cur = GetWindow(cur, GW_HWNDPREV).unwrap_or_default();
        }
        false
    }
}

fn clamp_center(mut c: POINT, pixel_size: i32, scale: f32) -> POINT {
    let wa = monitor_work_area_at(c);
    let inset = scale_px(10.0, scale);
    let half = pixel_size / 2;
    let mut min_x = wa.left + half - inset;
    let mut max_x = wa.right - half + inset;
    let mut min_y = wa.top + half - inset;
    let mut max_y = wa.bottom - half + inset;
    if min_x > max_x {
        min_x = wa.left + (wa.right - wa.left) / 2;
        max_x = min_x;
    }
    if min_y > max_y {
        min_y = wa.top + (wa.bottom - wa.top) / 2;
        max_y = min_y;
    }
    c.x = c.x.clamp(min_x, max_x);
    c.y = c.y.clamp(min_y, max_y);
    c
}
