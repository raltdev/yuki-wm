# 02 — Win32 Windowing, DPI Awareness & Positioning APIs

> **Covers:** Phase 1 (FFI & Enumeration) and Phase 3 (Tiling Geometry & Focus).
> **Required `windows` features:** `Win32_Foundation`, `Win32_UI_WindowsAndMessaging`, `Win32_Graphics_Gdi`, `Win32_UI_HiDpi`, `Win32_Graphics_Dwm`, `Win32_System_Threading`.

---

## 1. DPI Awareness (Call FIRST in `main()`)

If you skip DPI awareness, Windows **virtualizes coordinates** on scaled monitors (e.g., 125%, 150%, 200%). Your WM will receive scaled coordinates from one API and physical pixels from another, causing windows to teleport or misalign across mixed-DPI monitors.

### API
- **`SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)`**
  - Module: `windows::Win32::UI::HiDpi`
  - Docs: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setprocessdpiawarenesscontext
  - **Rule:** Call this as the very first line of `main()` (or declare `<dpiAwareness>PerMonitorV2</dpiAwareness>` in your `.exe` application manifest) **before creating any `HWND` or querying any monitor**.
- **`GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y)`**
  - Use to scale configured gaps/borders consistently across monitors (scale factor = `dpi_x as f32 / 96.0`).

---

## 2. Monitor Enumeration

### APIs
- **`EnumDisplayMonitors(HDC::default(), None, Some(monitor_enum_proc), lparam)`**
  - Module: `windows::Win32::Graphics::Gdi`
  - Docs: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumdisplaymonitors
- **`GetMonitorInfoW(hmonitor, &mut monitor_info)`**
  - Pass a `MONITORINFOEXW` (with `cbSize = size_of::<MONITORINFOEXW>() as u32`).
  - **`rcMonitor`:** Full physical bounds of the monitor (use for true fullscreen).
  - **`rcWork`:** Work area excluding the taskbar and registered AppBars (use for tiling!).
  - **`dwFlags & MONITORINFOF_PRIMARY != 0`:** Identifies the primary monitor.
  - **`szDevice`:** Stable device name (e.g., `\\.\DISPLAY1`).
- **`MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)`**
  - Finds which monitor currently owns a given `HWND`.

### Hotplug Handling
Listen for `WM_DISPLAYCHANGE` and `WM_DPICHANGED` on a hidden message-only window (`HWND_MESSAGE`) to re-enumerate monitors and reflow workspaces when a display is plugged/unplugged or scaling changes.

---

## 3. Window Enumeration & Ghost-Window Filtering

`EnumWindows` returns **hundreds** of invisible, helper, UWP suspended, and shell overlay windows. Filtering them cleanly in one dedicated function (`is_manageable_window(hwnd) -> bool`) prevents endless edge-case bugs.

### Core Inspection APIs
| API | Module | Purpose |
| :--- | :--- | :--- |
| `EnumWindows` | `UI::WindowsAndMessaging` | Enumerates all top-level `HWND`s safely (never loop `GetWindow` manually). |
| `IsWindow` / `IsWindowVisible` | `UI::WindowsAndMessaging` | Rejects dead or hidden windows (`WS_VISIBLE` not set). |
| `IsIconic` / `IsZoomed` | `UI::WindowsAndMessaging` | Checks if minimized or maximized. |
| `GetWindowLongPtrW(hwnd, GWL_STYLE)` | `UI::WindowsAndMessaging` | Reads `WS_*` style bits (`WS_CHILD`, `WS_POPUP`, `WS_CAPTION`, `WS_THICKFRAME`). |
| `GetWindowLongPtrW(hwnd, GWL_EXSTYLE)` | `UI::WindowsAndMessaging` | Reads `WS_EX_*` bits (`WS_EX_TOOLWINDOW`, `WS_EX_NOACTIVATE`, `WS_EX_APPWINDOW`). |
| `GetWindow(hwnd, GW_OWNER)` | `UI::WindowsAndMessaging` | Checks if the window is owned (dialogs, popups, splash screens). |
| `GetAncestor(hwnd, GA_ROOTOWNER)` | `UI::WindowsAndMessaging` | Finds root owner for Alt-Tab / popup filtering. |
| `GetWindowTextW` / `GetClassNameW` | `UI::WindowsAndMessaging` | Reads title and Win32 class name (UTF-16 -> `String`). |
| `GetWindowThreadProcessId` | `UI::WindowsAndMessaging` | Gets PID to query `.exe` name via `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `QueryFullProcessImageNameW`. |
| `DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, ...)` | `Graphics::Dwm` | Detects cloaked UWP/shell windows (must be `0` unless *we* cloaked it!). |

### Battle-Tested `is_manageable_window` Checklist
A window should generally be **managed (tiled)** only if:
1. `IsWindowVisible(hwnd)` is `true` (unless tracked as cloaked by `yuki-wm` itself).
2. `DWMWA_CLOAKED == 0` (ignores suspended UWP apps like Calculator/Settings in the background and Windows Virtual Desktop windows).
3. Style does **not** have `WS_CHILD`.
4. Extended style does **not** have `WS_EX_TOOLWINDOW` or `WS_EX_NOACTIVATE` (unless `WS_EX_APPWINDOW` is explicitly set).
5. Not owned (`GetWindow(hwnd, GW_OWNER)` is null) — owned windows are typically modal dialogs/popups and should **float**, not tile.
6. Class name is **not** in the system denylist:
   - `Progman`, `WorkerW` (Desktop wallpaper host)
   - `Shell_TrayWnd`, `Shell_SecondaryTrayWnd` (Taskbar)
   - `Windows.UI.Core.CoreWindow` (Raw UWP core host — manage the outer `ApplicationFrameWindow` instead!)
   - `ForegroundStaging`, `ApplicationManager_DesktopShellWindow`, `MultitaskingViewFrame`, `XamlExplorerHostIslandWindow`
7. Title is non-empty (or matches an explicit user rule).

> **Tip:** Distinguish between **"Ignore completely"** (tooltips, taskbar, `WorkerW`) and **"Track as Floating"** (dialogs, fixed-size windows without `WS_THICKFRAME`, popouts). Putting that decision into a single `WindowClassification { Ignore, Tile, Float }` enum eliminates scattered `if` checks.

---

## 4. Invisible Resize Borders (`DWMWA_EXTENDED_FRAME_BOUNDS`)

**One of the biggest Win32 traps:** On Windows 10/11, `GetWindowRect(hwnd)` includes **invisible ~7px resize shadows** on the left, right, and bottom edges. If you tile windows using `GetWindowRect` directly, every window will have mysterious ~14px gaps between them!

### The Exact Fix (Border Compensation)
Compute the invisible border inset per window:

```rust
// 1. Get raw Win32 rect (includes invisible resize borders)
let raw_rect = get_window_rect(hwnd)?;
// 2. Get true visible rect from DWM
let visible_rect = dwm_extended_frame_bounds(hwnd)?;

// 3. Calculate invisible padding on each side
let inset_left   = visible_rect.left   - raw_rect.left;
let inset_top    = visible_rect.top    - raw_rect.top;
let inset_right  = raw_rect.right      - visible_rect.right;
let inset_bottom = raw_rect.bottom     - visible_rect.bottom;

// 4. Expand target tile rect so the VISIBLE frame lands exactly on `target`
let adjusted = RECT {
    left:   target.left   - inset_left,
    top:    target.top    - inset_top,
    right:  target.right  + inset_right,
    bottom: target.bottom + inset_bottom,
};
```

> **Note:** Always query `DWMWA_EXTENDED_FRAME_BOUNDS` **after** the window is visible (not minimized/cloaked), or cache the inset per `HWND` when it's visible on screen.

---

## 5. Flicker-Free Batch Positioning (`DeferWindowPos`)

Calling `SetWindowPos` in a loop causes visible tearing and cascading repaint storms. Always batch layout updates with **`BeginDeferWindowPos` → `DeferWindowPos` → `EndDeferWindowPos`**:

- **`BeginDeferWindowPos(count)`** -> returns `HDWP`.
- **`DeferWindowPos(hdwp, hwnd, HWND_TOP, x, y, w, h, flags)`** -> returns **updated `HDWP`** (always reassign `hdwp = DeferWindowPos(...)` because Windows may reallocate the internal buffer!).
- **`EndDeferWindowPos(hdwp)`** -> commits all moves/resizes atomically.

### Recommended `SET_WINDOW_POS_FLAGS`
- `SWP_NOZORDER`: Don't scramble window stacking order during tiling.
- `SWP_NOACTIVATE`: Don't steal focus when reflowing background tiles.
- `SWP_FRAMECHANGED`: Use occasionally if frame styles changed.
- **Avoid `SWP_ASYNCWINDOWPOS` inside `DeferWindowPos` unless needed**, or use it carefully when a hung app would otherwise stall the WM thread (better yet: check `IsHungAppWindow(hwnd)` before touching a window!).

### Maximized / Minimized Windows
If a window is maximized (`IsZoomed(hwnd)`), `DeferWindowPos` alone can leave it in a weird half-maximized state. Restore it first with `ShowWindow(hwnd, SW_RESTORE)` or `SetWindowPlacement(hwnd, &placement)` with `showCmd = SW_SHOWNORMAL`.

---

## 6. Focus Management & Foreground Lock Workaround

Windows restricts background processes from calling **`SetForegroundWindow(hwnd)`** (it often fails silently and just flashes the taskbar icon).

### APIs
- **`GetForegroundWindow()`** — returns currently focused `HWND`.
- **`SetForegroundWindow(hwnd)`** — requests focus.
- **`BringWindowToTop(hwnd)`** — brings window to top of Z-order.
- **`AllowSetForegroundWindow(ASFW_ANY)`** — grants permission if your process already owns foreground.
- **`AttachThreadInput(current_tid, fg_tid, TRUE/FALSE)`** — temporary workaround when switching focus from a non-foreground thread:
  1. Get `fg_hwnd = GetForegroundWindow()` and its thread `fg_tid = GetWindowThreadProcessId(fg_hwnd)`.
  2. Get `cur_tid = GetCurrentThreadId()`.
  3. If `fg_tid != cur_tid`: `AttachThreadInput(cur_tid, fg_tid, true)`.
  4. Call `SetForegroundWindow(target_hwnd)` and `BringWindowToTop(target_hwnd)`.
  5. **Always detach** (`AttachThreadInput(cur_tid, fg_tid, false)`) in a `Drop` guard so threads never stay coupled!
- Alternative (cleaner, used by several WMs): Send a synthetic no-op `Alt` key event or rely on `WH_KEYBOARD_LL` (a process that just received low-level keyboard input is often granted foreground lock temporarily).
