# TypelessFloat

**English** | [简体中文](./README.zh-CN.md)

A lightweight, non-activating Windows desktop floating button for **Typeless** with one-click voice control and instant multi-mode switching. Zero external dependencies — compiles into a single self-contained executable using Windows' built-in `.NET Framework 4.x` compiler.

## Features

- **Never steals input focus**: Built with `WS_EX_NOACTIVATE` and `UpdateLayeredWindow` per-pixel alpha rendering, so your text cursor stays in the active app while transparent edges pass clicks through.
- **Right-click mode switching** (automatically synced from `%AppData%\Typeless.exe\app-settings.json`):
  - **Dictation** (`dictationMode`, default `Ctrl + Alt`): Lime-green icon
  - **Translation** (`translationMode`, default `Right Alt + Right Shift`): Sky-blue icon with `译` badge
  - **Ask Anything** (`askAnythingMode`, default `Right Alt + Space`): Violet icon with `问` badge
- **Closed-loop microphone sync**: Reads Windows microphone privacy registry status to verify that Typeless actually started/stopped recording, with automatic 1x retry on timeout, external hotkey stop sync, and a 10-minute auto-stop safeguard.
- **Accurate right-side modifier simulation**: Uses `MapVirtualKey(..., MAPVK_VK_TO_VSC_EX)` with `KEYEVENTF_EXTENDEDKEY` so `RightAlt`, `RightCtrl`, and modifier+key combos like `RightAlt + Space` trigger reliably.
- **Right-click utilities**:
  - Reload Typeless shortcuts on demand
  - **Skip Onboarding (`跳过新手配置`)**: Cleanly closes Typeless, backs up and updates local `app-onboarding.json` to completed, and relaunches Typeless — handy when switching to a fresh account.
- **Per-monitor High DPI & persistent state**: `PerMonitorV2` aware, free dragging with screen-edge clamping, and automatic persistence of window position and active mode in `%AppData%\TypelessFloat\`.

## Usage

### Option 1: Download Prebuilt Binary
Download the latest `TypelessFloat.exe` from the **[Releases](../../releases)** page and double-click to run:
- **Left click**: Start / stop voice input for the active mode (the button smoothly scales up while active)
- **Left drag**: Move the floating button anywhere on screen
- **Right click**: Switch between Dictation / Translation / Ask Anything, reload shortcuts, skip onboarding, or exit

### Option 2: Build from Source
No Visual Studio required. On Windows 10/11, simply run the build script in the repository root (uses the built-in `.NET Framework 4.x` `csc.exe`):

```bat
build.bat
```

This produces a standalone `TypelessFloat.exe` in the same folder.

## Project Structure

```text
├── build.bat            # One-click .NET Framework 4.x single-file build script
├── src/
│   ├── FloatButton.cs   # Core app (floating window, shortcut sync, state machine, 3-mode rendering, skip onboarding)
│   └── app.manifest     # PerMonitorV2 DPI awareness and execution level manifest
└── assets/
    ├── button.png       # Floating button artwork (embedded as a manifest resource)
    └── app.ico          # Application icon
```

## Notes

- Requires **Typeless** for Windows to be installed and running, with toggle-style shortcuts (press once to start, press again to stop; hardware `Fn` keys are not supported).
- Runs with standard user privileges (`asInvoker`). If the foreground window or Typeless runs as Administrator, Windows UIPI will block simulated keystrokes.
