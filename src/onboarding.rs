use std::fs;
use std::mem::size_of;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::Duration;

use serde_json::{Map, Value};
use windows::core::PWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
    PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

use crate::config::{app_data_dir, local_app_data_dir, log_line, state_dir};

pub fn is_typeless_running() -> bool {
    !find_typeless_pids().is_empty()
}

pub fn find_typeless_onboarding_path() -> Option<PathBuf> {
    let app = app_data_dir();
    let candidates = [
        app.join("Typeless.exe").join("app-onboarding.json"),
        app.join("Typeless").join("app-onboarding.json"),
    ];
    candidates.into_iter().find(|p| p.exists())
}

pub fn find_typeless_exe_path() -> Option<PathBuf> {
    for pid in find_typeless_pids() {
        if let Some(p) = query_process_path(pid) {
            if p.exists() {
                return Some(p);
            }
        }
    }
    let local = local_app_data_dir();
    let fallbacks = [
        local.join("Programs").join("Typeless").join("Typeless.exe"),
        local.join("Typeless").join("Typeless.exe"),
    ];
    fallbacks.into_iter().find(|p| p.exists())
}

pub fn patch_onboarding_json(json_text: &str) -> String {
    let mut root = serde_json::from_str::<Value>(json_text)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_else(Map::new);

    root.insert("isCompleted".to_string(), Value::Bool(true));
    root.insert(
        "onboardingTryItPlaygroundIsCompleted".to_string(),
        Value::Bool(true),
    );
    root.insert(
        "onboardingStep".to_string(),
        Value::String("end_page".to_string()),
    );
    root.insert(
        "onboardingMaxReachedStep".to_string(),
        Value::String("end_page".to_string()),
    );

    serde_json::to_string_pretty(&Value::Object(root)).unwrap_or_else(|_| {
        "{\n  \"isCompleted\": true,\n  \"onboardingTryItPlaygroundIsCompleted\": true,\n  \"onboardingStep\": \"end_page\",\n  \"onboardingMaxReachedStep\": \"end_page\"\n}\n".to_string()
    })
}

/// Runs synchronously on a background thread and returns `(message, is_warning)`.
pub fn run_skip_onboarding(onboarding_path: PathBuf) -> (String, bool) {
    let mut exe_path = find_typeless_exe_path();
    let pids = find_typeless_pids();
    if !pids.is_empty() {
        let mut handles = Vec::new();
        for pid in pids {
            if exe_path.is_none() {
                exe_path = query_process_path(pid);
            }
            unsafe {
                if let Ok(h) = OpenProcess(
                    PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
                    false,
                    pid,
                ) {
                    let _ = TerminateProcess(h, 0);
                    handles.push(h);
                }
            }
        }
        for h in handles {
            unsafe {
                let _ = WaitForSingleObject(h, 3000);
                let _ = CloseHandle(h);
            }
        }
        thread::sleep(Duration::from_millis(500));
    }

    let backup_path = state_dir().join("app-onboarding.json.bak");
    let _ = fs::copy(&onboarding_path, &backup_path);

    let json = match fs::read_to_string(&onboarding_path) {
        Ok(s) => s,
        Err(e) => {
            log_line(&format!("skip onboarding read failed: {}", e));
            return (format!("跳过新手配置失败：{}", e), true);
        }
    };

    let updated = patch_onboarding_json(&json);
    if let Err(e) = fs::write(&onboarding_path, updated.as_bytes()) {
        log_line(&format!("skip onboarding write failed: {}", e));
        return (format!("跳过新手配置失败：{}", e), true);
    }
    log_line(&format!(
        "skip onboarding patched: {}",
        onboarding_path.display()
    ));

    if let Some(exe) = exe_path.filter(|p| p.exists()) {
        let mut cmd = Command::new(&exe);
        if let Some(dir) = exe.parent() {
            cmd.current_dir(dir);
        }
        match cmd.spawn() {
            Ok(_) => {
                log_line(&format!("skip onboarding relaunched: {}", exe.display()));
                ("已跳过新手配置，正在重启 Typeless".to_string(), false)
            }
            Err(e) => {
                log_line(&format!("skip onboarding relaunch failed: {}", e));
                ("已跳过新手配置，请重新打开 Typeless".to_string(), false)
            }
        }
    } else {
        log_line("skip onboarding done, Typeless exe not found for auto-relaunch");
        ("已跳过新手配置，请重新打开 Typeless".to_string(), false)
    }
}

fn find_typeless_pids() -> Vec<u32> {
    let mut pids = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pids;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if name.eq_ignore_ascii_case("Typeless.exe") {
                    pids.push(entry.th32ProcessID);
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    pids
}

fn query_process_path(pid: u32) -> Option<PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(h);
        if ok && len > 0 {
            Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_existing_and_empty_onboarding_json() {
        let src = r#"{"isCompleted": false, "otherKey": 42}"#;
        let patched = patch_onboarding_json(src);
        let val: Value = serde_json::from_str(&patched).unwrap();
        assert_eq!(val["isCompleted"], Value::Bool(true));
        assert_eq!(val["onboardingTryItPlaygroundIsCompleted"], Value::Bool(true));
        assert_eq!(val["onboardingStep"], Value::String("end_page".to_string()));
        assert_eq!(
            val["onboardingMaxReachedStep"],
            Value::String("end_page".to_string())
        );
        assert_eq!(val["otherKey"], Value::from(42));

        let empty_patched = patch_onboarding_json("");
        let val2: Value = serde_json::from_str(&empty_patched).unwrap();
        assert_eq!(val2["isCompleted"], Value::Bool(true));
    }
}
