# `yuki-wm` — Windows Window Manager API & Architecture Docs

This directory contains the Win32, DWM, COM, and WinRT API reference and architectural guidelines required to build **`yuki-wm`** in Rust without turning the codebase into spaghetti.

Every guide maps directly to the phases in [`implementation_plan.md`](../implementation_plan.md) and documents the exact **`windows` crate (`windows-rs`)** feature flags, function signatures, threading rules, and real-world Windows gotchas (DPI, invisible borders, UIPI, ghost windows, focus stealing, and `WH_KEYBOARD_LL` timeouts).

---

## Documentation Index

| File | Scope | Plan Phases |
| :--- | :--- | :--- |
| [`01-architecture-and-ffi.md`](./01-architecture-and-ffi.md) | Anti-spaghetti layering, thread topology, RAII wrappers, error handling, crash uncloak safety | All Phases |
| [`02-win32-windowing-and-dpi.md`](./02-win32-windowing-and-dpi.md) | DPI awareness, monitor/window enumeration, ghost-window filtering, extended frame bounds, `DeferWindowPos`, focus | Phase 1, 3 |
| [`03-events-and-input-hooks.md`](./03-events-and-input-hooks.md) | Win32 message loop, `SetWinEventHook` (`WINEVENT_OUTOFCONTEXT`), `RegisterHotKey` vs `WH_KEYBOARD_LL` | Phase 2, 4 |
| [`04-dwm-aesthetics-and-cloaking.md`](./04-dwm-aesthetics-and-cloaking.md) | `DwmGetWindowAttribute` / `DwmSetWindowAttribute`, cloaking, rounded corners, border overlay, `DwmFlush` animations | Phase 3, 5 |
| [`05-ipc-and-shell-apis.md`](./05-ipc-and-shell-apis.md) | Named Pipes IPC, `CREATE_NO_WINDOW`, `SHAppBarMessage`, WASAPI Core Audio, WinRT Media/Notifications, Wallpaper | Phase 4, 4.5, 6 |
| [`06-security-uipi-and-explorer.md`](./06-security-uipi-and-explorer.md) | UIPI & elevation (`uiAccess`), hiding/replacing `explorer.exe`, `Shell_TrayWnd`, emergency recovery | Phase 7 |
| [`07-rust-crates-and-modules.md`](./07-rust-crates-and-modules.md) | Rust crates vs. modules cheat sheet: creating library crates, path dependencies, workspaces, and `mod` declarations | Reference |

---

## `windows` Crate Feature Flags (`Cargo.toml`)

Keep `windows` crate dependencies **strictly inside `wm-daemon`** (and `noctalia-win` if written in Rust). Never import `windows` into `wm-core` or `wm-config` so your layout logic stays 100% platform-agnostic and unit-testable.

Enable only the namespaces you need to keep compile times fast:

```toml
[dependencies]
windows = { version = "0.61", features = [
    # Core types: HWND, RECT, BOOL, HANDLE, LPARAM, WPARAM, HRESULT
    "Win32_Foundation",

    # Window enumeration, styles, DeferWindowPos, hooks, message loop, focus
    "Win32_UI_WindowsAndMessaging",

    # Monitor enumeration (EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow)
    "Win32_Graphics_Gdi",

    # High DPI (SetProcessDpiAwarenessContext, GetDpiForMonitor)
    "Win32_UI_HiDpi",

    # WinEvent hooks (SetWinEventHook, UnhookWinEvent)
    "Win32_UI_Accessibility",

    # Keyboard & input (RegisterHotKey, SendInput, VIRTUAL_KEY, KBDLLHOOKSTRUCT)
    "Win32_UI_Input_KeyboardAndMouse",

    # Desktop Window Manager (DwmGetWindowAttribute, DwmSetWindowAttribute, DwmFlush)
    "Win32_Graphics_Dwm",

    # Threading & process inspection (GetWindowThreadProcessId, OpenProcess, QueryFullProcessImageNameW)
    "Win32_System_Threading",
    "Win32_System_ProcessStatus",

    # Named Pipes (or use tokio::net::windows::named_pipe)
    "Win32_System_Pipes",
    "Win32_Storage_FileSystem",
    "Win32_Security",

    # Shell / AppBars / Tray (SHAppBarMessage, Shell_NotifyIconW) — Phase 6 & 7
    "Win32_UI_Shell",

    # Core Audio / WASAPI (IMMDeviceEnumerator, IAudioEndpointVolume) — Phase 6
    "Win32_System_Com",
    "Win32_Media_Audio",
    "Win32_Media_Audio_Endpoints",

    # WinRT Media & Notifications — Phase 6
    "Media_Control",
    "UI_Notifications_Management",
] }
```

> **Tip:** Check the latest `windows` crate version on [crates.io/crates/windows](https://crates.io/crates/windows) and browse exact Rust signatures and required feature flags at [microsoft.github.io/windows-docs-rs](https://microsoft.github.io/windows-docs-rs/).

---

## Official Reference Links

- **Microsoft Learn — Win32 Windowing:** https://learn.microsoft.com/en-us/windows/win32/winmsg/windows
- **Microsoft Learn — Desktop Window Manager (DWM):** https://learn.microsoft.com/en-us/windows/win32/dwm/dwm-overview
- **Microsoft Learn — High DPI Desktop Application Development:** https://learn.microsoft.com/en-us/windows/win32/hidpi/high-dpi-desktop-application-development-on-windows
- **Microsoft Learn — WinEvents (`SetWinEventHook`):** https://learn.microsoft.com/en-us/windows/win32/winauto/winevents
- **Microsoft Learn — Hooks (`SetWindowsHookExW`):** https://learn.microsoft.com/en-us/windows/win32/winmsg/hooks
- **Microsoft Learn — Named Pipes:** https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipes
- **Microsoft Learn — Application Desktop Toolbars (AppBars):** https://learn.microsoft.com/en-us/windows/win32/shell/application-desktop-toolbars
- **Microsoft Learn — Core Audio APIs (WASAPI):** https://learn.microsoft.com/en-us/windows/win32/coreaudio/core-audio-apis-in-windows-vista
- **Microsoft Learn — `windows-rs` Rust Docs:** https://microsoft.github.io/windows-docs-rs/
- **Open-Source Reference WMs in Rust:**
  - Komorebi: https://github.com/LGUG2Z/komorebi
  - GlazeWM: https://github.com/glzr-io/glazewm
