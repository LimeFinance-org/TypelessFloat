use std::fs;
use std::mem::size_of;
use std::thread;
use std::time::Duration;

use serde_json::Value;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAP_VIRTUAL_KEY_TYPE, VIRTUAL_KEY,
};

use crate::config::app_data_dir;

const MAPVK_VK_TO_VSC_EX: u32 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutSpec {
    pub keys: Vec<u16>,
    pub display: String,
    pub raw: String,
}

impl ShortcutSpec {
    pub fn read_settings_json() -> Option<String> {
        let base = app_data_dir();
        let candidates = [
            base.join("Typeless.exe").join("app-settings.json"),
            base.join("Typeless").join("app-settings.json"),
        ];
        for p in &candidates {
            if let Ok(content) = fs::read_to_string(p) {
                return Some(content);
            }
        }
        None
    }

    pub fn load_feature(
        json_text: Option<&str>,
        feature_key: &str,
        feature_label: &str,
        fallback_raw: &str,
    ) -> (Option<ShortcutSpec>, Option<String>) {
        let fallback = Self::parse(fallback_raw);
        let Some(text) = json_text else {
            let notice = fallback.as_ref().map(|f| {
                format!(
                    "未找到 Typeless 设置，已使用默认{}快捷键 {}",
                    feature_label, f.display
                )
            });
            return (fallback, notice);
        };

        let raw = extract_feature_shortcut(text, feature_key);
        let Some(raw) = raw else {
            let notice = fallback.as_ref().map(|f| {
                format!(
                    "无法读取 Typeless 的{}快捷键，已使用默认 {}",
                    feature_label, f.display
                )
            });
            return (fallback, notice);
        };

        match Self::parse(&raw) {
            Some(spec) => (Some(spec), None),
            None => (
                None,
                Some(format!(
                    "暂不支持这个{}快捷键：{}。需要包含 Ctrl / Alt / Shift / Win，且不能是 Fn。",
                    feature_label, raw
                )),
            ),
        }
    }

    pub fn parse(raw: &str) -> Option<ShortcutSpec> {
        if raw.trim().is_empty() {
            return None;
        }
        let mut modifiers: Vec<u16> = Vec::new();
        let mut regulars: Vec<u16> = Vec::new();

        for part in raw.split('+') {
            let token = part.trim();
            if token.is_empty() {
                continue;
            }
            let vk = resolve_key(token)?;
            if modifiers.contains(&vk) || regulars.contains(&vk) {
                continue;
            }
            if is_modifier(vk) {
                modifiers.push(vk);
            } else {
                regulars.push(vk);
            }
        }

        if modifiers.is_empty() {
            return None;
        }

        let mut keys = Vec::with_capacity(modifiers.len() + regulars.len());
        keys.extend_from_slice(&modifiers);
        keys.extend_from_slice(&regulars);

        let labels: Vec<String> = keys.iter().map(|&vk| label_for(vk)).collect();
        Some(ShortcutSpec {
            keys,
            display: labels.join(" + "),
            raw: raw.to_string(),
        })
    }

    pub fn any_key_physically_down(&self) -> bool {
        self.keys.iter().any(|&vk| is_key_down_physically(vk))
    }

    pub fn tap(&self) -> bool {
        let mut pressed: usize = 0;
        let mut ok = true;
        let mut saw_modifier = false;
        let mut paused_before_regular = false;

        for &vk in &self.keys {
            let is_mod = is_modifier(vk);
            if !is_mod && saw_modifier && !paused_before_regular {
                thread::sleep(Duration::from_millis(15));
                paused_before_regular = true;
            }
            if !send_key(vk, false) {
                ok = false;
                break;
            }
            if is_mod {
                saw_modifier = true;
            }
            pressed += 1;
        }

        if ok {
            thread::sleep(Duration::from_millis(90));
        }

        let mut released_regular = false;
        for i in (0..pressed).rev() {
            let vk = self.keys[i];
            let is_mod = is_modifier(vk);
            if is_mod && released_regular {
                thread::sleep(Duration::from_millis(15));
                released_regular = false;
            }
            let _ = send_key(vk, true);
            if !is_mod {
                released_regular = true;
            }
        }

        ok
    }
}

fn extract_feature_shortcut(json_text: &str, feature_key: &str) -> Option<String> {
    let val: Value = serde_json::from_str(json_text).ok()?;
    let bindings = val.get("featureShortcutBindings").or(Some(&val))?;
    let arr = bindings.get(feature_key)?.as_array()?;
    arr.first()?.as_str().map(|s| s.to_string())
}

fn resolve_key(token: &str) -> Option<u16> {
    let normalized: String = token
        .chars()
        .filter(|&c| c != ' ' && c != '-' && c != '_')
        .collect::<String>()
        .to_ascii_lowercase();

    let named = match normalized.as_str() {
        "leftctrl" | "lctrl" => Some(0xA2),
        "rightctrl" | "rctrl" => Some(0xA3),
        "ctrl" | "control" => Some(0x11),
        "leftalt" | "lalt" => Some(0xA4),
        "rightalt" | "ralt" => Some(0xA5),
        "alt" | "menu" => Some(0x12),
        "leftshift" | "lshift" => Some(0xA0),
        "rightshift" | "rshift" => Some(0xA1),
        "shift" => Some(0x10),
        "lwin" | "leftwin" | "win" | "cmd" | "command" => Some(0x5B),
        "rwin" | "rightwin" => Some(0x5C),
        "space" => Some(0x20),
        "enter" | "return" => Some(0x0D),
        "tab" => Some(0x09),
        "esc" | "escape" => Some(0x1B),
        "backspace" => Some(0x08),
        "delete" | "del" => Some(0x2E),
        "insert" => Some(0x2D),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "pageup" => Some(0x21),
        "pagedown" => Some(0x22),
        "up" => Some(0x26),
        "down" => Some(0x28),
        "left" => Some(0x25),
        "right" => Some(0x27),
        "capslock" => Some(0x14),
        _ => None,
    };
    if named.is_some() {
        return named;
    }

    if normalized.len() == 1 {
        let b = normalized.as_bytes()[0].to_ascii_uppercase();
        if b.is_ascii_uppercase() || b.is_ascii_digit() {
            return Some(b as u16);
        }
    }

    if let Some(rest) = normalized.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u16>() {
            if (1..=24).contains(&n) {
                return Some(0x70 + n - 1);
            }
        }
    }

    None
}

pub fn is_modifier(vk: u16) -> bool {
    matches!(
        vk,
        0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0 | 0xA1 | 0xA2 | 0xA3 | 0xA4 | 0xA5
    )
}

fn label_for(vk: u16) -> String {
    match vk {
        0xA3 => "右 Ctrl".into(),
        0x11 | 0xA2 => "Ctrl".into(),
        0xA5 => "右 Alt".into(),
        0x12 | 0xA4 => "Alt".into(),
        0xA1 => "右 Shift".into(),
        0x10 | 0xA0 => "Shift".into(),
        0x5C => "右 Win".into(),
        0x5B => "Win".into(),
        0x20 => "Space".into(),
        0x0D => "Enter".into(),
        0x09 => "Tab".into(),
        0x1B => "Esc".into(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x41..=0x5A | 0x30..=0x39 => ((vk as u8) as char).to_string(),
        _ => format!("VK{:02X}", vk),
    }
}

pub fn is_extended_key(vk: u16, scan_ex: u32) -> bool {
    if (scan_ex & 0xFF00) == 0xE000 || (scan_ex & 0xFF00) == 0xE100 {
        return true;
    }
    matches!(
        vk,
        0xA3 | 0xA5 | 0x5B | 0x5C | 0x21 | 0x22 | 0x23 | 0x24 | 0x25 | 0x26 | 0x27 | 0x28 | 0x2D
            | 0x2E
    )
}

pub fn is_key_down_physically(vk: u16) -> bool {
    unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

pub fn any_modifier_physically_down() -> bool {
    is_key_down_physically(0x10) // VK_SHIFT
        || is_key_down_physically(0x11) // VK_CONTROL
        || is_key_down_physically(0x12) // VK_MENU (Alt)
        || is_key_down_physically(0x5B) // VK_LWIN
        || is_key_down_physically(0x5C) // VK_RWIN
}

pub fn send_key(vk: u16, key_up: bool) -> bool {
    unsafe {
        let mut scan_ex = MapVirtualKeyW(vk as u32, MAP_VIRTUAL_KEY_TYPE(MAPVK_VK_TO_VSC_EX));
        if scan_ex == 0 {
            scan_ex = MapVirtualKeyW(vk as u32, MAP_VIRTUAL_KEY_TYPE(0));
        }
        let mut flags = if key_up {
            KEYEVENTF_KEYUP
        } else {
            KEYBD_EVENT_FLAGS(0)
        };
        if is_extended_key(vk, scan_ex) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }

        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: (scan_ex & 0xFF) as u16,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        SendInput(&[input], size_of::<INPUT>() as i32) == 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_typeless_shortcuts() {
        let json = r#"{
            "featureShortcutBindings": {
                "dictationMode": ["LeftCtrl+LeftAlt"],
                "askAnythingMode": ["RightAlt+Space"],
                "translationMode": ["RightAlt+RightShift"]
            }
        }"#;

        let (d, dn) = ShortcutSpec::load_feature(Some(json), "dictationMode", "听写", "LeftCtrl+LeftAlt");
        assert!(dn.is_none());
        let d = d.unwrap();
        assert_eq!(d.keys, vec![0xA2, 0xA4]);
        assert_eq!(d.display, "Ctrl + Alt");

        let (t, tn) = ShortcutSpec::load_feature(Some(json), "translationMode", "翻译", "RightAlt+RightShift");
        assert!(tn.is_none());
        let t = t.unwrap();
        assert_eq!(t.keys, vec![0xA5, 0xA1]);
        assert_eq!(t.display, "右 Alt + 右 Shift");

        let (a, an) = ShortcutSpec::load_feature(Some(json), "askAnythingMode", "询问", "RightAlt+Space");
        assert!(an.is_none());
        let a = a.unwrap();
        assert_eq!(a.keys, vec![0xA5, 0x20]);
        assert_eq!(a.display, "右 Alt + Space");
    }

    #[test]
    fn rejects_fn_or_no_modifier() {
        assert!(ShortcutSpec::parse("Fn").is_none());
        assert!(ShortcutSpec::parse("Space").is_none());
        assert!(is_extended_key(0xA5, 0));
        assert!(is_extended_key(0xA3, 0));
    }
}
