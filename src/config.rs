use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkMode {
    Dictation,
    Translation,
    AskAnything,
}

impl WorkMode {
    pub fn label(self) -> &'static str {
        match self {
            WorkMode::Dictation => "听写",
            WorkMode::Translation => "翻译",
            WorkMode::AskAnything => "询问",
        }
    }

    pub fn menu_title(self) -> &'static str {
        match self {
            WorkMode::Dictation => "听写",
            WorkMode::Translation => "翻译",
            WorkMode::AskAnything => "询问任何问题",
        }
    }

    pub fn token(self) -> &'static str {
        match self {
            WorkMode::Dictation => "dictation",
            WorkMode::Translation => "translation",
            WorkMode::AskAnything => "ask",
        }
    }

    pub fn from_token(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "translation" => WorkMode::Translation,
            "ask" => WorkMode::AskAnything,
            _ => WorkMode::Dictation,
        }
    }

    /// Accent color (R, G, B) for the cursor countdown ring arc.
    pub fn ring_accent_rgb(self) -> (u8, u8, u8) {
        match self {
            WorkMode::Dictation => (156, 226, 78),    // Lime green
            WorkMode::Translation => (77, 163, 255),  // Sky blue
            WorkMode::AskAnything => (181, 123, 255), // Violet
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartButton {
    Left,
    Right,
}

impl StartButton {
    pub fn token(self) -> &'static str {
        match self {
            StartButton::Left => "left",
            StartButton::Right => "right",
        }
    }

    pub fn from_token(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "right" => StartButton::Right,
            _ => StartButton::Left,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StartButton::Left => "左键",
            StartButton::Right => "右键",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartAction {
    Hold,
    DoubleClick,
}

impl StartAction {
    pub fn token(self) -> &'static str {
        match self {
            StartAction::Hold => "hold",
            StartAction::DoubleClick => "double_click",
        }
    }

    pub fn from_token(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "double_click" | "doubleclick" | "dblclick" => StartAction::DoubleClick,
            _ => StartAction::Hold,
        }
    }
}

pub const MIN_HOLD_DURATION_MS: u64 = 300;
pub const MAX_HOLD_DURATION_MS: u64 = 3000;
pub const HOLD_STEP_MS: u64 = 100;
pub const DEFAULT_HOLD_DURATION_MS: u64 = 1000;
pub const HOLD_QUICK_PRESETS_MS: [u64; 4] = [500, 800, 1000, 1500];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GestureSettings {
    pub enabled: bool,
    pub start_button: StartButton,
    pub start_action: StartAction,
    pub duration_ms: u64,
}

impl Default for GestureSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            start_button: StartButton::Left,
            start_action: StartAction::Hold,
            duration_ms: DEFAULT_HOLD_DURATION_MS,
        }
    }
}

impl GestureSettings {
    pub fn normalize_duration(ms: u64) -> u64 {
        let clamped = ms.clamp(MIN_HOLD_DURATION_MS, MAX_HOLD_DURATION_MS);
        // Round to nearest 100ms step
        ((clamped + HOLD_STEP_MS / 2) / HOLD_STEP_MS) * HOLD_STEP_MS
    }

    pub fn format_duration(ms: u64) -> String {
        let norm = Self::normalize_duration(ms);
        let tenths = norm / 100;
        format!("{}.{} 秒", tenths / 10, tenths % 10)
    }

    pub fn summary_label(self) -> String {
        match self.start_action {
            StartAction::Hold => format!(
                "{}长按 {}",
                self.start_button.label(),
                Self::format_duration(self.duration_ms)
            ),
            StartAction::DoubleClick => format!("{}双击", self.start_button.label()),
        }
    }

    pub fn hint_text(self) -> &'static str {
        match (self.start_button, self.start_action) {
            (StartButton::Left, StartAction::Hold) => {
                "按住静止达标即启动，移动超 9px 自动取消（不破坏划词选字）"
            }
            (StartButton::Right, StartAction::Hold) => {
                "短按右键照常弹菜单，按住达标自动拦截菜单且不破坏选中文字"
            }
            (StartButton::Left, StartAction::DoubleClick) => {
                "框内双击直接启动（将接管框内双击选词），拖选文字不受影响"
            }
            (StartButton::Right, StartAction::DoubleClick) => {
                "框内双击无菜单启动；单次右键在框内会有约 0.28s 判定延迟"
            }
        }
    }
}

pub fn app_data_dir() -> PathBuf {
    env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn local_app_data_dir() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(app_data_dir)
}

pub fn state_dir() -> PathBuf {
    let dir = app_data_dir().join("TypelessFloat");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn load_mode() -> WorkMode {
    let path = state_dir().join("mode.txt");
    fs::read_to_string(path)
        .map(|s| WorkMode::from_token(&s))
        .unwrap_or(WorkMode::Dictation)
}

pub fn save_mode(mode: WorkMode) {
    let path = state_dir().join("mode.txt");
    let _ = fs::write(path, mode.token());
}

pub fn load_center() -> Option<(i32, i32)> {
    let path = state_dir().join("position.txt");
    let text = fs::read_to_string(path).ok()?;
    let mut parts = text.split(',');
    let x = parts.next()?.trim().parse::<i32>().ok()?;
    let y = parts.next()?.trim().parse::<i32>().ok()?;
    Some((x, y))
}

pub fn save_center(x: i32, y: i32) {
    let path = state_dir().join("position.txt");
    let _ = fs::write(path, format!("{},{}", x, y));
}

pub fn parse_gesture_settings(text: &str) -> GestureSettings {
    let mut settings = GestureSettings::default();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            match key.as_str() {
                "enabled" => {
                    if val.eq_ignore_ascii_case("false") || val == "0" {
                        settings.enabled = false;
                    } else if val.eq_ignore_ascii_case("true") || val == "1" {
                        settings.enabled = true;
                    }
                }
                "start_button" => {
                    settings.start_button = StartButton::from_token(val);
                }
                "start_action" => {
                    settings.start_action = StartAction::from_token(val);
                }
                "duration_ms" | "hold_ms" => {
                    if let Ok(ms) = val.parse::<u64>() {
                        settings.duration_ms = GestureSettings::normalize_duration(ms);
                    }
                }
                _ => {}
            }
        }
    }
    settings
}

pub fn serialize_gesture_settings(settings: GestureSettings) -> String {
    format!(
        "enabled={}\nstart_button={}\nstart_action={}\nduration_ms={}\n",
        if settings.enabled { "true" } else { "false" },
        settings.start_button.token(),
        settings.start_action.token(),
        GestureSettings::normalize_duration(settings.duration_ms)
    )
}

pub fn load_gesture_settings() -> GestureSettings {
    let path = state_dir().join("hold.txt");
    fs::read_to_string(path)
        .map(|s| parse_gesture_settings(&s))
        .unwrap_or_default()
}

pub fn save_gesture_settings(settings: GestureSettings) {
    let path = state_dir().join("hold.txt");
    let _ = fs::write(path, serialize_gesture_settings(settings));
}

static LOG_LOCK: Mutex<()> = Mutex::new(());

pub fn log_line(msg: &str) {
    let _guard = LOG_LOCK.lock().ok();
    let path = state_dir().join("app.log");
    let ts = format_local_timestamp();
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{}] {}", ts, msg);
    }
}

fn format_local_timestamp() -> String {
    unsafe {
        let st: SYSTEMTIME = GetLocalTime();
        if st.wYear >= 2000 {
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
            );
        }
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("unix:{}", secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gesture_settings_roundtrip_legacy_compat_and_clamping() {
        let d = GestureSettings::default();
        assert!(d.enabled);
        assert_eq!(d.start_button, StartButton::Left);
        assert_eq!(d.start_action, StartAction::Hold);
        assert_eq!(d.duration_ms, 1000);
        assert_eq!(d.summary_label(), "左键长按 1.0 秒");

        // Legacy v2.0 hold.txt compatibility (missing start_button / start_action)
        let legacy = parse_gesture_settings("enabled=false\nduration_ms=800\n");
        assert!(!legacy.enabled);
        assert_eq!(legacy.start_button, StartButton::Left);
        assert_eq!(legacy.start_action, StartAction::Hold);
        assert_eq!(legacy.duration_ms, 800);

        // Full roundtrip with Right + DoubleClick & clamped duration
        let custom = GestureSettings {
            enabled: true,
            start_button: StartButton::Right,
            start_action: StartAction::DoubleClick,
            duration_ms: 400,
        };
        assert_eq!(custom.summary_label(), "右键双击");
        let ser = serialize_gesture_settings(custom);
        assert_eq!(parse_gesture_settings(&ser), custom);

        // Duration clamping & 100ms rounding
        let low = parse_gesture_settings("duration_ms=50\n");
        assert_eq!(low.duration_ms, 300);
        let high = parse_gesture_settings("duration_ms=9999\n");
        assert_eq!(high.duration_ms, 3000);
        let rounded = parse_gesture_settings("duration_ms=760\n");
        assert_eq!(rounded.duration_ms, 800);
    }

    #[test]
    fn work_mode_tokens() {
        assert_eq!(WorkMode::from_token("translation"), WorkMode::Translation);
        assert_eq!(WorkMode::from_token("ASK"), WorkMode::AskAnything);
        assert_eq!(WorkMode::from_token("other"), WorkMode::Dictation);
    }
}
