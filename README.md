# TypelessFloat

**English** | [简体中文](./README.zh-CN.md)

A lightweight native **Rust** desktop floating button & input-box long-press controller for **Typeless** on Windows. Compiles into a single standalone `.exe` with zero external runtime dependencies.

## Features

- **Customizable Input-Box Start Gesture** *(inspired by `2252scyii/talpo`)*:
  - Configure via the right-click menu → **Gesture Settings (`手势设置…`)** native dialog: choose **Left or Right mouse button** × **Hold (`0.3s – 3.0s`, default `1.0s`) or Double-Click**, plus a 1-click quick enable/disable toggle in the menu.
  - Works in any editable text input (native controls, browser `<input>`/`<textarea>`/`contenteditable`, VS Code, chat apps, and password fields).
  - **Anti-misoperation**: For Hold mode, invisible for the initial delay (zero flicker on normal clicks), cancels immediately if the pointer moves beyond `9px` (drag-selecting text works untouched), and suppresses context menus on Right-Hold / Right-Double-Click triggers.
  - **Minimalist cursor countdown ring**: During Hold, a crisp `talpo`-style dark circular progress ring fills beside the cursor (accented in the active mode's color) and disappears immediately upon triggering.
- **Unified Double-Click Anywhere to Stop + Auto Focus Restore**:
  - Whether started via input-box long-press or clicking the desktop floating button, mouse stopping is strictly limited to **double-clicking the left mouse button anywhere** or **clicking the floating button**.
  - Single-clicks, scrolling, and right-clicking in other windows/tabs while speaking never interrupt recording.
  - On double-click stop, Click 1 passes normally while Click 2 is silently swallowed (preventing accidental word selection or file opening), then TypelessFloat automatically restores focus back to the original window, original browser tab (Chrome/Edge/Brave/Firefox), and original input box before ending recording.
- **Selected-Text Overwrite (Keyboard-Free Editing)**:
  - Drag-select or double-click text you want to replace, then long-press or click the floating button to dictate. TypelessFloat snapshots and preserves/restores your text selection (via Windows UIA3 `TextPattern` + Win32 `EM_GETSEL`/`EM_SETSEL`) so new speech cleanly overwrites the selected span.
- **Non-Activating Desktop Floating Button & 3 Modes** *(auto-synced from `%AppData%\Typeless.exe\app-settings.json`)*:
  - **Dictation** (`dictationMode`, default `Ctrl + Alt`): Lime-green icon
  - **Translation** (`translationMode`, default `Right Alt + Right Shift`): Sky-blue icon with `译` badge
  - **Ask Anything** (`askAnythingMode`, default `Right Alt + Space`): Violet icon with `问` badge
- **Closed-Loop Microphone Sync & Utilities**:
  - Reads Windows microphone privacy registry status to verify start/stop, auto-retries once on timeout, syncs external stops, and includes a 10-minute auto-stop safeguard.
  - Right-click utilities: reload shortcuts and **Skip Onboarding (`跳过新手配置`)**.
  - `PerMonitorV2` High DPI aware with persisted position, active mode, and hold preferences in `%AppData%\TypelessFloat\`.

## Usage

### Option 1: Download Prebuilt Binary
Download `TypelessFloat.exe` from **[Releases](../../releases)** and double-click to run:
- **Hold left click in any input box (default `1.0s`, customizable)**: Start recording hands-free (release to keep speaking)
- **Double-click left button anywhere** or **click the floating button**: Auto-restore original input box & selection, then stop recording
- **Left drag on floating button**: Move anywhere on screen
- **Right click on floating button**: Switch mode, toggle input-box gesture, open **Gesture Settings (`手势设置…`)**, reload shortcuts, skip onboarding, or exit

### Option 2: Build from Source
Requires Rust (`stable-x86_64-pc-windows-gnu` or `msvc`, no Visual Studio needed when using the self-contained GNU toolchain):

```bat
build.bat
```

Produces a standalone single-file `TypelessFloat.exe` in the repository root.

## Project Structure

```text
├── Cargo.toml           # Rust manifest (windows 0.58, serde_json, png)
├── build.rs             # Pure-Rust COFF .rsrc generator (embeds app.ico & app.manifest)
├── build.bat            # One-click release build script
├── assets/
│   ├── button.png       # Floating button artwork (embedded via include_bytes!)
│   ├── app.ico          # Application icon
│   └── app.manifest     # PerMonitorV2 DPI awareness and execution level manifest
└── src/
    ├── main.rs          # Entry point, single-instance mutex, PerMonitorV2 DPI
    ├── app.rs           # Floating window, session state machine, Win32 menu
    ├── uia.rs           # Dedicated MTA UIA3 probe, browser tab capture, focus & selection restore
    ├── gesture.rs       # Deterministic hold & double-click stop state machines + unit tests
    ├── hooks.rs         # Zero-blocking WH_MOUSE_LL / WH_KEYBOARD_LL hooks
    ├── render.rs        # GDI+ rendering (tinted icon, badges, talpo countdown ring, toast)
    ├── ring_overlay.rs  # Cursor-following layered countdown ring window
    ├── settings_dialog.rs # Native Win32 PerMonitorV2 gesture settings dialog
    ├── toast.rs         # Non-activating status/warning toast overlay
    ├── shortcut.rs      # Typeless shortcut sync & extended-key SendInput simulation
    ├── mic_watcher.rs   # Windows microphone ConsentStore registry watcher
    ├── onboarding.rs    # Skip Typeless onboarding utility
    └── config.rs        # State persistence & logging
```

## Notes

- Requires **Typeless** for Windows installed and running with toggle-style shortcuts (hardware `Fn` keys are not supported).
- Runs as standard user (`asInvoker`). If the foreground window or Typeless runs as Administrator, Windows UIPI will block simulated keystrokes.
