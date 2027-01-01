use std::cell::RefCell;
use std::mem::size_of;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEINPUT, VK_CONTROL, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, PostMessageW, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT,
    LLKHF_INJECTED, LLMHF_INJECTED, MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_APP,
    WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEMOVE,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN,
};

use crate::config::{GestureSettings, StartAction, StartButton};
use crate::gesture::{
    DblStartDownAction, DblStartPollAction, DblStartUpAction, DoubleClickStartDetector,
    DoubleClickStopDetector, HoldGestureState, IdleMultiClickGuard, LeftButtonAction, ScreenPt,
    DBLCLICK_RADIUS_LOGICAL_PX, HOLD_JITTER_LOGICAL_PX,
};
use crate::shortcut::{any_modifier_physically_down, is_key_down_physically, is_modifier};

pub const WM_APP_PROBE_REQUEST: u32 = WM_APP + 10;
pub const WM_APP_HOLD_CANCELLED: u32 = WM_APP + 11;
pub const WM_APP_DOUBLE_CLICK_STOP: u32 = WM_APP + 12;
pub const WM_APP_IDLE_SELECTION_SNAPSHOT: u32 = WM_APP + 13;
pub const WM_APP_CLEAR_RECENT_SELECTION: u32 = WM_APP + 14;
pub const WM_APP_POST_HOLD_RELEASED: u32 = WM_APP + 15;
pub const WM_APP_DBLCLICK_START: u32 = WM_APP + 16;

struct HookRuntime {
    notify_hwnd: HWND,
    mouse_hook: HHOOK,
    key_hook: HHOOK,
    settings: GestureSettings,
    session_active: bool,
    ui_modal_open: bool, // true while context menu or settings dialog is open
    hold: HoldGestureState,
    dbl_start: DoubleClickStartDetector,
    dbl_stop: DoubleClickStopDetector,
    multi_click_guard: IdleMultiClickGuard,
    pending_post_left_hold_release: bool,
    /// When Right+Hold triggers recording, swallow the paired WM_RBUTTONUP even after session becomes active
    /// so no context menu pops up!
    swallow_next_right_up: bool,
    idle_left_down_pt: Option<ScreenPt>,
    float_hit_rect: (i32, i32, i32, i32),
}

impl Default for HookRuntime {
    fn default() -> Self {
        Self {
            notify_hwnd: HWND::default(),
            mouse_hook: HHOOK::default(),
            key_hook: HHOOK::default(),
            settings: GestureSettings::default(),
            session_active: false,
            ui_modal_open: false,
            hold: HoldGestureState::new(),
            dbl_start: DoubleClickStartDetector::new(),
            dbl_stop: DoubleClickStopDetector::new(),
            multi_click_guard: IdleMultiClickGuard::new(),
            pending_post_left_hold_release: false,
            swallow_next_right_up: false,
            idle_left_down_pt: None,
            float_hit_rect: (0, 0, 0, 0),
        }
    }
}

thread_local! {
    static HOOK_RT: RefCell<HookRuntime> = RefCell::new(HookRuntime::default());
}

pub fn install(notify_hwnd: HWND, settings: GestureSettings) -> bool {
    HOOK_RT.with(|cell| {
        let Ok(mut rt) = cell.try_borrow_mut() else {
            return false;
        };
        rt.notify_hwnd = notify_hwnd;
        rt.settings = settings;

        unsafe {
            let mh = SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), None, 0);
            if let Ok(h) = mh {
                rt.mouse_hook = h;
            }
            let kh = SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_keyboard_proc), None, 0);
            if let Ok(h) = kh {
                rt.key_hook = h;
            }
        }
        !rt.mouse_hook.is_invalid()
    })
}

pub fn uninstall() {
    HOOK_RT.with(|cell| {
        let Ok(mut rt) = cell.try_borrow_mut() else {
            return;
        };
        unsafe {
            if !rt.mouse_hook.is_invalid() {
                let _ = UnhookWindowsHookEx(rt.mouse_hook);
                rt.mouse_hook = HHOOK::default();
            }
            if !rt.key_hook.is_invalid() {
                let _ = UnhookWindowsHookEx(rt.key_hook);
                rt.key_hook = HHOOK::default();
            }
        }
    });
}

pub fn update_settings(settings: GestureSettings) {
    HOOK_RT.with(|cell| {
        let Ok(mut rt) = cell.try_borrow_mut() else {
            return;
        };
        rt.settings = settings;
        rt.hold.cancel();
        rt.dbl_start.reset();
    });
}

pub fn set_float_rect(left: i32, top: i32, right: i32, bottom: i32) {
    HOOK_RT.with(|cell| {
        if let Ok(mut rt) = cell.try_borrow_mut() {
            rt.float_hit_rect = (left, top, right, bottom);
        }
    });
}

pub fn set_ui_modal_open(open: bool) {
    HOOK_RT.with(|cell| {
        let Ok(mut rt) = cell.try_borrow_mut() else {
            return;
        };
        rt.ui_modal_open = open;
        if open {
            rt.hold.cancel();
            rt.dbl_start.reset();
        }
    });
}

/// Synchronizes active recording state into the hooks.
/// `triggered_by_left_hold`: if true, ignore the paired Left mouse-up so it never counts as Click 1 of Stop.
pub fn set_session_active(active: bool, triggered_by_left_hold: bool) {
    HOOK_RT.with(|cell| {
        let Ok(mut rt) = cell.try_borrow_mut() else {
            return;
        };
        rt.session_active = active;
        if active {
            rt.hold.cancel();
            rt.dbl_start.reset();
            rt.pending_post_left_hold_release = triggered_by_left_hold;
        } else {
            rt.pending_post_left_hold_release = false;
        }
        rt.dbl_stop
            .set_session_active(active, triggered_by_left_hold);
    });
}

pub fn apply_probe_result(generation: u64, target_id: Option<u64>) -> (bool, Option<ScreenPt>) {
    HOOK_RT.with(|cell| {
        let Ok(mut rt) = cell.try_borrow_mut() else {
            return (false, None);
        };
        match rt.settings.start_action {
            StartAction::Hold => (rt.hold.set_probe_result(generation, target_id), None),
            StartAction::DoubleClick => rt.dbl_start.set_probe_result(generation, target_id),
        }
    })
}

pub struct HookPollSnapshot {
    pub active: bool,
    pub progress: Option<f64>,
    pub cursor_pt: ScreenPt,
    pub triggered_hold: Option<(u64, StartButton)>,
    pub dbl_start_action: DblStartPollAction,
    pub click2_fallback_stop: bool,
}

pub fn poll_tick() -> HookPollSnapshot {
    let now = now_ms();
    HOOK_RT.with(|cell| {
        let Ok(mut rt) = cell.try_borrow_mut() else {
            return HookPollSnapshot {
                active: false,
                progress: None,
                cursor_pt: ScreenPt::new(0, 0),
                triggered_hold: None,
                dbl_start_action: DblStartPollAction::None,
                click2_fallback_stop: false,
            };
        };
        let triggered_hold = rt.hold.take_trigger_if_due(now);
        if let Some((_, StartButton::Right)) = triggered_hold {
            rt.swallow_next_right_up = true;
        }
        let progress = if triggered_hold.is_none() {
            rt.hold.ring_progress(now)
        } else {
            None
        };
        let dbl_start_action = rt.dbl_start.poll(now);
        let click2_fallback_stop = rt.dbl_stop.poll_click2_fallback(now);
        HookPollSnapshot {
            active: rt.hold.is_active() || rt.dbl_start.is_busy(),
            progress,
            cursor_pt: rt.hold.last_point(),
            triggered_hold,
            dbl_start_action,
            click2_fallback_stop,
        }
    })
}

/// Sends a clean synthetic single right-click (marked LLMHF_INJECTED so our hook ignores it).
pub fn replay_right_click() {
    unsafe {
        let inputs = [
            INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: 0,
                        dwFlags: MOUSEEVENTF_RIGHTDOWN,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: 0,
                        dwFlags: MOUSEEVENTF_RIGHTUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        let _ = SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

fn now_ms() -> u64 {
    unsafe { GetTickCount64() }
}

fn system_dbl_click_ms() -> u64 {
    let raw = unsafe { GetDoubleClickTime() } as u64;
    raw.clamp(350, 550)
}

fn dpi_scale_at(pt: ScreenPt) -> f32 {
    unsafe {
        let mon = MonitorFromPoint(POINT { x: pt.x, y: pt.y }, MONITOR_DEFAULTTONEAREST);
        let mut dx = 96u32;
        let mut dy = 96u32;
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok()
            && (72..=768).contains(&dx)
        {
            return dx as f32 / 96.0;
        }
    }
    1.0
}

fn is_over_float(rt: &HookRuntime, pt: ScreenPt) -> bool {
    let (l, t, r, b) = rt.float_hit_rect;
    pt.x >= l && pt.x < r && pt.y >= t && pt.y < b
}

fn pack_pt(pt: ScreenPt) -> isize {
    (((pt.y as u16 as usize) << 16) | (pt.x as u16 as usize)) as isize
}

unsafe extern "system" fn low_level_mouse_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code < 0 {
        return CallNextHookEx(None, code, wparam, lparam);
    }

    let ms = &*(lparam.0 as *const MSLLHOOKSTRUCT);
    if (ms.flags & LLMHF_INJECTED) != 0 {
        return CallNextHookEx(None, code, wparam, lparam);
    }

    let msg = wparam.0 as u32;
    let pt = ScreenPt::new(ms.pt.x, ms.pt.y);
    let now = now_ms();

    let swallow = HOOK_RT.with(|cell| {
        let Ok(mut rt) = cell.try_borrow_mut() else {
            return false;
        };
        let notify = rt.notify_hwnd;

        // Always swallow the paired WM_RBUTTONUP after a Right+Hold triggered recording,
        // even though session_active has already flipped to true!
        if msg == WM_RBUTTONUP && rt.swallow_next_right_up {
            rt.swallow_next_right_up = false;
            return true;
        }

        if rt.ui_modal_open {
            if rt.hold.is_active() {
                rt.hold.cancel();
                let _ = PostMessageW(notify, WM_APP_HOLD_CANCELLED, WPARAM(0), LPARAM(0));
            }
            return false;
        }

        let over_self = is_over_float(&rt, pt);
        let scale = dpi_scale_at(pt);
        let dbl_radius = (DBLCLICK_RADIUS_LOGICAL_PX * scale).round() as i32;
        let hold_jitter = (HOLD_JITTER_LOGICAL_PX * scale).round() as i32;
        let dbl_ms = system_dbl_click_ms();

        // --- Active session: FIXED anywhere Left Double-Click Stop (Click 2 swallowed) ---
        if rt.session_active {
            if over_self && !rt.dbl_stop.is_waiting_click2_up() {
                rt.dbl_stop.reset_pending_click();
                return false;
            }

            match msg {
                WM_LBUTTONDOWN => {
                    let mods = any_modifier_physically_down();
                    match rt.dbl_stop.on_left_down(pt, now, dbl_ms, dbl_radius, mods) {
                        LeftButtonAction::SwallowClick2Down => return true,
                        _ => return false,
                    }
                }
                WM_MOUSEMOVE => {
                    rt.dbl_stop.on_move(pt, dbl_radius);
                    return false;
                }
                WM_LBUTTONUP => {
                    if rt.pending_post_left_hold_release {
                        rt.pending_post_left_hold_release = false;
                        let _ = PostMessageW(
                            notify,
                            WM_APP_POST_HOLD_RELEASED,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    match rt.dbl_stop.on_left_up(pt, now, dbl_radius) {
                        LeftButtonAction::SwallowClick2UpAndStop => {
                            let _ = PostMessageW(
                                notify,
                                WM_APP_DOUBLE_CLICK_STOP,
                                WPARAM(0),
                                LPARAM(0),
                            );
                            return true;
                        }
                        _ => return false,
                    }
                }
                WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                    rt.dbl_stop.reset_pending_click();
                    return false;
                }
                _ => return false,
            }
        }

        // --- Idle state: Configurable Start gesture (Left/Right × Hold/DoubleClick) + Selection snapshot ---
        let start_btn = rt.settings.start_button;
        let start_act = rt.settings.start_action;
        let start_enabled = rt.settings.enabled;

        let is_trigger_down = match start_btn {
            StartButton::Left => msg == WM_LBUTTONDOWN,
            StartButton::Right => msg == WM_RBUTTONDOWN,
        };
        let is_trigger_up = match start_btn {
            StartButton::Left => msg == WM_LBUTTONUP,
            StartButton::Right => msg == WM_RBUTTONUP,
        };
        let is_other_btn_down = match start_btn {
            StartButton::Left => msg == WM_RBUTTONDOWN || msg == WM_MBUTTONDOWN,
            StartButton::Right => msg == WM_LBUTTONDOWN || msg == WM_MBUTTONDOWN,
        };

        // Always track idle Left mouse clicks/drags for text selection pre-snapshot (so drag-select
        // works seamlessly even when start_button is Right!).
        if msg == WM_LBUTTONDOWN && !over_self {
            rt.idle_left_down_pt = Some(pt);
        }
        let trigger_selection_snapshot = msg == WM_LBUTTONUP && rt.idle_left_down_pt.take().is_some() && !over_self;

        if over_self {
            if is_trigger_down || is_other_btn_down {
                if rt.hold.is_active() {
                    rt.hold.cancel();
                    let _ = PostMessageW(notify, WM_APP_HOLD_CANCELLED, WPARAM(0), LPARAM(0));
                }
                rt.dbl_start.reset();
            }
            return false;
        }

        if msg == WM_MOUSEMOVE {
            if rt.hold.is_active() && rt.hold.on_move(pt) {
                let _ = PostMessageW(notify, WM_APP_HOLD_CANCELLED, WPARAM(0), LPARAM(0));
            }
            rt.dbl_start.on_move(pt, dbl_radius);
            return false;
        }

        if is_other_btn_down {
            if rt.hold.is_active() {
                rt.hold.cancel();
                let _ = PostMessageW(notify, WM_APP_HOLD_CANCELLED, WPARAM(0), LPARAM(0));
            }
            rt.dbl_start.reset();
            if trigger_selection_snapshot {
                let _ = PostMessageW(notify, WM_APP_IDLE_SELECTION_SNAPSHOT, WPARAM(0), LPARAM(0));
            }
            return false;
        }

        let mut should_swallow = false;

        if start_enabled {
            match start_act {
                StartAction::Hold => {
                    if is_trigger_down {
                        let is_multi = rt.multi_click_guard.record_and_is_multi_click(
                            start_btn,
                            pt,
                            now,
                            dbl_ms,
                            dbl_radius,
                        );
                        let mods = any_modifier_physically_down();
                        if !is_multi && !mods {
                            let dur = rt.settings.duration_ms;
                            let gen = rt.hold.begin(start_btn, pt, now, dur, hold_jitter);
                            let _ = PostMessageW(
                                notify,
                                WM_APP_PROBE_REQUEST,
                                WPARAM(gen as usize),
                                LPARAM(pack_pt(pt)),
                            );
                        } else if rt.hold.is_active() {
                            rt.hold.cancel();
                            let _ = PostMessageW(notify, WM_APP_HOLD_CANCELLED, WPARAM(0), LPARAM(0));
                        }
                    } else if is_trigger_up && rt.hold.is_active() {
                        rt.hold.cancel();
                        let _ = PostMessageW(notify, WM_APP_HOLD_CANCELLED, WPARAM(0), LPARAM(0));
                    }
                }
                StartAction::DoubleClick => {
                    if is_trigger_down {
                        let mods = any_modifier_physically_down();
                        match rt
                            .dbl_start
                            .on_button_down(start_btn, pt, now, dbl_ms, dbl_radius, mods)
                        {
                            DblStartDownAction::Pass => {}
                            DblStartDownAction::PassAndProbe { generation } => {
                                let _ = PostMessageW(
                                    notify,
                                    WM_APP_PROBE_REQUEST,
                                    WPARAM(generation as usize),
                                    LPARAM(pack_pt(pt)),
                                );
                            }
                            DblStartDownAction::SwallowClick2Down => {
                                should_swallow = true;
                            }
                        }
                    } else if is_trigger_up {
                        match rt
                            .dbl_start
                            .on_button_up(start_btn, pt, now, dbl_ms, dbl_radius)
                        {
                            DblStartUpAction::Pass => {}
                            DblStartUpAction::SwallowDeferredRightClick1Up => {
                                should_swallow = true;
                            }
                            DblStartUpAction::SwallowClick2UpAndStart { target_id } => {
                                should_swallow = true;
                                let _ = PostMessageW(
                                    notify,
                                    WM_APP_DBLCLICK_START,
                                    WPARAM(target_id as usize),
                                    LPARAM(0),
                                );
                            }
                        }
                    }
                }
            }
        }

        // Only snapshot selection on normal Left up (not when Left Double-Click Click 2 just started recording!).
        if trigger_selection_snapshot && !should_swallow {
            let _ = PostMessageW(
                notify,
                WM_APP_IDLE_SELECTION_SNAPSHOT,
                WPARAM(0),
                LPARAM(0),
            );
        }

        should_swallow
    });

    if swallow {
        LRESULT(1)
    } else {
        CallNextHookEx(None, code, wparam, lparam)
    }
}

unsafe extern "system" fn low_level_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code < 0 {
        return CallNextHookEx(None, code, wparam, lparam);
    }

    let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
    if (kb.flags.0 & LLKHF_INJECTED.0) != 0 {
        return CallNextHookEx(None, code, wparam, lparam);
    }

    let msg = wparam.0 as u32;
    let vk = kb.vkCode as u16;

    HOOK_RT.with(|cell| {
        let Ok(mut rt) = cell.try_borrow_mut() else {
            return;
        };
        let notify = rt.notify_hwnd;

        if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
            if rt.hold.is_active() {
                rt.hold.cancel();
                let _ = PostMessageW(notify, WM_APP_HOLD_CANCELLED, WPARAM(0), LPARAM(0));
            }
            rt.dbl_start.reset();
            if rt.session_active {
                rt.dbl_stop.reset_pending_click();
            } else if !is_modifier(vk) {
                let ctrl = is_key_down_physically(VK_CONTROL.0);
                let shift = is_key_down_physically(VK_SHIFT.0);
                let is_selection_combo =
                    (ctrl && vk == b'A' as u16) || (shift && matches!(vk, 0x21..=0x28));
                if !is_selection_combo {
                    let _ = PostMessageW(
                        notify,
                        WM_APP_CLEAR_RECENT_SELECTION,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        } else if msg == WM_KEYUP && !rt.session_active {
            let ctrl = is_key_down_physically(VK_CONTROL.0);
            let shift = is_key_down_physically(VK_SHIFT.0);
            if (ctrl && vk == b'A' as u16) || (shift && matches!(vk, 0x21..=0x28)) {
                let _ = PostMessageW(
                    notify,
                    WM_APP_IDLE_SELECTION_SNAPSHOT,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    });

    CallNextHookEx(None, code, wparam, lparam)
}
