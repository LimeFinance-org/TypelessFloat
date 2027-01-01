use std::collections::{HashMap, VecDeque};
use std::mem::size_of;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::{Interface, VARIANT};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationElement,
    IUIAutomationSelectionItemPattern, IUIAutomationTextPattern, IUIAutomationTextRange,
    IUIAutomationTreeWalker, TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start,
    UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId, UIA_ComboBoxControlTypeId,
    UIA_CustomControlTypeId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    UIA_GroupControlTypeId, UIA_HeaderItemControlTypeId, UIA_HyperlinkControlTypeId,
    UIA_ImageControlTypeId, UIA_IsTextEditPatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId, UIA_MenuBarControlTypeId, UIA_MenuControlTypeId,
    UIA_MenuItemControlTypeId, UIA_RadioButtonControlTypeId, UIA_ScrollBarControlTypeId,
    UIA_SelectionItemPatternId, UIA_SliderControlTypeId, UIA_TabItemControlTypeId,
    UIA_TextPatternId, UIA_ThumbControlTypeId, UIA_TitleBarControlTypeId,
    UIA_ToolBarControlTypeId, UIA_ValueIsReadOnlyPropertyId, UIA_WindowControlTypeId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetAncestor, GetClassNameW, GetForegroundWindow,
    GetGUIThreadInfo, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow,
    PostMessageW, SendMessageTimeoutW, SetForegroundWindow, ShowWindow, WindowFromPoint, GA_ROOT,
    GUITHREADINFO, GWL_STYLE, SMTO_ABORTIFHUNG, SW_RESTORE, WM_APP,
};

use crate::config::log_line;
use crate::gesture::ScreenPt;

pub const WM_APP_PROBE_DONE: u32 = WM_APP + 20;
pub const WM_APP_RESTORE_DONE: u32 = WM_APP + 21;

const EM_GETSEL: u32 = 0x00B0;
const EM_SETSEL: u32 = 0x00B1;
const ES_READONLY: i32 = 0x0800;

// Wrap HWND for sending across threads (HWND is just a Win32 handle integer).
struct SendHwnd(usize);
impl SendHwnd {
    fn from_hwnd(h: HWND) -> Self {
        Self(h.0 as usize)
    }
    fn to_hwnd(&self) -> HWND {
        HWND(self.0 as *mut _)
    }
}

enum WorkerMsg {
    ProbeEditable {
        generation: u64,
        pt: ScreenPt,
        notify: SendHwnd,
    },
    CaptureCurrentFocus {
        reply: mpsc::SyncSender<Option<u64>>,
    },
    PromoteToSession {
        target_id: u64,
    },
    ReapplySessionSelection {
        target_id: u64,
    },
    RestoreSession {
        target_id: u64,
        request_id: u64,
        notify: SendHwnd,
    },
    ReleaseTarget {
        target_id: u64,
    },
    SnapshotIdleSelection,
    ClearRecentSelection,
    #[cfg(test)]
    ProbeSyncForTest {
        pt: ScreenPt,
        reply: mpsc::SyncSender<Option<u64>>,
    },
    #[cfg(test)]
    ProbeHandleForTest {
        hwnd: SendHwnd,
        reply: mpsc::SyncSender<Option<u64>>,
    },
    #[cfg(test)]
    RestoreSyncForTest {
        target_id: u64,
        reply: mpsc::SyncSender<bool>,
    },
    Shutdown,
}

pub struct UiaFocusService {
    tx: Sender<WorkerMsg>,
    join: Option<thread::JoinHandle<()>>,
}

impl UiaFocusService {
    pub fn new(self_pid: u32) -> Self {
        let (tx, rx) = mpsc::channel::<WorkerMsg>();
        let handle = thread::Builder::new()
            .name("typeless-uia-mta".to_string())
            .spawn(move || {
                run_uia_worker(self_pid, rx);
            })
            .expect("Failed to spawn UIA worker thread");
        Self {
            tx,
            join: Some(handle),
        }
    }

    pub fn probe_editable_async(&self, generation: u64, pt: ScreenPt, notify_hwnd: HWND) {
        let _ = self.tx.send(WorkerMsg::ProbeEditable {
            generation,
            pt,
            notify: SendHwnd::from_hwnd(notify_hwnd),
        });
    }

    pub fn capture_current_focus_sync(&self, timeout_ms: u64) -> Option<u64> {
        let (rtx, rrx) = mpsc::sync_channel(1);
        if self
            .tx
            .send(WorkerMsg::CaptureCurrentFocus { reply: rtx })
            .is_err()
        {
            return None;
        }
        rrx.recv_timeout(Duration::from_millis(timeout_ms))
            .ok()
            .flatten()
    }

    pub fn promote_to_session(&self, target_id: u64) {
        let _ = self.tx.send(WorkerMsg::PromoteToSession { target_id });
    }

    pub fn reapply_session_selection(&self, target_id: u64) {
        let _ = self
            .tx
            .send(WorkerMsg::ReapplySessionSelection { target_id });
    }

    pub fn restore_session_async(&self, target_id: u64, request_id: u64, notify_hwnd: HWND) {
        let _ = self.tx.send(WorkerMsg::RestoreSession {
            target_id,
            request_id,
            notify: SendHwnd::from_hwnd(notify_hwnd),
        });
    }

    pub fn release_target(&self, target_id: u64) {
        let _ = self.tx.send(WorkerMsg::ReleaseTarget { target_id });
    }

    pub fn snapshot_idle_selection(&self) {
        let _ = self.tx.send(WorkerMsg::SnapshotIdleSelection);
    }

    pub fn clear_recent_selection(&self) {
        let _ = self.tx.send(WorkerMsg::ClearRecentSelection);
    }

    #[cfg(test)]
    pub fn probe_sync_for_test_with_pump<F: FnMut()>(&self, pt: ScreenPt, mut pump: F) -> Option<u64> {
        let (rtx, rrx) = mpsc::sync_channel(1);
        self.tx
            .send(WorkerMsg::ProbeSyncForTest { pt, reply: rtx })
            .ok()?;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            pump();
            match rrx.try_recv() {
                Ok(v) => return v,
                Err(mpsc::TryRecvError::Empty) => thread::sleep(Duration::from_millis(5)),
                Err(mpsc::TryRecvError::Disconnected) => return None,
            }
        }
        None
    }

    #[cfg(test)]
    pub fn probe_handle_for_test_with_pump<F: FnMut()>(&self, hwnd: HWND, mut pump: F) -> Option<u64> {
        let (rtx, rrx) = mpsc::sync_channel(1);
        self.tx
            .send(WorkerMsg::ProbeHandleForTest {
                hwnd: SendHwnd::from_hwnd(hwnd),
                reply: rtx,
            })
            .ok()?;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            pump();
            match rrx.try_recv() {
                Ok(v) => return v,
                Err(mpsc::TryRecvError::Empty) => thread::sleep(Duration::from_millis(5)),
                Err(mpsc::TryRecvError::Disconnected) => return None,
            }
        }
        None
    }

    #[cfg(test)]
    pub fn restore_sync_for_test_with_pump<F: FnMut()>(&self, target_id: u64, mut pump: F) -> bool {
        let (rtx, rrx) = mpsc::sync_channel(1);
        if self
            .tx
            .send(WorkerMsg::RestoreSyncForTest {
                target_id,
                reply: rtx,
            })
            .is_err()
        {
            return false;
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            pump();
            match rrx.try_recv() {
                Ok(v) => return v,
                Err(mpsc::TryRecvError::Empty) => thread::sleep(Duration::from_millis(5)),
                Err(mpsc::TryRecvError::Disconnected) => return false,
            }
        }
        false
    }
}

impl Drop for UiaFocusService {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerMsg::Shutdown);
        if let Some(h) = self.join.take() {
            let _ = h.join();
        }
    }
}

/// Stored entirely on the MTA worker thread (never crosses COM apartments).
struct SelectionSnapshot {
    text_range: Option<IUIAutomationTextRange>,
    win32_sel: Option<(u32, u32)>,
}

struct StoredSelection {
    root_hwnd: HWND,
    target_hwnd: HWND,
    element: Option<IUIAutomationElement>,
    snapshot: SelectionSnapshot,
}

struct StoredTarget {
    root_hwnd: HWND,
    target_hwnd: HWND,
    screen_pt: ScreenPt,
    root_rect: RECT,
    input_element: Option<IUIAutomationElement>,
    browser_tab: Option<IUIAutomationElement>,
    saved_selection: Option<SelectionSnapshot>,
}

struct UiaWorkerState {
    self_pid: u32,
    uia: IUIAutomation,
    walker: IUIAutomationTreeWalker,
    next_id: u64,
    targets: HashMap<u64, StoredTarget>,
    recent_selection: Option<StoredSelection>,
}

fn run_uia_worker(self_pid: u32, rx: mpsc::Receiver<WorkerMsg>) {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        if hr.is_err() {
            log_line(&format!("UIA CoInitializeEx failed: {:?}", hr));
            return;
        }
    }

    let uia_opt = create_uia_instance();
    let Some(uia) = uia_opt else {
        log_line("UIA creation failed");
        unsafe { CoUninitialize() };
        return;
    };

    let walker = match unsafe { uia.ControlViewWalker() } {
        Ok(w) => w,
        Err(e) => {
            log_line(&format!("UIA ControlViewWalker failed: {:?}", e));
            unsafe { CoUninitialize() };
            return;
        }
    };

    let mut state = UiaWorkerState {
        self_pid,
        uia,
        walker,
        next_id: 1,
        targets: HashMap::new(),
        recent_selection: None,
    };

    while let Ok(msg) = rx.recv() {
        match msg {
            WorkerMsg::Shutdown => break,
            WorkerMsg::ClearRecentSelection => {
                state.recent_selection = None;
            }
            WorkerMsg::SnapshotIdleSelection => {
                // Brief settle so target window finishes updating selection after mouse-up / key-up.
                thread::sleep(Duration::from_millis(25));
                state.capture_idle_selection();
            }
            WorkerMsg::ProbeEditable {
                generation,
                pt,
                notify,
            } => {
                // Wait a tiny bit so WM_LBUTTONDOWN finishes focusing an inactive window/control.
                thread::sleep(Duration::from_millis(18));
                let mut target = state.probe_editable_at(pt);
                if target.is_none() {
                    // Retry once at +55ms in case a background window was still activating.
                    thread::sleep(Duration::from_millis(55));
                    target = state.probe_editable_at(pt);
                }

                let target_id = target.map(|t| state.insert_target(t)).unwrap_or(0);
                // Keep only a tiny cache of unpromoted targets so memory never grows.
                state.prune_stale_targets(target_id);
                unsafe {
                    let _ = PostMessageW(
                        notify.to_hwnd(),
                        WM_APP_PROBE_DONE,
                        WPARAM(generation as usize),
                        LPARAM(target_id as isize),
                    );
                }
            }
            WorkerMsg::CaptureCurrentFocus { reply } => {
                let id = state
                    .capture_current_focused_target()
                    .map(|t| state.insert_target(t));
                let _ = reply.send(id);
            }
            WorkerMsg::PromoteToSession { target_id } => {
                state.capture_browser_tab_for_target(target_id);
            }
            WorkerMsg::ReapplySessionSelection { target_id } => {
                thread::sleep(Duration::from_millis(35));
                state.reapply_selection_only(target_id);
            }
            WorkerMsg::RestoreSession {
                target_id,
                request_id,
                notify,
            } => {
                state.restore_target(target_id);
                unsafe {
                    let _ = PostMessageW(
                        notify.to_hwnd(),
                        WM_APP_RESTORE_DONE,
                        WPARAM(request_id as usize),
                        LPARAM(target_id as isize),
                    );
                }
            }
            WorkerMsg::ReleaseTarget { target_id } => {
                state.targets.remove(&target_id);
            }
            #[cfg(test)]
            WorkerMsg::ProbeSyncForTest { pt, reply } => {
                let id = state.probe_editable_at(pt).map(|t| state.insert_target(t));
                let _ = reply.send(id);
            }
            #[cfg(test)]
            WorkerMsg::ProbeHandleForTest { hwnd, reply } => {
                let h = hwnd.to_hwnd();
                let id = state.probe_editable_by_hwnd(h).map(|t| state.insert_target(t));
                let _ = reply.send(id);
            }
            #[cfg(test)]
            WorkerMsg::RestoreSyncForTest { target_id, reply } => {
                let ok = state.restore_target(target_id);
                let _ = reply.send(ok);
            }
        }
    }

    drop(state);
    unsafe { CoUninitialize() };
}

fn create_uia_instance() -> Option<IUIAutomation> {
    unsafe {
        if let Ok(uia2) = CoCreateInstance::<_, IUIAutomation2>(
            &CUIAutomation8,
            None,
            CLSCTX_INPROC_SERVER,
        ) {
            let _ = uia2.SetConnectionTimeout(150);
            let _ = uia2.SetTransactionTimeout(250);
            if let Ok(base) = uia2.cast::<IUIAutomation>() {
                return Some(base);
            }
        }
        CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
    }
}

impl UiaWorkerState {
    fn insert_target(&mut self, target: StoredTarget) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.targets.insert(id, target);
        id
    }

    fn prune_stale_targets(&mut self, keep_id: u64) {
        if self.targets.len() > 8 {
            self.targets.retain(|&k, _| k == keep_id || k + 4 >= self.next_id);
        }
    }

    fn is_self_hwnd(&self, hwnd: HWND) -> bool {
        if hwnd.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        pid == self.self_pid
    }

    #[cfg(test)]
    fn probe_editable_by_hwnd(&mut self, hit_hwnd: HWND) -> Option<StoredTarget> {
        let root_hwnd = unsafe { GetAncestor(hit_hwnd, GA_ROOT) };
        let mut root_rect = RECT::default();
        unsafe {
            let _ = GetWindowRect(root_hwnd, &mut root_rect);
        }
        let el = unsafe { self.uia.ElementFromHandle(hit_hwnd) }.ok()?;
        let edit_el = self.find_editable_ancestor(&el, hit_hwnd)?;
        let saved_sel = self.resolve_selection_for_start(root_hwnd, hit_hwnd, Some(&edit_el));
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(hit_hwnd, &mut r);
        }
        Some(StoredTarget {
            root_hwnd,
            target_hwnd: hit_hwnd,
            screen_pt: ScreenPt::new((r.left + r.right) / 2, (r.top + r.bottom) / 2),
            root_rect,
            input_element: Some(edit_el),
            browser_tab: None,
            saved_selection: saved_sel,
        })
    }

    fn probe_editable_at(&mut self, pt: ScreenPt) -> Option<StoredTarget> {
        let hit_hwnd = unsafe { WindowFromPoint(POINT { x: pt.x, y: pt.y }) };
        if hit_hwnd.0.is_null() || self.is_self_hwnd(hit_hwnd) {
            return None;
        }
        let root_hwnd = unsafe { GetAncestor(hit_hwnd, GA_ROOT) };
        if root_hwnd.0.is_null() || self.is_self_hwnd(root_hwnd) {
            return None;
        }
        let mut root_rect = RECT::default();
        unsafe {
            let _ = GetWindowRect(root_hwnd, &mut root_rect);
        }

        let mut hit_pid = 0u32;
        let hit_tid = unsafe { GetWindowThreadProcessId(hit_hwnd, Some(&mut hit_pid)) };

        // 1. Primary path: UIA3 ElementFromPoint + walk up to 12 ancestors
        let mut matched_el: Option<IUIAutomationElement> = None;
        if let Ok(el) = unsafe { self.uia.ElementFromPoint(POINT { x: pt.x, y: pt.y }) } {
            if let Ok(el_pid) = unsafe { el.CurrentProcessId() } {
                if el_pid as u32 == self.self_pid {
                    return None;
                }
            }
            matched_el = self.find_editable_ancestor(&el, hit_hwnd);
        }

        // 2. Fallback A: UIA3 GetFocusedElement() if it belongs to same process and contains `pt`
        if matched_el.is_none() {
            if let Ok(focused) = unsafe { self.uia.GetFocusedElement() } {
                let same_proc = unsafe { focused.CurrentProcessId() }
                    .map(|p| p as u32 == hit_pid && p as u32 != self.self_pid)
                    .unwrap_or(false);
                if same_proc {
                    if let Some(edit) = self.find_editable_ancestor(&focused, hit_hwnd) {
                        if element_contains_point(&edit, pt, 10) {
                            matched_el = Some(edit);
                        }
                    }
                }
            }
        }

        // 3. Fallback B: Win32 Caret check via GetGUIThreadInfo (covers custom/legacy/self-drawn editors)
        let mut target_hwnd = hit_hwnd;
        if matched_el.is_none() {
            if let Some(caret_hwnd) = check_active_caret_fallback(hit_tid, hit_hwnd, pt) {
                target_hwnd = caret_hwnd;
                // Keep whatever focused UIA element exists as optional helper
                let opt_focused = unsafe { self.uia.GetFocusedElement() }.ok();
                let saved_sel = self.resolve_selection_for_start(
                    root_hwnd,
                    target_hwnd,
                    opt_focused.as_ref(),
                );
                return Some(StoredTarget {
                    root_hwnd,
                    target_hwnd,
                    screen_pt: pt,
                    root_rect,
                    input_element: opt_focused,
                    browser_tab: None,
                    saved_selection: saved_sel,
                });
            }
            return None;
        }

        let edit_el = matched_el.unwrap();
        if let Ok(nh) = unsafe { edit_el.CurrentNativeWindowHandle() } {
            if !nh.0.is_null() {
                target_hwnd = nh;
            }
        }

        let saved_sel = self.resolve_selection_for_start(root_hwnd, target_hwnd, Some(&edit_el));
        Some(StoredTarget {
            root_hwnd,
            target_hwnd,
            screen_pt: pt,
            root_rect,
            input_element: Some(edit_el),
            browser_tab: None,
            saved_selection: saved_sel,
        })
    }

    fn capture_current_focused_target(&mut self) -> Option<StoredTarget> {
        let fg = unsafe { GetForegroundWindow() };
        if fg.0.is_null() || self.is_self_hwnd(fg) {
            return None;
        }
        let root_hwnd = unsafe { GetAncestor(fg, GA_ROOT) };
        let root_hwnd = if root_hwnd.0.is_null() { fg } else { root_hwnd };
        let mut root_rect = RECT::default();
        unsafe {
            let _ = GetWindowRect(root_hwnd, &mut root_rect);
        }

        let focused = unsafe { self.uia.GetFocusedElement() }.ok();
        let mut target_hwnd = fg;
        let mut screen_pt = ScreenPt::new(
            (root_rect.left + root_rect.right) / 2,
            (root_rect.top + root_rect.bottom) / 2,
        );

        let mut input_el = None;
        if let Some(el) = focused {
            let is_self = unsafe { el.CurrentProcessId() }
                .map(|p| p as u32 == self.self_pid)
                .unwrap_or(false);
            if !is_self {
                if let Ok(nh) = unsafe { el.CurrentNativeWindowHandle() } {
                    if !nh.0.is_null() {
                        target_hwnd = nh;
                    }
                }
                if let Ok(r) = unsafe { el.CurrentBoundingRectangle() } {
                    if r.right > r.left && r.bottom > r.top {
                        screen_pt = ScreenPt::new((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                    }
                }
                input_el = Some(el);
            }
        }

        let saved_sel = self.resolve_selection_for_start(root_hwnd, target_hwnd, input_el.as_ref());
        Some(StoredTarget {
            root_hwnd,
            target_hwnd,
            screen_pt,
            root_rect,
            input_element: input_el,
            browser_tab: None,
            saved_selection: saved_sel,
        })
    }

    /// Walks up at most 12 ControlView ancestors looking for an editable control.
    /// Explicitly does NOT skip password fields (`CurrentIsPassword`).
    fn find_editable_ancestor(
        &self,
        start: &IUIAutomationElement,
        hit_hwnd: HWND,
    ) -> Option<IUIAutomationElement> {
        let mut cur = Some(start.clone());
        for _ in 0..12 {
            let el = cur?;
            // Disabled controls cannot receive typed text.
            if let Ok(enabled) = unsafe { el.CurrentIsEnabled() } {
                if !enabled.as_bool() {
                    return None;
                }
            }

            let ct = unsafe { el.CurrentControlType() }.ok()?;
            // 1. Check editable FIRST (handles inline Edit inside ListItem/TreeItem/etc.).
            if self.is_element_editable(&el, ct, hit_hwnd) {
                return Some(el);
            }

            // 2. Stop at non-input UI barriers (buttons, links, images, menus, window chrome).
            if is_barrier_control_type(ct) {
                return None;
            }

            // 3. Stop if we hit a non-editable root Document (regular read-only web page).
            if ct == UIA_DocumentControlTypeId {
                return None;
            }

            cur = unsafe { self.walker.GetParentElement(&el) }.ok();
        }
        None
    }

    fn is_element_editable(
        &self,
        el: &IUIAutomationElement,
        ct: windows::Win32::UI::Accessibility::UIA_CONTROLTYPE_ID,
        fallback_hwnd: HWND,
    ) -> bool {
        // Explicit NOTE: We intentionally do NOT check/skip `CurrentIsPassword()`!
        let value_avail = get_bool_prop(el, UIA_IsValuePatternAvailablePropertyId).unwrap_or(false);
        let value_readonly = get_bool_prop(el, UIA_ValueIsReadOnlyPropertyId);

        if ct == UIA_EditControlTypeId {
            // Password boxes or custom Edit boxes may not expose ValuePattern; allow unless explicitly read-only.
            if value_readonly == Some(true) {
                return false;
            }
            if is_win32_edit_readonly(el, fallback_hwnd) {
                return false;
            }
            return true;
        }

        if ct == UIA_ComboBoxControlTypeId {
            return value_avail && value_readonly == Some(false);
        }

        if ct == UIA_DocumentControlTypeId
            || ct == UIA_GroupControlTypeId
            || ct == UIA_CustomControlTypeId
        {
            if value_avail && value_readonly == Some(false) {
                return true;
            }
            if get_bool_prop(el, UIA_IsTextEditPatternAvailablePropertyId) == Some(true)
                && value_readonly != Some(true)
            {
                return true;
            }
            if let Ok(aria) = unsafe { el.CurrentAriaRole() } {
                let role = aria.to_string().to_ascii_lowercase();
                if matches!(role.as_str(), "textbox" | "searchbox" | "combobox") {
                    let aria_ro = unsafe { el.CurrentAriaProperties() }
                        .map(|p| p.to_string().to_ascii_lowercase().contains("readonly=true"))
                        .unwrap_or(false);
                    if !aria_ro && value_readonly != Some(true) {
                        return true;
                    }
                }
            }
            if is_known_native_edit_class(el, fallback_hwnd)
                && !is_win32_edit_readonly(el, fallback_hwnd)
            {
                return true;
            }
        }

        false
    }

    fn capture_idle_selection(&mut self) {
        let fg = unsafe { GetForegroundWindow() };
        if fg.0.is_null() || self.is_self_hwnd(fg) {
            return;
        }
        let root_hwnd = unsafe { GetAncestor(fg, GA_ROOT) };
        let root_hwnd = if root_hwnd.0.is_null() { fg } else { root_hwnd };

        let focused = unsafe { self.uia.GetFocusedElement() }.ok();
        let mut target_hwnd = fg;
        if let Some(ref el) = focused {
            if let Ok(nh) = unsafe { el.CurrentNativeWindowHandle() } {
                if !nh.0.is_null() {
                    target_hwnd = nh;
                }
            }
        } else {
            let tid = unsafe { GetWindowThreadProcessId(fg, None) };
            if let Some(fh) = get_gui_focus_hwnd(tid) {
                target_hwnd = fh;
            }
        }

        if let Some(snap) = capture_live_selection(focused.as_ref(), target_hwnd) {
            self.recent_selection = Some(StoredSelection {
                root_hwnd,
                target_hwnd,
                element: focused,
                snapshot: snap,
            });
        } else {
            // Selection is now empty (e.g., user single-clicked to deselect) -> clear stale snapshot.
            self.recent_selection = None;
        }
    }

    fn resolve_selection_for_start(
        &mut self,
        root_hwnd: HWND,
        target_hwnd: HWND,
        element: Option<&IUIAutomationElement>,
    ) -> Option<SelectionSnapshot> {
        // 1. Prefer live non-empty selection if still active (Chrome on selection, floating button click, etc.)
        if let Some(live) = capture_live_selection(element, target_hwnd) {
            return Some(live);
        }

        // 2. Otherwise promote recent pre-press selection if it belongs to the exact same input box.
        let matches = self.recent_selection.as_ref().map_or(false, |rec| {
            if rec.root_hwnd != root_hwnd {
                return false;
            }
            if let (Some(a), Some(b)) = (rec.element.as_ref(), element) {
                if unsafe { self.uia.CompareElements(a, b) }
                    .map(|ok| ok.as_bool())
                    .unwrap_or(false)
                {
                    return true;
                }
            }
            !rec.target_hwnd.0.is_null() && rec.target_hwnd == target_hwnd
        });

        if matches {
            self.recent_selection.take().map(|r| r.snapshot)
        } else {
            None
        }
    }

    fn capture_browser_tab_for_target(&mut self, target_id: u64) {
        let Some(root_hwnd) = self.targets.get(&target_id).map(|t| t.root_hwnd) else {
            return;
        };
        let tab = self.find_selected_browser_tab(root_hwnd);
        if let Some(t) = self.targets.get_mut(&target_id) {
            t.browser_tab = tab;
        }
    }

    /// Shallow breadth-first traversal (depth <= 6, skips Document subtrees) to find the active browser TabItem.
    fn find_selected_browser_tab(&self, root_hwnd: HWND) -> Option<IUIAutomationElement> {
        let root_el = unsafe { self.uia.ElementFromHandle(root_hwnd) }.ok()?;
        let mut queue: VecDeque<(IUIAutomationElement, u8)> = VecDeque::new();
        queue.push_back((root_el, 0));
        let mut visited = 0usize;

        while let Some((node, depth)) = queue.pop_front() {
            visited += 1;
            if visited > 140 {
                break;
            }
            if let Ok(ct) = unsafe { node.CurrentControlType() } {
                if ct == UIA_DocumentControlTypeId {
                    // Never scan deep web page DOM!
                    continue;
                }
                if ct == UIA_TabItemControlTypeId {
                    if let Ok(pat_unk) = unsafe { node.GetCurrentPattern(UIA_SelectionItemPatternId) }
                    {
                        if let Ok(sel) = pat_unk.cast::<IUIAutomationSelectionItemPattern>() {
                            if unsafe { sel.CurrentIsSelected() }
                                .map(|b| b.as_bool())
                                .unwrap_or(false)
                            {
                                return Some(node);
                            }
                        }
                    }
                    continue;
                }
            }

            if depth >= 6 {
                continue;
            }
            let Ok(mut child) = (unsafe { self.walker.GetFirstChildElement(&node) }) else {
                continue;
            };
            let mut sibling_count = 0usize;
            loop {
                queue.push_back((child.clone(), depth + 1));
                sibling_count += 1;
                if sibling_count >= 32 {
                    break;
                }
                match unsafe { self.walker.GetNextSiblingElement(&child) } {
                    Ok(next) => child = next,
                    Err(_) => break,
                }
            }
        }
        None
    }

    fn reapply_selection_only(&self, target_id: u64) {
        let Some(target) = self.targets.get(&target_id) else {
            return;
        };
        let Some(ref saved) = target.saved_selection else {
            return;
        };
        // Only reapply if user is still on the same foreground window.
        let fg = unsafe { GetForegroundWindow() };
        let fg_root = unsafe { GetAncestor(fg, GA_ROOT) };
        if fg != target.root_hwnd && fg_root != target.root_hwnd {
            return;
        }
        if capture_live_selection(target.input_element.as_ref(), target.target_hwnd).is_some() {
            return;
        }
        apply_saved_selection(saved, target.target_hwnd);
    }

    fn restore_target(&self, target_id: u64) -> bool {
        let Some(target) = self.targets.get(&target_id) else {
            return false;
        };
        if !unsafe { IsWindow(target.root_hwnd) }.as_bool() {
            log_line("restore focus: original window no longer exists");
            return false;
        }

        let already_same_window = is_foreground_root(target.root_hwnd);
        let already_same_element = already_same_window && self.is_focused_on_target(target);

        if !already_same_element {
            // 1. Restore & bring original top-level window to foreground
            if !already_same_window {
                force_foreground_window(target.root_hwnd);
                wait_until_foreground(target.root_hwnd, 90);
            }

            // 2. If user switched browser tabs in the same window, switch back to original TabItem
            if let Some(ref tab) = target.browser_tab {
                if let Ok(pat_unk) = unsafe { tab.GetCurrentPattern(UIA_SelectionItemPatternId) } {
                    if let Ok(sel) = pat_unk.cast::<IUIAutomationSelectionItemPattern>() {
                        let is_selected = unsafe { sel.CurrentIsSelected() }
                            .map(|b| b.as_bool())
                            .unwrap_or(true);
                        if !is_selected {
                            let _ = unsafe { sel.Select() };
                            thread::sleep(Duration::from_millis(65));
                        }
                    }
                }
            }

            // 3. Focus original UIA input element (fallback: Win32 child SetFocus / point re-probe)
            let mut focused_ok = false;
            if let Some(ref el) = target.input_element {
                if unsafe { el.SetFocus() }.is_ok() {
                    focused_ok = true;
                }
            }

            if !focused_ok && unsafe { IsWindow(target.target_hwnd) }.as_bool() {
                if target.target_hwnd != target.root_hwnd {
                    set_win32_child_focus(target.target_hwnd);
                    focused_ok = true;
                }
            }

            if !focused_ok && is_foreground_root(target.root_hwnd) {
                // If Chromium recreated DOM wrapper after tab switch and window hasn't moved, re-probe at original point.
                let mut cur_rect = RECT::default();
                if unsafe { GetWindowRect(target.root_hwnd, &mut cur_rect) }.is_ok()
                    && (cur_rect.left - target.root_rect.left).abs() <= 4
                    && (cur_rect.top - target.root_rect.top).abs() <= 4
                {
                    if let Ok(el) = unsafe {
                        self.uia.ElementFromPoint(POINT {
                            x: target.screen_pt.x,
                            y: target.screen_pt.y,
                        })
                    } {
                        if let Some(edit) = self.find_editable_ancestor(&el, target.target_hwnd) {
                            let _ = unsafe { edit.SetFocus() };
                        }
                    }
                }
            }

            thread::sleep(Duration::from_millis(45));
        }

        // 4. Restore saved text selection if any (so Typeless overwrites selected text!)
        if let Some(ref saved) = target.saved_selection {
            let live_exists =
                capture_live_selection(target.input_element.as_ref(), target.target_hwnd).is_some();
            if !live_exists {
                apply_saved_selection(saved, target.target_hwnd);
                thread::sleep(Duration::from_millis(35));
            }
        }

        true
    }

    fn is_focused_on_target(&self, target: &StoredTarget) -> bool {
        if let (Some(ref want), Ok(cur)) = (&target.input_element, unsafe { self.uia.GetFocusedElement() }) {
            if unsafe { self.uia.CompareElements(want, &cur) }
                .map(|b| b.as_bool())
                .unwrap_or(false)
            {
                return true;
            }
        }
        let tid = unsafe { GetWindowThreadProcessId(target.root_hwnd, None) };
        if let Some(fh) = get_gui_focus_hwnd(tid) {
            if !target.target_hwnd.0.is_null() && fh == target.target_hwnd {
                return true;
            }
        }
        false
    }
}

fn is_barrier_control_type(ct: windows::Win32::UI::Accessibility::UIA_CONTROLTYPE_ID) -> bool {
    ct == UIA_ButtonControlTypeId
        || ct == UIA_HyperlinkControlTypeId
        || ct == UIA_ImageControlTypeId
        || ct == UIA_MenuItemControlTypeId
        || ct == UIA_MenuControlTypeId
        || ct == UIA_MenuBarControlTypeId
        || ct == UIA_TabItemControlTypeId
        || ct == UIA_CheckBoxControlTypeId
        || ct == UIA_RadioButtonControlTypeId
        || ct == UIA_SliderControlTypeId
        || ct == UIA_ScrollBarControlTypeId
        || ct == UIA_ToolBarControlTypeId
        || ct == UIA_TitleBarControlTypeId
        || ct == UIA_ThumbControlTypeId
        || ct == UIA_HeaderItemControlTypeId
        || ct == UIA_WindowControlTypeId
}

fn get_bool_prop(
    el: &IUIAutomationElement,
    prop_id: windows::Win32::UI::Accessibility::UIA_PROPERTY_ID,
) -> Option<bool> {
    let val: VARIANT = unsafe { el.GetCurrentPropertyValue(prop_id) }.ok()?;
    bool::try_from(&val).ok()
}

fn element_contains_point(el: &IUIAutomationElement, pt: ScreenPt, pad: i32) -> bool {
    let Ok(r) = (unsafe { el.CurrentBoundingRectangle() }) else {
        return false;
    };
    if r.right <= r.left || r.bottom <= r.top {
        return false;
    }
    pt.x >= r.left - pad && pt.x <= r.right + pad && pt.y >= r.top - pad && pt.y <= r.bottom + pad
}

fn hwnd_class_name(hwnd: HWND) -> String {
    if hwnd.0.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn is_known_native_edit_class(el: &IUIAutomationElement, fallback_hwnd: HWND) -> bool {
    let hwnd = unsafe { el.CurrentNativeWindowHandle() }
        .ok()
        .filter(|h| !h.0.is_null())
        .unwrap_or(fallback_hwnd);
    let cls = hwnd_class_name(hwnd);
    let lower = cls.to_ascii_lowercase();
    lower == "edit"
        || lower.starts_with("richedit")
        || lower.contains("scintilla")
        || lower == "_wwg"
}

fn is_win32_edit_readonly(el: &IUIAutomationElement, fallback_hwnd: HWND) -> bool {
    let hwnd = unsafe { el.CurrentNativeWindowHandle() }
        .ok()
        .filter(|h| !h.0.is_null())
        .unwrap_or(fallback_hwnd);
    let cls = hwnd_class_name(hwnd).to_ascii_lowercase();
    if cls == "edit" || cls.starts_with("richedit") {
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) };
        return (style & ES_READONLY) != 0;
    }
    false
}

fn check_active_caret_fallback(thread_id: u32, hit_hwnd: HWND, pt: ScreenPt) -> Option<HWND> {
    if thread_id == 0 {
        return None;
    }
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetGUIThreadInfo(thread_id, &mut gui) }.is_err() {
        return None;
    }
    if gui.hwndCaret.0.is_null() {
        return None;
    }
    let caret_non_empty =
        gui.rcCaret.right > gui.rcCaret.left || gui.rcCaret.bottom > gui.rcCaret.top;
    if !caret_non_empty {
        return None;
    }
    if gui.hwndCaret != hit_hwnd && gui.hwndFocus != hit_hwnd {
        // Also check if `pt` falls inside `gui.hwndCaret`'s screen rect.
        let mut r = RECT::default();
        if unsafe { GetWindowRect(gui.hwndCaret, &mut r) }.is_err() {
            return None;
        }
        if pt.x < r.left || pt.x > r.right || pt.y < r.top || pt.y > r.bottom {
            return None;
        }
    }
    // Still exclude classic Win32 ES_READONLY edit controls.
    let cls = hwnd_class_name(gui.hwndCaret).to_ascii_lowercase();
    if (cls == "edit" || cls.starts_with("richedit"))
        && (unsafe { GetWindowLongW(gui.hwndCaret, GWL_STYLE) } & ES_READONLY) != 0
    {
        return None;
    }
    Some(gui.hwndCaret)
}

fn get_gui_focus_hwnd(thread_id: u32) -> Option<HWND> {
    if thread_id == 0 {
        return None;
    }
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetGUIThreadInfo(thread_id, &mut gui) }.is_ok() && !gui.hwndFocus.0.is_null() {
        Some(gui.hwndFocus)
    } else {
        None
    }
}

fn capture_live_selection(
    el: Option<&IUIAutomationElement>,
    target_hwnd: HWND,
) -> Option<SelectionSnapshot> {
    let mut uia_range: Option<IUIAutomationTextRange> = None;

    if let Some(el) = el {
        if let Ok(pat_unk) = unsafe { el.GetCurrentPattern(UIA_TextPatternId) } {
            if let Ok(text_pat) = pat_unk.cast::<IUIAutomationTextPattern>() {
                if let Ok(ranges) = unsafe { text_pat.GetSelection() } {
                    let count = unsafe { ranges.Length() }.unwrap_or(0);
                    for i in 0..count {
                        if let Ok(r) = unsafe { ranges.GetElement(i) } {
                            let cmp = unsafe {
                                r.CompareEndpoints(
                                    TextPatternRangeEndpoint_Start,
                                    &r,
                                    TextPatternRangeEndpoint_End,
                                )
                            }
                            .unwrap_or(0);
                            if cmp != 0 {
                                if let Ok(cloned) = unsafe { r.Clone() } {
                                    uia_range = Some(cloned);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let win32_sel = query_win32_selection(target_hwnd);

    if uia_range.is_some() || win32_sel.is_some() {
        Some(SelectionSnapshot {
            text_range: uia_range,
            win32_sel,
        })
    } else {
        None
    }
}

fn query_win32_selection(hwnd: HWND) -> Option<(u32, u32)> {
    if hwnd.0.is_null() {
        return None;
    }
    let cls = hwnd_class_name(hwnd).to_ascii_lowercase();
    if cls != "edit" && !cls.starts_with("richedit") {
        return None;
    }
    let mut start = 0u32;
    let mut end = 0u32;
    let mut res = 0usize;
    let ok = unsafe {
        SendMessageTimeoutW(
            hwnd,
            EM_GETSEL,
            WPARAM(&mut start as *mut u32 as usize),
            LPARAM(&mut end as *mut u32 as isize),
            SMTO_ABORTIFHUNG,
            80,
            Some(&mut res),
        )
    };
    if ok.0 != 0 && end > start {
        Some((start, end))
    } else {
        None
    }
}

fn apply_saved_selection(saved: &SelectionSnapshot, target_hwnd: HWND) {
    let mut restored = false;
    if let Some(ref range) = saved.text_range {
        if unsafe { range.Select() }.is_ok() {
            restored = true;
        }
    }
    if !restored {
        if let Some((start, end)) = saved.win32_sel {
            if !target_hwnd.0.is_null() && unsafe { IsWindow(target_hwnd) }.as_bool() {
                let mut res = 0usize;
                unsafe {
                    let _ = SendMessageTimeoutW(
                        target_hwnd,
                        EM_SETSEL,
                        WPARAM(start as usize),
                        LPARAM(end as isize),
                        SMTO_ABORTIFHUNG,
                        80,
                        Some(&mut res),
                    );
                }
            }
        }
    }
}

fn is_foreground_root(root_hwnd: HWND) -> bool {
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return false;
    }
    if fg == root_hwnd {
        return true;
    }
    unsafe { GetAncestor(fg, GA_ROOT) == root_hwnd }
}

fn force_foreground_window(target: HWND) {
    unsafe {
        if IsIconic(target).as_bool() {
            let _ = ShowWindow(target, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let target_tid = GetWindowThreadProcessId(target, None);
        let cur_tid = GetCurrentThreadId();

        let attached_fg = fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
        let attached_target =
            target_tid != 0 && target_tid != cur_tid && target_tid != fg_tid && AttachThreadInput(cur_tid, target_tid, true).as_bool();

        let _ = BringWindowToTop(target);
        let _ = SetForegroundWindow(target);

        if attached_target {
            let _ = AttachThreadInput(cur_tid, target_tid, false);
        }
        if attached_fg {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
    }
}

fn set_win32_child_focus(child: HWND) {
    unsafe {
        let target_tid = GetWindowThreadProcessId(child, None);
        let cur_tid = GetCurrentThreadId();
        let attached = target_tid != 0 && target_tid != cur_tid && AttachThreadInput(cur_tid, target_tid, true).as_bool();
        let _ = SetFocus(child);
        if attached {
            let _ = AttachThreadInput(cur_tid, target_tid, false);
        }
    }
}

fn wait_until_foreground(target: HWND, max_ms: u64) {
    let deadline = Instant::now() + Duration::from_millis(max_ms);
    while Instant::now() < deadline {
        if is_foreground_root(target) {
            return;
        }
        thread::sleep(Duration::from_millis(12));
    }
}

pub fn current_pid() -> u32 {
    unsafe { GetCurrentProcessId() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::PCWSTR;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW,
        RegisterClassW, SendMessageW, TranslateMessage, ES_PASSWORD, MSG, PM_REMOVE,
        SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_SETTEXT, WNDCLASSW, WS_CHILD,
        WS_DISABLED, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };

    fn to_w(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn test_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    fn pump_messages_for(ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        unsafe {
            let mut msg = MSG::default();
            while Instant::now() < end {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    #[test]
    fn uia_detects_edit_and_password_rejects_readonly_disabled_button_and_restores_focus_and_selection() {
        // Use a fake self_pid (u32::MAX) so our test windows are treated like external app windows!
        let svc = UiaFocusService::new(u32::MAX);

        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let hinst: windows::Win32::Foundation::HINSTANCE = GetModuleHandleW(None).unwrap().into();
            let cls = to_w("TypelessFloatUiaTestWnd");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(test_wndproc),
                hInstance: hinst,
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let title_a = to_w("TestWindowA");
            let win_a = CreateWindowExW(
                WS_EX_TOPMOST,
                PCWSTR(cls.as_ptr()),
                PCWSTR(title_a.as_ptr()),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                120,
                120,
                460,
                320,
                None,
                None,
                hinst,
                None,
            )
            .unwrap();

            let edit_cls = to_w("EDIT");
            let btn_cls = to_w("BUTTON");

            // Normal Edit
            let edit_normal = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(edit_cls.as_ptr()),
                PCWSTR::null(),
                WS_CHILD | WS_VISIBLE,
                20,
                20,
                360,
                32,
                win_a,
                None,
                hinst,
                None,
            )
            .unwrap();
            let sample_text = to_w("Hello old world");
            SendMessageW(
                edit_normal,
                WM_SETTEXT,
                WPARAM(0),
                LPARAM(sample_text.as_ptr() as isize),
            );

            // Password Edit (must NOT be skipped!)
            let edit_pass = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(edit_cls.as_ptr()),
                PCWSTR::null(),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_PASSWORD as u32),
                20,
                64,
                360,
                32,
                win_a,
                None,
                hinst,
                None,
            )
            .unwrap();

            // ReadOnly Edit (must be rejected)
            let edit_ro = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(edit_cls.as_ptr()),
                PCWSTR::null(),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_READONLY as u32),
                20,
                108,
                360,
                32,
                win_a,
                None,
                hinst,
                None,
            )
            .unwrap();

            // Disabled Edit (must be rejected)
            let edit_dis = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(edit_cls.as_ptr()),
                PCWSTR::null(),
                WS_CHILD | WS_VISIBLE | WS_DISABLED,
                20,
                152,
                360,
                32,
                win_a,
                None,
                hinst,
                None,
            )
            .unwrap();

            // Button (must be rejected)
            let btn_txt = to_w("ClickMe");
            let btn = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(btn_cls.as_ptr()),
                PCWSTR(btn_txt.as_ptr()),
                WS_CHILD | WS_VISIBLE,
                20,
                196,
                140,
                34,
                win_a,
                None,
                hinst,
                None,
            )
            .unwrap();

            let _ = ShowWindow(win_a, SW_SHOW);
            let _ = SetForegroundWindow(win_a);
            let _ = SetFocus(edit_normal);
            // Select "old" (chars 6..9)
            SendMessageW(edit_normal, EM_SETSEL, WPARAM(6), LPARAM(9));
            pump_messages_for(120);

            let center_of = |h: HWND| -> ScreenPt {
                let mut r = RECT::default();
                let _ = GetWindowRect(h, &mut r);
                ScreenPt::new((r.left + r.right) / 2, (r.top + r.bottom) / 2)
            };

            let pump_once = || {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            };

            // 1. Verify editable vs non-editable detection directly via UIA3 ElementFromHandle
            // (works deterministically even if desktop is locked by LockScreenBackstopFrame).
            let target_edit = svc.probe_handle_for_test_with_pump(edit_normal, pump_once);
            assert!(target_edit.is_some(), "Normal EDIT must be detected as editable");

            let target_pass = svc.probe_handle_for_test_with_pump(edit_pass, pump_once);
            assert!(target_pass.is_some(), "Password EDIT must NOT be skipped");

            let target_ro = svc.probe_handle_for_test_with_pump(edit_ro, pump_once);
            assert!(target_ro.is_none(), "ReadOnly EDIT must be rejected");

            let target_dis = svc.probe_handle_for_test_with_pump(edit_dis, pump_once);
            assert!(target_dis.is_none(), "Disabled EDIT must be rejected");

            let target_btn = svc.probe_handle_for_test_with_pump(btn, pump_once);
            assert!(target_btn.is_none(), "Button must be rejected");

            // Also test coordinate hit-testing if the desktop is unlocked (not covered by LockScreen).
            let pt_edit = center_of(edit_normal);
            let desktop_unlocked = WindowFromPoint(POINT { x: pt_edit.x, y: pt_edit.y }) == edit_normal;
            if desktop_unlocked {
                assert!(
                    svc.probe_sync_for_test_with_pump(pt_edit, pump_once).is_some(),
                    "Point hit-test on normal EDIT must succeed on unlocked desktop"
                );
                assert!(
                    svc.probe_sync_for_test_with_pump(center_of(edit_pass), pump_once).is_some(),
                    "Point hit-test on password EDIT must succeed on unlocked desktop"
                );
                assert!(
                    svc.probe_sync_for_test_with_pump(center_of(btn), pump_once).is_none(),
                    "Point hit-test on Button must be rejected"
                );
            }

            // 2. Now collapse selection on edit_normal AND switch foreground to a second Window B!
            SendMessageW(edit_normal, EM_SETSEL, WPARAM(0), LPARAM(0));
            let title_b = to_w("TestWindowB");
            let win_b = CreateWindowExW(
                WS_EX_TOPMOST,
                PCWSTR(cls.as_ptr()),
                PCWSTR(title_b.as_ptr()),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                620,
                160,
                320,
                220,
                None,
                None,
                hinst,
                None,
            )
            .unwrap();
            let _ = ShowWindow(win_b, SW_SHOW);
            let _ = SetForegroundWindow(win_b);
            pump_messages_for(120);

            // 3. Restore target_edit (Window A + edit_normal + selection 6..9)
            let tid = target_edit.unwrap();
            let restored = svc.restore_sync_for_test_with_pump(tid, pump_once);
            pump_messages_for(80);
            assert!(restored, "RestoreFocus must succeed");
            if desktop_unlocked {
                assert_eq!(GetForegroundWindow(), win_a, "Foreground must return to Window A");
            }

            let mut s = 0u32;
            let mut e = 0u32;
            SendMessageW(
                edit_normal,
                EM_GETSEL,
                WPARAM(&mut s as *mut u32 as usize),
                LPARAM(&mut e as *mut u32 as isize),
            );
            assert_eq!((s, e), (6, 9), "Saved selection (6..9) must be accurately restored for overwrite");

            let _ = DestroyWindow(win_b);
            let _ = DestroyWindow(win_a);
        }
    }
}
