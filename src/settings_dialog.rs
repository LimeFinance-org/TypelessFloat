use std::cell::RefCell;
use std::mem::size_of;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreateSolidBrush, DeleteObject, GetMonitorInfoW, MonitorFromPoint, SetBkColor,
    SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, FF_SWISS, FW_NORMAL, HBRUSH, HDC, HFONT, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_BAR_CLASSES, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
    TBM_SETPAGESIZE, TBM_SETPOS, TBM_SETRANGE, TBM_SETTICFREQ, TBS_AUTOTICKS, TBS_HORZ,
    TRACKBAR_CLASSW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetDlgItem, GetMessageW, IsDialogMessageW, LoadCursorW, LoadIconW, RegisterClassW,
    SendMessageW, SetForegroundWindow, SetWindowTextW, ShowWindow, TranslateMessage, BM_GETCHECK,
    BM_SETCHECK, BS_AUTOCHECKBOX, BS_AUTORADIOBUTTON, BS_DEFPUSHBUTTON, BS_GROUPBOX,
    BS_PUSHBUTTON, HMENU, IDC_ARROW, MSG, SW_SHOW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLORSTATIC, WM_HSCROLL,
    WM_SETFONT, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_EX_DLGMODALFRAME, WS_EX_TOPMOST, WS_GROUP,
    WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

use crate::config::{
    GestureSettings, StartAction, StartButton, HOLD_QUICK_PRESETS_MS, HOLD_STEP_MS,
    MAX_HOLD_DURATION_MS, MIN_HOLD_DURATION_MS,
};

const DLG_CLASS_NAME: &str = "TypelessFloatSettingsDlg";

const ID_CHK_ENABLE: i32 = 100;
const ID_GRP_START: i32 = 101;
const ID_RAD_BTN_LEFT: i32 = 102;
const ID_RAD_BTN_RIGHT: i32 = 103;
const ID_RAD_ACT_HOLD: i32 = 104;
const ID_RAD_ACT_DBL: i32 = 105;
const ID_LBL_DUR: i32 = 106;
const ID_TRK_DUR: i32 = 107;
const ID_BTN_MINUS: i32 = 108;
const ID_VAL_DUR: i32 = 109;
const ID_BTN_PLUS: i32 = 110;
const ID_LBL_PRESET: i32 = 111;
const ID_BTN_PRESET_BASE: i32 = 112; // 112..=115
const ID_LBL_HINT: i32 = 120;
const ID_LBL_STOP: i32 = 121;
const ID_BTN_RESET: i32 = 130;
const ID_BTN_OK: i32 = 1; // IDOK (Enter triggers automatically in IsDialogMessageW)
const ID_BTN_CANCEL: i32 = 2; // IDCANCEL (Esc triggers automatically in IsDialogMessageW)

const BST_UNCHECKED: usize = 0;
const BST_CHECKED: usize = 1;
const TBM_GETPOS: u32 = 0x0400;
const SS_LEFT_STYLE: u32 = 0x0000;
const SS_CENTER_STYLE: u32 = 0x0001;

struct DialogState {
    _hwnd: HWND,
    draft: GestureSettings,
    accepted: bool,
    done: bool,
    bg_brush: HBRUSH,
    font_main: HFONT,
    font_hint: HFONT,
}

thread_local! {
    static DLG_STATE: RefCell<Option<DialogState>> = const { RefCell::new(None) };
}

/// Shows the modal native Settings dialog centered near `anchor_pt`.
/// MUST be called while `APP_STATE` is NOT borrowed.
pub fn show_gesture_settings_dialog(
    hinst: HINSTANCE,
    anchor_pt: POINT,
    initial: GestureSettings,
) -> Option<GestureSettings> {
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES | ICC_STANDARD_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);
    }

    let (scale, work_area) = monitor_metrics_at(anchor_pt);
    let s = |v: f32| -> i32 { (v * scale).round().max(1.0) as i32 };

    let bg_brush = unsafe { CreateSolidBrush(COLORREF(0x00F9_F9F9)) }; // RGB(249,249,249)
    let font_main = create_font("Microsoft YaHei UI", -s(14.0));
    let font_hint = create_font("Microsoft YaHei UI", -s(12.0));

    let cls_w = to_wide(DLG_CLASS_NAME);
    let title_w = to_wide("手势设置 - TypelessFloat");

    let hwnd = unsafe {
        let icon = LoadIconW(hinst, PCWSTR(1 as *const u16)).ok();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(dlg_wndproc),
            hInstance: hinst,
            hIcon: icon.unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: bg_brush,
            lpszClassName: PCWSTR(cls_w.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
        let ex_style = WS_EX_TOPMOST | WS_EX_DLGMODALFRAME;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: s(412.0),
            bottom: s(328.0),
        };
        let _ = AdjustWindowRectEx(&mut rect, style, false, ex_style);
        let win_w = rect.right - rect.left;
        let win_h = rect.bottom - rect.top;

        let x = (work_area.left + (work_area.right - work_area.left - win_w) / 2)
            .clamp(work_area.left + 8, (work_area.right - win_w - 8).max(work_area.left));
        let y = (work_area.top + (work_area.bottom - work_area.top - win_h) / 2)
            .clamp(work_area.top + 8, (work_area.bottom - win_h - 8).max(work_area.top));

        match CreateWindowExW(
            ex_style,
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            style,
            x,
            y,
            win_w,
            win_h,
            None,
            None,
            hinst,
            None,
        ) {
            Ok(h) => h,
            Err(_) => {
                cleanup_gdi(bg_brush, font_main, font_hint);
                return None;
            }
        }
    };

    build_controls(hwnd, hinst, scale, font_main, font_hint);

    DLG_STATE.with(|cell| {
        *cell.borrow_mut() = Some(DialogState {
            _hwnd: hwnd,
            draft: initial,
            accepted: false,
            done: false,
            bg_brush,
            font_main,
            font_hint,
        });
    });

    sync_controls_from_draft(hwnd, initial);

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        if let Ok(ok_btn) = GetDlgItem(hwnd, ID_BTN_OK) {
            let _ = SetFocus(ok_btn);
        }

        let mut msg = MSG::default();
        loop {
            let done = DLG_STATE.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|b| b.as_ref().map(|d| d.done))
                    .unwrap_or(true)
            });
            if done {
                break;
            }
            if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                break;
            }
            if !IsDialogMessageW(hwnd, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let _ = DestroyWindow(hwnd);
    }

    let result = DLG_STATE.with(|cell| {
        let st = cell.borrow_mut().take();
        if let Some(d) = st {
            cleanup_gdi(d.bg_brush, d.font_main, d.font_hint);
            if d.accepted {
                Some(d.draft)
            } else {
                None
            }
        } else {
            None
        }
    });

    result
}

fn build_controls(hwnd: HWND, hinst: HINSTANCE, scale: f32, font_main: HFONT, font_hint: HFONT) {
    let s = |v: f32| -> i32 { (v * scale).round() as i32 };

    // Top enable checkbox
    create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "启用输入框手势启动",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
        s(18.0),
        s(16.0),
        s(376.0),
        s(24.0),
        ID_CHK_ENABLE,
        font_main,
    );

    // Group box
    create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        " 启动录音手势（在可编辑输入框内生效，含密码框） ",
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_GROUPBOX as u32),
        s(16.0),
        s(48.0),
        s(380.0),
        s(192.0),
        ID_GRP_START,
        font_main,
    );

    // Trigger Button row
    create_ctrl(
        hwnd,
        hinst,
        "STATIC",
        "触发按键：",
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_LEFT_STYLE),
        s(32.0),
        s(78.0),
        s(78.0),
        s(22.0),
        0,
        font_main,
    );
    create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "鼠标左键",
        WS_CHILD | WS_VISIBLE | WS_GROUP | WS_TABSTOP | WINDOW_STYLE(BS_AUTORADIOBUTTON as u32),
        s(114.0),
        s(76.0),
        s(104.0),
        s(24.0),
        ID_RAD_BTN_LEFT,
        font_main,
    );
    create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "鼠标右键",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_AUTORADIOBUTTON as u32),
        s(226.0),
        s(76.0),
        s(104.0),
        s(24.0),
        ID_RAD_BTN_RIGHT,
        font_main,
    );

    // Trigger Action row
    create_ctrl(
        hwnd,
        hinst,
        "STATIC",
        "触发方式：",
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_LEFT_STYLE),
        s(32.0),
        s(108.0),
        s(78.0),
        s(22.0),
        0,
        font_main,
    );
    create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "长按",
        WS_CHILD | WS_VISIBLE | WS_GROUP | WS_TABSTOP | WINDOW_STYLE(BS_AUTORADIOBUTTON as u32),
        s(114.0),
        s(106.0),
        s(104.0),
        s(24.0),
        ID_RAD_ACT_HOLD,
        font_main,
    );
    create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "双击",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_AUTORADIOBUTTON as u32),
        s(226.0),
        s(106.0),
        s(104.0),
        s(24.0),
        ID_RAD_ACT_DBL,
        font_main,
    );

    // Hold duration row: label + trackbar + "-" + "1.0 秒" + "+"
    create_ctrl(
        hwnd,
        hinst,
        "STATIC",
        "长按时长：",
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_LEFT_STYLE),
        s(32.0),
        s(142.0),
        s(78.0),
        s(22.0),
        ID_LBL_DUR,
        font_main,
    );

    let trk = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            TRACKBAR_CLASSW,
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(TBS_HORZ | TBS_AUTOTICKS),
            s(110.0),
            s(138.0),
            s(154.0),
            s(28.0),
            hwnd,
            HMENU(ID_TRK_DUR as isize as *mut _),
            hinst,
            None,
        )
        .unwrap_or_default()
    };
    if !trk.0.is_null() {
        let min_tenths = (MIN_HOLD_DURATION_MS / HOLD_STEP_MS) as u16;
        let max_tenths = (MAX_HOLD_DURATION_MS / HOLD_STEP_MS) as u16;
        let range = ((max_tenths as usize) << 16) | (min_tenths as usize);
        unsafe {
            SendMessageW(trk, TBM_SETRANGE, WPARAM(1), LPARAM(range as isize));
            SendMessageW(trk, TBM_SETTICFREQ, WPARAM(5), LPARAM(0));
            SendMessageW(trk, TBM_SETPAGESIZE, WPARAM(0), LPARAM(2));
        }
    }

    create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "−",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        s(270.0),
        s(140.0),
        s(26.0),
        s(24.0),
        ID_BTN_MINUS,
        font_main,
    );
    create_ctrl(
        hwnd,
        hinst,
        "STATIC",
        "1.0 秒",
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_CENTER_STYLE),
        s(298.0),
        s(142.0),
        s(52.0),
        s(22.0),
        ID_VAL_DUR,
        font_main,
    );
    create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "+",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        s(352.0),
        s(140.0),
        s(26.0),
        s(24.0),
        ID_BTN_PLUS,
        font_main,
    );

    // Quick presets row
    create_ctrl(
        hwnd,
        hinst,
        "STATIC",
        "快捷档位：",
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_LEFT_STYLE),
        s(32.0),
        s(176.0),
        s(78.0),
        s(22.0),
        ID_LBL_PRESET,
        font_main,
    );
    for (idx, &ms) in HOLD_QUICK_PRESETS_MS.iter().enumerate() {
        let label = GestureSettings::format_duration(ms);
        create_ctrl(
            hwnd,
            hinst,
            "BUTTON",
            &label,
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            s(114.0 + (idx as f32) * 68.0),
            s(172.0),
            s(60.0),
            s(26.0),
            ID_BTN_PRESET_BASE + idx as i32,
            font_hint,
        );
    }

    // Dynamic contextual hint inside groupbox
    create_ctrl(
        hwnd,
        hinst,
        "STATIC",
        "",
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_LEFT_STYLE),
        s(32.0),
        s(206.0),
        s(350.0),
        s(28.0),
        ID_LBL_HINT,
        font_hint,
    );

    // Fixed stop info bar
    create_ctrl(
        hwnd,
        hinst,
        "STATIC",
        "结束录音：任意位置鼠标左键双击 或 单击桌面悬浮图标（自动回焦原输入框）",
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_LEFT_STYLE),
        s(18.0),
        s(248.0),
        s(378.0),
        s(24.0),
        ID_LBL_STOP,
        font_hint,
    );

    // Bottom buttons
    create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "恢复默认",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        s(16.0),
        s(284.0),
        s(90.0),
        s(30.0),
        ID_BTN_RESET,
        font_main,
    );
    create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "取消",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        s(226.0),
        s(284.0),
        s(80.0),
        s(30.0),
        ID_BTN_CANCEL,
        font_main,
    );
    create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "确定",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
        s(316.0),
        s(284.0),
        s(80.0),
        s(30.0),
        ID_BTN_OK,
        font_main,
    );
}

#[allow(clippy::too_many_arguments)]
fn create_ctrl(
    parent: HWND,
    hinst: HINSTANCE,
    class_name: &str,
    text: &str,
    style: WINDOW_STYLE,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
    font: HFONT,
) -> HWND {
    let cls_w = to_wide(class_name);
    let txt_w = to_wide(text);
    unsafe {
        let ctrl = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(txt_w.as_ptr()),
            style,
            x,
            y,
            w,
            h,
            parent,
            HMENU(id as isize as *mut _),
            hinst,
            None,
        )
        .unwrap_or_default();
        if !ctrl.0.is_null() && !font.0.is_null() {
            SendMessageW(ctrl, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        }
        ctrl
    }
}

fn sync_controls_from_draft(hwnd: HWND, draft: GestureSettings) {
    unsafe {
        set_check(hwnd, ID_CHK_ENABLE, draft.enabled);
        set_check(hwnd, ID_RAD_BTN_LEFT, draft.start_button == StartButton::Left);
        set_check(hwnd, ID_RAD_BTN_RIGHT, draft.start_button == StartButton::Right);
        set_check(hwnd, ID_RAD_ACT_HOLD, draft.start_action == StartAction::Hold);
        set_check(hwnd, ID_RAD_ACT_DBL, draft.start_action == StartAction::DoubleClick);

        let tenths = (GestureSettings::normalize_duration(draft.duration_ms) / HOLD_STEP_MS) as isize;
        if let Ok(trk) = GetDlgItem(hwnd, ID_TRK_DUR) {
            SendMessageW(trk, TBM_SETPOS, WPARAM(1), LPARAM(tenths));
        }
        set_text(hwnd, ID_VAL_DUR, &GestureSettings::format_duration(draft.duration_ms));
        set_text(hwnd, ID_LBL_HINT, draft.hint_text());

        let any_enabled = draft.enabled;
        let hold_enabled = draft.enabled && draft.start_action == StartAction::Hold;
        for id in [ID_RAD_BTN_LEFT, ID_RAD_BTN_RIGHT, ID_RAD_ACT_HOLD, ID_RAD_ACT_DBL] {
            set_enabled(hwnd, id, any_enabled);
        }
        for id in [
            ID_LBL_DUR,
            ID_TRK_DUR,
            ID_BTN_MINUS,
            ID_VAL_DUR,
            ID_BTN_PLUS,
            ID_LBL_PRESET,
        ] {
            set_enabled(hwnd, id, hold_enabled);
        }
        for i in 0..HOLD_QUICK_PRESETS_MS.len() {
            set_enabled(hwnd, ID_BTN_PRESET_BASE + i as i32, hold_enabled);
        }
    }
}

unsafe extern "system" fn dlg_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let hdc = HDC(wparam.0 as *mut _);
            let ctrl = HWND(lparam.0 as *mut _);
            let (brush, is_muted) = DLG_STATE.with(|cell| {
                let b = cell
                    .try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|d| d.bg_brush))
                    .unwrap_or_default();
                let hint_h = GetDlgItem(hwnd, ID_LBL_HINT).ok();
                let stop_h = GetDlgItem(hwnd, ID_LBL_STOP).ok();
                let muted = Some(ctrl) == hint_h || Some(ctrl) == stop_h;
                (b, muted)
            });
            SetBkMode(hdc, TRANSPARENT);
            SetBkColor(hdc, COLORREF(0x00F9_F9F9));
            if is_muted {
                SetTextColor(hdc, COLORREF(0x0066_6666));
            } else {
                SetTextColor(hdc, COLORREF(0x0022_2222));
            }
            return LRESULT(brush.0 as isize);
        }

        WM_HSCROLL => {
            let mut updated: Option<GestureSettings> = None;
            if let Ok(trk) = GetDlgItem(hwnd, ID_TRK_DUR) {
                let pos = SendMessageW(trk, TBM_GETPOS, WPARAM(0), LPARAM(0)).0 as u64;
                let ms = GestureSettings::normalize_duration(pos * HOLD_STEP_MS);
                DLG_STATE.with(|cell| {
                    if let Ok(mut g) = cell.try_borrow_mut() {
                        if let Some(d) = g.as_mut() {
                            if d.draft.duration_ms != ms {
                                d.draft.duration_ms = ms;
                                updated = Some(d.draft);
                            }
                        }
                    }
                });
            }
            if let Some(draft) = updated {
                set_text(hwnd, ID_VAL_DUR, &GestureSettings::format_duration(draft.duration_ms));
            }
            return LRESULT(0);
        }

        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let mut need_sync: Option<GestureSettings> = None;

            DLG_STATE.with(|cell| {
                if let Ok(mut g) = cell.try_borrow_mut() {
                    let Some(d) = g.as_mut() else {
                        return;
                    };
                    match id {
                        ID_CHK_ENABLE => {
                            let checked = is_checked(hwnd, ID_CHK_ENABLE);
                            d.draft.enabled = checked;
                            need_sync = Some(d.draft);
                        }
                        ID_RAD_BTN_LEFT => {
                            d.draft.start_button = StartButton::Left;
                            need_sync = Some(d.draft);
                        }
                        ID_RAD_BTN_RIGHT => {
                            d.draft.start_button = StartButton::Right;
                            need_sync = Some(d.draft);
                        }
                        ID_RAD_ACT_HOLD => {
                            d.draft.start_action = StartAction::Hold;
                            need_sync = Some(d.draft);
                        }
                        ID_RAD_ACT_DBL => {
                            d.draft.start_action = StartAction::DoubleClick;
                            need_sync = Some(d.draft);
                        }
                        ID_BTN_MINUS => {
                            let next = d.draft.duration_ms.saturating_sub(HOLD_STEP_MS);
                            d.draft.duration_ms = GestureSettings::normalize_duration(next);
                            need_sync = Some(d.draft);
                        }
                        ID_BTN_PLUS => {
                            let next = d.draft.duration_ms.saturating_add(HOLD_STEP_MS);
                            d.draft.duration_ms = GestureSettings::normalize_duration(next);
                            need_sync = Some(d.draft);
                        }
                        c if c >= ID_BTN_PRESET_BASE
                            && (c - ID_BTN_PRESET_BASE) < HOLD_QUICK_PRESETS_MS.len() as i32 =>
                        {
                            let idx = (c - ID_BTN_PRESET_BASE) as usize;
                            d.draft.duration_ms = HOLD_QUICK_PRESETS_MS[idx];
                            need_sync = Some(d.draft);
                        }
                        ID_BTN_RESET => {
                            d.draft = GestureSettings::default();
                            need_sync = Some(d.draft);
                        }
                        ID_BTN_OK => {
                            d.accepted = true;
                            d.done = true;
                        }
                        ID_BTN_CANCEL => {
                            d.accepted = false;
                            d.done = true;
                        }
                        _ => {}
                    }
                }
            });

            if let Some(draft) = need_sync {
                sync_controls_from_draft(hwnd, draft);
            }
            return LRESULT(0);
        }

        WM_CLOSE => {
            DLG_STATE.with(|cell| {
                if let Ok(mut g) = cell.try_borrow_mut() {
                    if let Some(d) = g.as_mut() {
                        d.accepted = false;
                        d.done = true;
                    }
                }
            });
            return LRESULT(0);
        }

        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn set_check(dlg: HWND, id: i32, checked: bool) {
    if let Ok(h) = GetDlgItem(dlg, id) {
        SendMessageW(
            h,
            BM_SETCHECK,
            WPARAM(if checked { BST_CHECKED } else { BST_UNCHECKED }),
            LPARAM(0),
        );
    }
}

unsafe fn is_checked(dlg: HWND, id: i32) -> bool {
    GetDlgItem(dlg, id)
        .map(|h| SendMessageW(h, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 as usize == BST_CHECKED)
        .unwrap_or(false)
}

unsafe fn set_enabled(dlg: HWND, id: i32, enabled: bool) {
    if let Ok(h) = GetDlgItem(dlg, id) {
        let _ = EnableWindow(h, enabled);
    }
}

unsafe fn set_text(dlg: HWND, id: i32, text: &str) {
    if let Ok(h) = GetDlgItem(dlg, id) {
        let w = to_wide(text);
        let _ = SetWindowTextW(h, PCWSTR(w.as_ptr()));
    }
}

fn create_font(face: &str, height: i32) -> HFONT {
    let w = to_wide(face);
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
            PCWSTR(w.as_ptr()),
        )
    }
}

fn cleanup_gdi(bg: HBRUSH, f1: HFONT, f2: HFONT) {
    unsafe {
        if !bg.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(bg.0));
        }
        if !f1.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(f1.0));
        }
        if !f2.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(f2.0));
        }
    }
}

fn monitor_metrics_at(pt: POINT) -> (f32, RECT) {
    unsafe {
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut scale = 1.0f32;
        let mut dx = 96u32;
        let mut dy = 96u32;
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok()
            && (72..=768).contains(&dx)
        {
            scale = dx as f32 / 96.0;
        }
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            return (scale, mi.rcWork);
        }
        (
            scale,
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
        )
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};

    #[test]
    fn native_settings_dialog_updates_controls_and_returns_saved_config() {
        let hinst: HINSTANCE = unsafe { GetModuleHandleW(None).unwrap().into() };

        // Drive the modal Win32 dialog from a helper thread:
        // 1) Select Right + DoubleClick -> 2) Switch back to Hold -> 3) Pick 0.8s preset + "+" (0.9s) -> 4) Click OK
        let driver = thread::spawn(|| {
            let cls = to_wide(DLG_CLASS_NAME);
            let mut dlg = HWND::default();
            for _ in 0..60 {
                dlg = unsafe { FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()) }
                    .unwrap_or_default();
                if !dlg.0.is_null() {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            assert!(!dlg.0.is_null(), "Settings dialog window must appear");
            unsafe {
                let _ = PostMessageW(dlg, WM_COMMAND, WPARAM(ID_RAD_BTN_RIGHT as usize), LPARAM(0));
                let _ = PostMessageW(dlg, WM_COMMAND, WPARAM(ID_RAD_ACT_DBL as usize), LPARAM(0));
                let _ = PostMessageW(dlg, WM_COMMAND, WPARAM(ID_RAD_ACT_HOLD as usize), LPARAM(0));
                // Preset index 1 is 800ms (0.8s), then "+" makes 900ms (0.9s)
                let _ = PostMessageW(
                    dlg,
                    WM_COMMAND,
                    WPARAM((ID_BTN_PRESET_BASE + 1) as usize),
                    LPARAM(0),
                );
                let _ = PostMessageW(dlg, WM_COMMAND, WPARAM(ID_BTN_PLUS as usize), LPARAM(0));
                let _ = PostMessageW(dlg, WM_COMMAND, WPARAM(ID_BTN_OK as usize), LPARAM(0));
            }
        });

        let saved = show_gesture_settings_dialog(
            hinst,
            POINT { x: 400, y: 400 },
            GestureSettings::default(),
        );
        driver.join().unwrap();

        assert_eq!(
            saved,
            Some(GestureSettings {
                enabled: true,
                start_button: StartButton::Right,
                start_action: StartAction::Hold,
                duration_ms: 900,
            })
        );
    }
}
