#![cfg_attr(not(test), windows_subsystem = "windows")]

mod app;
mod config;
mod gesture;
mod hooks;
mod mic_watcher;
mod onboarding;
mod render;
mod ring_overlay;
mod settings_dialog;
mod shortcut;
mod toast;
mod uia;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

fn main() {
    // Log panics to %AppData%\TypelessFloat\app.log so diagnostics are never lost.
    std::panic::set_hook(Box::new(|info| {
        config::log_line(&format!("fatal panic: {}", info));
    }));

    // Enforce PerMonitorV2 DPI awareness at runtime (in addition to embedded manifest).
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // Single-instance mutex matching the original TypelessFloat name.
    let mutex_name: Vec<u16> = "Local\\TypelessFloat.SingleInstance\0"
        .encode_utf16()
        .collect();
    let mutex = unsafe { CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr())) };
    let Ok(handle) = mutex else {
        return;
    };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            let _ = CloseHandle(handle);
        }
        return;
    }

    app::run();

    unsafe {
        let _ = CloseHandle(handle);
    }
}
