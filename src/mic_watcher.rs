use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    REG_DWORD, REG_QWORD, REG_VALUE_TYPE,
};

const BASE_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone\NonPackaged";
/// Windows FILETIME epoch (1601-01-01) to Unix epoch (1970-01-01) in 100ns ticks.
const FILETIME_UNIX_DIFF_100NS: u64 = 116_444_736_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicStatus {
    Unknown,
    Inactive,
    Active,
}

pub struct MicWatcher {
    sub_keys: Vec<String>,
}

impl MicWatcher {
    pub fn new() -> Self {
        let mut w = Self {
            sub_keys: Vec::new(),
        };
        w.refresh();
        w
    }

    pub fn available(&self) -> bool {
        !self.sub_keys.is_empty()
    }

    pub fn key_count(&self) -> usize {
        self.sub_keys.len()
    }

    pub fn refresh(&mut self) -> bool {
        let mut added = false;
        let base_w = to_wide(BASE_PATH);
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(base_w.as_ptr()),
                0,
                KEY_READ,
                &mut hkey,
            )
        };
        if status != ERROR_SUCCESS {
            return false;
        }

        let mut index = 0u32;
        let mut name_buf = [0u16; 512];
        loop {
            let mut name_len = name_buf.len() as u32;
            let err = unsafe {
                RegEnumKeyExW(
                    hkey,
                    index,
                    PWSTR(name_buf.as_mut_ptr()),
                    &mut name_len,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                )
            };
            if err == ERROR_NO_MORE_ITEMS {
                break;
            }
            index += 1;
            if err != ERROR_SUCCESS {
                continue;
            }
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            if name.to_ascii_lowercase().ends_with("#typeless.exe") {
                let full = format!("{}\\{}", BASE_PATH, name);
                if !self
                    .sub_keys
                    .iter()
                    .any(|k| k.eq_ignore_ascii_case(&full))
                {
                    self.sub_keys.push(full);
                    added = true;
                }
            }
        }

        unsafe {
            let _ = RegCloseKey(hkey);
        }
        added
    }

    pub fn read(&self) -> MicStatus {
        if self.sub_keys.is_empty() {
            return MicStatus::Unknown;
        }
        let now_ft = current_filetime_100ns();
        let mut saw_data = false;

        for sub in &self.sub_keys {
            let sub_w = to_wide(sub);
            let mut hkey = HKEY::default();
            let status = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(sub_w.as_ptr()),
                    0,
                    KEY_READ,
                    &mut hkey,
                )
            };
            if status != ERROR_SUCCESS {
                continue;
            }
            let start = read_u64_value(hkey, "LastUsedTimeStart");
            let stop = read_u64_value(hkey, "LastUsedTimeStop");
            unsafe {
                let _ = RegCloseKey(hkey);
            }

            if start == 0 {
                continue;
            }
            saw_data = true;

            // Active if started within last 30 minutes and stop is 0 or stop < start.
            let recent = if now_ft >= start {
                (now_ft - start) <= 30 * 60 * 10_000_000
            } else {
                true
            };
            let is_active = recent && (stop == 0 || stop < start);
            if is_active {
                return MicStatus::Active;
            }
        }

        if saw_data {
            MicStatus::Inactive
        } else {
            MicStatus::Unknown
        }
    }
}

fn read_u64_value(hkey: HKEY, name: &str) -> u64 {
    let name_w = to_wide(name);
    let mut val_type = REG_VALUE_TYPE(0);
    let mut buf = [0u8; 16];
    let mut cb = buf.len() as u32;
    let err = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut val_type),
            Some(buf.as_mut_ptr()),
            Some(&mut cb),
        )
    };
    if err != ERROR_SUCCESS {
        return 0;
    }
    if val_type == REG_QWORD && cb >= 8 {
        u64::from_le_bytes([
            buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
        ])
    } else if val_type == REG_DWORD && cb >= 4 {
        u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as u64
    } else if cb >= 8 {
        u64::from_le_bytes([
            buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
        ])
    } else {
        0
    }
}

fn current_filetime_100ns() -> u64 {
    let unix_100ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() * 10_000_000 + (d.subsec_nanos() as u64) / 100)
        .unwrap_or(0);
    unix_100ns.saturating_add(FILETIME_UNIX_DIFF_100NS)
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
