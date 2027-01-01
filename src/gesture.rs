/// Pure, deterministic gesture state machines for:
/// 1. Input-box Start via Left/Right Hold (with adaptive anti-flicker ring delay & 9px jitter cancel).
/// 2. Input-box Start via Left/Right Double-Click (with zero-delay outside-input right-click &
///    deferred context-menu suppression inside input boxes).
/// 3. Fixed anywhere Left Double-Click Stop (Click 1 passes, Click 2 swallowed).

use crate::config::StartButton;

pub const MAX_RING_DELAY_MS: u64 = 180;
pub const MIN_RING_DELAY_MS: u64 = 80;
pub const HOLD_JITTER_LOGICAL_PX: f32 = 9.0;
pub const DBLCLICK_RADIUS_LOGICAL_PX: f32 = 8.0;
pub const CLICK1_MAX_HOLD_MS: u64 = 350;
pub const CLICK2_UP_FALLBACK_MS: u64 = 220;
pub const RIGHT_DBLCLICK_DEFER_MAX_MS: u64 = 280;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenPt {
    pub x: i32,
    pub y: i32,
}

impl ScreenPt {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub fn dist_sq(self, other: Self) -> i64 {
        let dx = (self.x - other.x) as i64;
        let dy = (self.y - other.y) as i64;
        dx * dx + dy * dy
    }

    pub fn within_radius(self, other: Self, radius_px: i32) -> bool {
        let r = radius_px.max(1) as i64;
        self.dist_sq(other) <= r * r
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeVerdict {
    Pending,
    Confirmed { target_id: u64 },
    Rejected,
}

#[derive(Debug, Clone)]
pub struct HoldGestureState {
    generation: u64,
    active: bool,
    button: StartButton,
    origin: ScreenPt,
    last_pt: ScreenPt,
    began_ms: u64,
    duration_ms: u64,
    jitter_px: i32,
    probe: ProbeVerdict,
    triggered: bool,
}

impl HoldGestureState {
    pub fn new() -> Self {
        Self {
            generation: 0,
            active: false,
            button: StartButton::Left,
            origin: ScreenPt::new(0, 0),
            last_pt: ScreenPt::new(0, 0),
            began_ms: 0,
            duration_ms: 1000,
            jitter_px: 9,
            probe: ProbeVerdict::Pending,
            triggered: false,
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn last_point(&self) -> ScreenPt {
        self.last_pt
    }

    pub fn ring_delay_ms(duration_ms: u64) -> u64 {
        (duration_ms / 3).clamp(MIN_RING_DELAY_MS, MAX_RING_DELAY_MS)
    }

    /// Starts a candidate long-press hold and returns its unique generation token.
    pub fn begin(
        &mut self,
        button: StartButton,
        origin: ScreenPt,
        now_ms: u64,
        duration_ms: u64,
        jitter_px: i32,
    ) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.active = true;
        self.button = button;
        self.origin = origin;
        self.last_pt = origin;
        self.began_ms = now_ms;
        self.duration_ms = duration_ms.max(250);
        self.jitter_px = jitter_px.max(4);
        self.probe = ProbeVerdict::Pending;
        self.triggered = false;
        self.generation
    }

    /// Applies the async UIA probe result for `generation`. Returns `false` if stale or rejected.
    pub fn set_probe_result(&mut self, generation: u64, target_id: Option<u64>) -> bool {
        if !self.active || self.generation != generation {
            return false;
        }
        match target_id {
            Some(id) => {
                self.probe = ProbeVerdict::Confirmed { target_id: id };
                true
            }
            None => {
                self.probe = ProbeVerdict::Rejected;
                self.active = false;
                false
            }
        }
    }

    /// Updates cursor movement during hold. Returns `true` if the hold was cancelled by exceeding jitter.
    pub fn on_move(&mut self, pt: ScreenPt) -> bool {
        if !self.active {
            return false;
        }
        self.last_pt = pt;
        if !self.origin.within_radius(pt, self.jitter_px) {
            self.cancel();
            return true;
        }
        false
    }

    /// Returns `Some(progress)` in `(0.0..=1.0]` only once confirmed AND past adaptive ring delay.
    pub fn ring_progress(&self, now_ms: u64) -> Option<f64> {
        if !self.active || self.triggered {
            return None;
        }
        if !matches!(self.probe, ProbeVerdict::Confirmed { .. }) {
            return None;
        }
        let elapsed = now_ms.saturating_sub(self.began_ms);
        if elapsed < Self::ring_delay_ms(self.duration_ms) {
            return None;
        }
        let p = (elapsed as f64) / (self.duration_ms as f64);
        Some(p.clamp(0.0, 1.0))
    }

    /// Returns `Some((target_id, button))` exactly once when hold is confirmed and elapsed >= duration_ms.
    pub fn take_trigger_if_due(&mut self, now_ms: u64) -> Option<(u64, StartButton)> {
        if !self.active || self.triggered {
            return None;
        }
        let target_id = match self.probe {
            ProbeVerdict::Confirmed { target_id } => target_id,
            _ => return None,
        };
        let elapsed = now_ms.saturating_sub(self.began_ms);
        if elapsed >= self.duration_ms {
            self.triggered = true;
            self.active = false;
            return Some((target_id, self.button));
        }
        None
    }

    pub fn cancel(&mut self) {
        self.active = false;
        self.triggered = false;
        self.probe = ProbeVerdict::Rejected;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DblStartDownAction {
    Pass,
    PassAndProbe { generation: u64 },
    SwallowClick2Down,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DblStartUpAction {
    Pass,
    /// For Right Double-Click inside an input box: hold back Click 1's WM_RBUTTONUP for <= 280ms
    /// so no context menu pops up if Click 2 follows; if Click 2 never comes, replay right-click.
    SwallowDeferredRightClick1Up,
    SwallowClick2UpAndStart { target_id: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DblStartPollAction {
    None,
    Start { target_id: u64 },
    ReplayRightClick { pt: ScreenPt },
}

/// Deterministic input-box double-click Start detector for either Left or Right button.
#[derive(Debug, Clone)]
pub struct DoubleClickStartDetector {
    generation: u64,
    probe: ProbeVerdict,
    tracking_click1: bool,
    click1_down_pt: ScreenPt,
    click1_down_ms: u64,
    has_click1: bool,
    click1_pt: ScreenPt,
    deferred_right_click: Option<(ScreenPt, u64)>, // (pt, deadline_ms)
    swallow_click2_up: Option<(u64, u64)>,         // (target_id, click2_down_ms)
}

impl DoubleClickStartDetector {
    pub fn new() -> Self {
        Self {
            generation: 0,
            probe: ProbeVerdict::Rejected,
            tracking_click1: false,
            click1_down_pt: ScreenPt::new(0, 0),
            click1_down_ms: 0,
            has_click1: false,
            click1_pt: ScreenPt::new(0, 0),
            deferred_right_click: None,
            swallow_click2_up: None,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.tracking_click1
            || self.has_click1
            || self.deferred_right_click.is_some()
            || self.swallow_click2_up.is_some()
    }

    /// Cancels tracking. Returns any deferred right-click point that should NOT be lost if needed.
    pub fn reset(&mut self) {
        self.tracking_click1 = false;
        self.has_click1 = false;
        self.deferred_right_click = None;
        self.swallow_click2_up = None;
        self.probe = ProbeVerdict::Rejected;
    }

    pub fn on_button_down(
        &mut self,
        _button: StartButton,
        pt: ScreenPt,
        now_ms: u64,
        dbl_click_ms: u64,
        radius_px: i32,
        has_modifiers: bool,
    ) -> DblStartDownAction {
        if has_modifiers {
            self.reset();
            return DblStartDownAction::Pass;
        }

        if self.has_click1 {
            let dt = now_ms.saturating_sub(self.click1_down_ms);
            if dt <= dbl_click_ms && self.click1_pt.within_radius(pt, radius_px) {
                if let ProbeVerdict::Confirmed { target_id } = self.probe {
                    self.has_click1 = false;
                    self.tracking_click1 = false;
                    self.deferred_right_click = None;
                    self.swallow_click2_up = Some((target_id, now_ms));
                    return DblStartDownAction::SwallowClick2Down;
                }
            }
            self.has_click1 = false;
            self.deferred_right_click = None;
        }

        // Start tracking Click 1 and probe whether `pt` is an editable input box.
        self.generation = self.generation.wrapping_add(1).max(1);
        self.probe = ProbeVerdict::Pending;
        self.tracking_click1 = true;
        self.click1_down_pt = pt;
        self.click1_down_ms = now_ms;
        self.has_click1 = false;
        self.deferred_right_click = None;
        DblStartDownAction::PassAndProbe {
            generation: self.generation,
        }
    }

    pub fn on_move(&mut self, pt: ScreenPt, radius_px: i32) {
        if self.tracking_click1 && !self.click1_down_pt.within_radius(pt, radius_px) {
            self.tracking_click1 = false;
        }
    }

    pub fn on_button_up(
        &mut self,
        button: StartButton,
        pt: ScreenPt,
        now_ms: u64,
        dbl_click_ms: u64,
        radius_px: i32,
    ) -> DblStartUpAction {
        if let Some((target_id, _)) = self.swallow_click2_up.take() {
            self.reset();
            return DblStartUpAction::SwallowClick2UpAndStart { target_id };
        }

        if self.tracking_click1 {
            self.tracking_click1 = false;
            let held_ms = now_ms.saturating_sub(self.click1_down_ms);
            if held_ms <= CLICK1_MAX_HOLD_MS && self.click1_down_pt.within_radius(pt, radius_px) {
                if self.probe == ProbeVerdict::Rejected {
                    // Outside editable input box -> pass right through with zero delay!
                    self.has_click1 = false;
                    return DblStartUpAction::Pass;
                }
                self.has_click1 = true;
                self.click1_pt = self.click1_down_pt;

                if button == StartButton::Right {
                    let wait_ms = dbl_click_ms.min(RIGHT_DBLCLICK_DEFER_MAX_MS);
                    self.deferred_right_click = Some((pt, now_ms.saturating_add(wait_ms)));
                    return DblStartUpAction::SwallowDeferredRightClick1Up;
                }
            }
        }
        DblStartUpAction::Pass
    }

    /// Applies async UIA probe result for `generation`.
    /// Returns `(kept, immediate_replay_right_click)` — if Right Click 1 was deferred while Pending
    /// and UIA now says non-editable, immediately replays the right-click so outside-input clicks feel instant!
    pub fn set_probe_result(
        &mut self,
        generation: u64,
        target_id: Option<u64>,
    ) -> (bool, Option<ScreenPt>) {
        if self.generation != generation {
            return (false, None);
        }
        match target_id {
            Some(id) => {
                if self.tracking_click1 || self.has_click1 {
                    self.probe = ProbeVerdict::Confirmed { target_id: id };
                    (true, None)
                } else {
                    (false, None)
                }
            }
            None => {
                self.probe = ProbeVerdict::Rejected;
                self.has_click1 = false;
                let replay = self.deferred_right_click.take().map(|(pt, _)| pt);
                (false, replay)
            }
        }
    }

    pub fn poll(&mut self, now_ms: u64) -> DblStartPollAction {
        if let Some((target_id, down_ms)) = self.swallow_click2_up {
            if now_ms.saturating_sub(down_ms) >= CLICK2_UP_FALLBACK_MS {
                self.reset();
                return DblStartPollAction::Start { target_id };
            }
        }
        if let Some((pt, deadline_ms)) = self.deferred_right_click {
            if now_ms >= deadline_ms {
                self.deferred_right_click = None;
                self.has_click1 = false;
                return DblStartPollAction::ReplayRightClick { pt };
            }
        }
        DblStartPollAction::None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftButtonAction {
    /// Let the mouse event pass untouched to Windows.
    Pass,
    /// Swallow Click 2's `WM_LBUTTONDOWN` so underlying apps never receive a double-click.
    SwallowClick2Down,
    /// Swallow Click 2's `WM_LBUTTONUP` and immediately trigger focus restore + stop.
    SwallowClick2UpAndStop,
}

#[derive(Debug, Clone)]
pub struct DoubleClickStopDetector {
    session_active: bool,
    ignore_next_up: bool,
    tracking_click1: bool,
    click1_down_pt: ScreenPt,
    click1_down_ms: u64,
    has_click1: bool,
    click1_pt: ScreenPt,
    swallow_click2_up: bool,
    click2_down_ms: u64,
}

impl DoubleClickStopDetector {
    pub fn new() -> Self {
        Self {
            session_active: false,
            ignore_next_up: false,
            tracking_click1: false,
            click1_down_pt: ScreenPt::new(0, 0),
            click1_down_ms: 0,
            has_click1: false,
            click1_pt: ScreenPt::new(0, 0),
            swallow_click2_up: false,
            click2_down_ms: 0,
        }
    }

    pub fn set_session_active(&mut self, active: bool, ignore_next_left_up: bool) {
        self.session_active = active;
        self.tracking_click1 = false;
        self.has_click1 = false;
        self.swallow_click2_up = false;
        self.ignore_next_up = active && ignore_next_left_up;
    }

    pub fn is_waiting_click2_up(&self) -> bool {
        self.swallow_click2_up
    }

    pub fn reset_pending_click(&mut self) {
        self.tracking_click1 = false;
        self.has_click1 = false;
    }

    /// Handles `WM_LBUTTONDOWN` while recording.
    pub fn on_left_down(
        &mut self,
        pt: ScreenPt,
        now_ms: u64,
        dbl_click_ms: u64,
        radius_px: i32,
        has_modifiers: bool,
    ) -> LeftButtonAction {
        if !self.session_active {
            return LeftButtonAction::Pass;
        }
        self.ignore_next_up = false;

        if has_modifiers {
            self.reset_pending_click();
            return LeftButtonAction::Pass;
        }

        if self.has_click1 {
            let dt = now_ms.saturating_sub(self.click1_down_ms);
            if dt <= dbl_click_ms && self.click1_pt.within_radius(pt, radius_px) {
                self.has_click1 = false;
                self.tracking_click1 = false;
                self.swallow_click2_up = true;
                self.click2_down_ms = now_ms;
                return LeftButtonAction::SwallowClick2Down;
            }
            self.has_click1 = false;
        }

        self.tracking_click1 = true;
        self.click1_down_pt = pt;
        self.click1_down_ms = now_ms;
        LeftButtonAction::Pass
    }

    /// Handles `WM_MOUSEMOVE` while recording.
    pub fn on_move(&mut self, pt: ScreenPt, radius_px: i32) {
        if !self.session_active {
            return;
        }
        if self.tracking_click1 && !self.click1_down_pt.within_radius(pt, radius_px) {
            self.tracking_click1 = false;
        }
    }

    /// Handles `WM_LBUTTONUP` while recording.
    pub fn on_left_up(&mut self, pt: ScreenPt, now_ms: u64, radius_px: i32) -> LeftButtonAction {
        if self.swallow_click2_up {
            self.swallow_click2_up = false;
            return LeftButtonAction::SwallowClick2UpAndStop;
        }
        if !self.session_active {
            return LeftButtonAction::Pass;
        }
        if self.ignore_next_up {
            self.ignore_next_up = false;
            self.tracking_click1 = false;
            self.has_click1 = false;
            return LeftButtonAction::Pass;
        }

        if self.tracking_click1 {
            self.tracking_click1 = false;
            let held_ms = now_ms.saturating_sub(self.click1_down_ms);
            if held_ms <= CLICK1_MAX_HOLD_MS && self.click1_down_pt.within_radius(pt, radius_px) {
                self.has_click1 = true;
                self.click1_pt = self.click1_down_pt;
            }
        }
        LeftButtonAction::Pass
    }

    /// Fallback in case Click 2's `WM_LBUTTONUP` is held too long or missed.
    pub fn poll_click2_fallback(&mut self, now_ms: u64) -> bool {
        if self.swallow_click2_up
            && now_ms.saturating_sub(self.click2_down_ms) >= CLICK2_UP_FALLBACK_MS
        {
            self.swallow_click2_up = false;
            return true;
        }
        false
    }
}

/// Helper to reject rapid second click of a double-click from starting a new hold when idle.
#[derive(Debug, Clone)]
pub struct IdleMultiClickGuard {
    last_down_ms: u64,
    last_down_pt: ScreenPt,
    last_button: StartButton,
    has_last: bool,
}

impl IdleMultiClickGuard {
    pub fn new() -> Self {
        Self {
            last_down_ms: 0,
            last_down_pt: ScreenPt::new(0, 0),
            last_button: StartButton::Left,
            has_last: false,
        }
    }

    pub fn record_and_is_multi_click(
        &mut self,
        button: StartButton,
        pt: ScreenPt,
        now_ms: u64,
        dbl_click_ms: u64,
        radius_px: i32,
    ) -> bool {
        let is_multi = self.has_last
            && self.last_button == button
            && now_ms.saturating_sub(self.last_down_ms) <= dbl_click_ms
            && self.last_down_pt.within_radius(pt, radius_px);
        self.has_last = true;
        self.last_button = button;
        self.last_down_ms = now_ms;
        self.last_down_pt = pt;
        is_multi
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hold_respects_adaptive_ring_delay_and_both_buttons() {
        // 1.0s left hold -> 180ms delay
        let mut h = HoldGestureState::new();
        let g = h.begin(StartButton::Left, ScreenPt::new(100, 100), 1000, 1000, 9);
        assert!(h.ring_progress(1100).is_none());
        assert!(h.ring_progress(1250).is_none()); // still pending probe

        assert!(h.set_probe_result(g, Some(42)));
        assert!(h.ring_progress(1179).is_none());
        let p = h.ring_progress(1180).unwrap();
        assert!((p - 0.18).abs() < 0.001);
        assert!(h.take_trigger_if_due(1999).is_none());
        assert_eq!(h.take_trigger_if_due(2000), Some((42, StartButton::Left)));
        assert!(h.take_trigger_if_due(2100).is_none());

        // Short 300ms right hold -> adaptive 100ms delay
        let g2 = h.begin(StartButton::Right, ScreenPt::new(50, 50), 3000, 300, 9);
        assert!(h.set_probe_result(g2, Some(99)));
        assert!(h.ring_progress(3099).is_none());
        assert!(h.ring_progress(3100).is_some());
        assert_eq!(h.take_trigger_if_due(3300), Some((99, StartButton::Right)));
    }

    #[test]
    fn hold_cancels_on_jitter_or_reject() {
        let mut h = HoldGestureState::new();
        let g = h.begin(StartButton::Right, ScreenPt::new(200, 200), 0, 600, 9);
        h.set_probe_result(g, Some(7));
        assert!(!h.on_move(ScreenPt::new(206, 206)));
        assert!(h.is_active());
        assert!(h.on_move(ScreenPt::new(210, 200)));
        assert!(!h.is_active());
        assert!(h.take_trigger_if_due(1000).is_none());

        let g2 = h.begin(StartButton::Left, ScreenPt::new(50, 50), 2000, 600, 9);
        assert!(!h.set_probe_result(g2, None));
        assert!(!h.is_active());
    }

    #[test]
    fn left_double_click_start_passes_click1_and_swallows_click2_in_input_box() {
        let mut d = DoubleClickStartDetector::new();
        let pt = ScreenPt::new(200, 200);
        let gen = match d.on_button_down(StartButton::Left, pt, 1000, 450, 8, false) {
            DblStartDownAction::PassAndProbe { generation } => generation,
            other => panic!("expected PassAndProbe, got {:?}", other),
        };
        assert_eq!(d.set_probe_result(gen, Some(55)), (true, None));
        assert_eq!(
            d.on_button_up(StartButton::Left, pt, 1060, 450, 8),
            DblStartUpAction::Pass
        );
        assert_eq!(
            d.on_button_down(StartButton::Left, ScreenPt::new(202, 201), 1200, 450, 8, false),
            DblStartDownAction::SwallowClick2Down
        );
        assert_eq!(
            d.on_button_up(StartButton::Left, ScreenPt::new(202, 201), 1250, 450, 8),
            DblStartUpAction::SwallowClick2UpAndStart { target_id: 55 }
        );
    }

    #[test]
    fn right_double_click_start_defers_menu_inside_input_replays_on_timeout_and_passes_outside() {
        let mut d = DoubleClickStartDetector::new();
        let pt = ScreenPt::new(300, 300);

        // Case 1: Outside input box -> UIA rejects before Click 1 up -> ZERO delay Pass!
        let gen1 = match d.on_button_down(StartButton::Right, pt, 1000, 450, 8, false) {
            DblStartDownAction::PassAndProbe { generation } => generation,
            _ => panic!("expected PassAndProbe"),
        };
        assert_eq!(d.set_probe_result(gen1, None), (false, None));
        assert_eq!(
            d.on_button_up(StartButton::Right, pt, 1060, 450, 8),
            DblStartUpAction::Pass
        );

        // Case 2: Ultra-fast right-click outside input box (Pending at up, Rejected right after) -> immediate replay!
        let gen2 = match d.on_button_down(StartButton::Right, pt, 2000, 450, 8, false) {
            DblStartDownAction::PassAndProbe { generation } => generation,
            _ => panic!("expected PassAndProbe"),
        };
        assert_eq!(
            d.on_button_up(StartButton::Right, pt, 2020, 450, 8),
            DblStartUpAction::SwallowDeferredRightClick1Up
        );
        assert_eq!(d.set_probe_result(gen2, None), (false, Some(pt)));

        // Case 3: Inside input box, user only single-right-clicks -> replays after 280ms timeout!
        let gen3 = match d.on_button_down(StartButton::Right, pt, 3000, 450, 8, false) {
            DblStartDownAction::PassAndProbe { generation } => generation,
            _ => panic!("expected PassAndProbe"),
        };
        assert_eq!(d.set_probe_result(gen3, Some(77)), (true, None));
        assert_eq!(
            d.on_button_up(StartButton::Right, pt, 3060, 450, 8),
            DblStartUpAction::SwallowDeferredRightClick1Up
        );
        assert_eq!(d.poll(3339), DblStartPollAction::None);
        assert_eq!(d.poll(3340), DblStartPollAction::ReplayRightClick { pt });

        // Case 4: Inside input box, user double-right-clicks -> NO menu replay, immediate Start!
        let gen4 = match d.on_button_down(StartButton::Right, pt, 4000, 450, 8, false) {
            DblStartDownAction::PassAndProbe { generation } => generation,
            _ => panic!("expected PassAndProbe"),
        };
        assert_eq!(d.set_probe_result(gen4, Some(88)), (true, None));
        assert_eq!(
            d.on_button_up(StartButton::Right, pt, 4050, 450, 8),
            DblStartUpAction::SwallowDeferredRightClick1Up
        );
        assert_eq!(
            d.on_button_down(StartButton::Right, pt, 4180, 450, 8, false),
            DblStartDownAction::SwallowClick2Down
        );
        assert_eq!(
            d.on_button_up(StartButton::Right, pt, 4220, 450, 8),
            DblStartUpAction::SwallowClick2UpAndStart { target_id: 88 }
        );
        assert_eq!(d.poll(5000), DblStartPollAction::None);
    }

    #[test]
    fn double_click_stop_passes_click1_swallows_click2_and_ignores_hold_up() {
        let mut d = DoubleClickStopDetector::new();
        d.set_session_active(true, true);

        assert_eq!(
            d.on_left_up(ScreenPt::new(300, 300), 1550, 8),
            LeftButtonAction::Pass
        );
        assert_eq!(
            d.on_left_down(ScreenPt::new(300, 300), 1650, 450, 8, false),
            LeftButtonAction::Pass
        );
        assert_eq!(
            d.on_left_up(ScreenPt::new(301, 300), 1720, 8),
            LeftButtonAction::Pass
        );
        assert_eq!(
            d.on_left_down(ScreenPt::new(302, 301), 1880, 450, 8, false),
            LeftButtonAction::SwallowClick2Down
        );
        assert_eq!(
            d.on_left_up(ScreenPt::new(302, 301), 1930, 8),
            LeftButtonAction::SwallowClick2UpAndStop
        );
    }

    #[test]
    fn drag_or_slow_clicks_do_not_trigger_double_click_stop() {
        let mut d = DoubleClickStopDetector::new();
        d.set_session_active(true, false);

        assert_eq!(
            d.on_left_down(ScreenPt::new(100, 100), 100, 450, 8, false),
            LeftButtonAction::Pass
        );
        d.on_move(ScreenPt::new(140, 100), 8);
        assert_eq!(
            d.on_left_up(ScreenPt::new(140, 100), 200, 8),
            LeftButtonAction::Pass
        );
        assert_eq!(
            d.on_left_down(ScreenPt::new(140, 100), 250, 450, 8, false),
            LeftButtonAction::Pass
        );
        assert_eq!(
            d.on_left_up(ScreenPt::new(140, 100), 300, 8),
            LeftButtonAction::Pass
        );
        assert_eq!(
            d.on_left_down(ScreenPt::new(140, 100), 900, 450, 8, false),
            LeftButtonAction::Pass
        );
    }

    #[test]
    fn idle_multi_click_guard_detects_double_click_per_button() {
        let mut g = IdleMultiClickGuard::new();
        assert!(!g.record_and_is_multi_click(StartButton::Left, ScreenPt::new(10, 10), 1000, 450, 8));
        assert!(g.record_and_is_multi_click(StartButton::Left, ScreenPt::new(12, 11), 1200, 450, 8));
        assert!(!g.record_and_is_multi_click(StartButton::Right, ScreenPt::new(12, 11), 1250, 450, 8));
        assert!(!g.record_and_is_multi_click(StartButton::Right, ScreenPt::new(12, 11), 2000, 450, 8));
    }
}
