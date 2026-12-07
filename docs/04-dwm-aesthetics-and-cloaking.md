# 04 — Desktop Window Manager (DWM), Cloaking & Animations

> **Covers:** Phase 3 (Workspace Cloaking) and Phase 5 (Hyprland-style Borders, Blur & Animations).
> **Required `windows` features:** `Win32_Foundation`, `Win32_Graphics_Dwm`, `Win32_UI_WindowsAndMessaging`.

---

## 1. `DwmGetWindowAttribute` & `DwmSetWindowAttribute` Reference

All DWM visual and cloaking features go through two functions in `windows::Win32::Graphics::Dwm`:
- **`DwmGetWindowAttribute(hwnd, attr, pv_attr, cb_attr)`**
- **`DwmSetWindowAttribute(hwnd, attr, pv_attr, cb_attr)`**

| `DWMWINDOWATTRIBUTE` | Direction | Rust Value Type | Min OS | Purpose in `yuki-wm` |
| :--- | :--- | :--- | :--- | :--- |
| `DWMWA_EXTENDED_FRAME_BOUNDS` | Get | `RECT` | Vista+ | True visual window bounds excluding invisible resize shadows (essential for gap accuracy). |
| `DWMWA_CLOAKED` | Get | `u32` (bitmask) | Win 8+ | Check if a window is hidden by OS/UWP (`DWM_CLOAKED_APP = 1`, `DWM_CLOAKED_SHELL = 2`, `DWM_CLOAKED_INHERITED = 4`). |
| `DWMWA_CLOAK` | Set | `BOOL` (`i32`) | Win 8+ | Instantly hide/show windows on inactive workspaces without `SW_HIDE` glitches. |
| `DWMWA_TRANSITIONS_FORCEDISABLED` | Set | `BOOL` (`i32`) | Vista+ | Disables slow native Windows minimize/restore/open animations so `yuki-wm` feels snappy. |
| `DWMWA_WINDOW_CORNER_PREFERENCE` | Set | `DWM_WINDOW_CORNER_PREFERENCE` | Win 11 | Force rounded (`DWMWCP_ROUND`), slightly rounded (`DWMWCP_ROUNDSMALL`), or sharp (`DWMWCP_DONOTROUND`) corners. |
| `DWMWA_BORDER_COLOR` | Set | `COLORREF` (`0x00BBGGRR`) | Win 11 | Native 1px DWM border color. Use `DWMWA_COLOR_NONE` (`0xFFFFFFFE`) to hide native border when drawing a custom overlay. |
| `DWMWA_SYSTEMBACKDROP_TYPE` | Get/Set | `DWM_SYSTEMBACKDROP_TYPE` | Win 11 22H2+ | Mica (`DWMSBT_MAINWINDOW`), Acrylic (`DWMSBT_TRANSIENTWINDOW`), Tabbed (`DWMSBT_TABBEDWINDOW`) for `noctalia-win`. |

> **Color Byte Order Warning:** Win32 `COLORREF` is **`0x00BBGGRR`** (BGR, **not** RGB!). Convert `#RRGGBB` cleanly once in `wm-config` / Python compiler so `wm-daemon` never swaps red and blue.

---

## 2. Workspaces via Cloaking (`DWMWA_CLOAK`) — & Its Pitfalls

### Why Cloak instead of `ShowWindow(SW_HIDE)`?
- `SW_HIDE` triggers internal visibility state changes that break Electron/Chromium/WPF apps (blank canvases on restore, missing taskbar icons, focus bugs).
- `SW_MINIMIZE` clutters the taskbar and plays restore animations.
- **`DWMWA_CLOAK`** tells DWM to stop compositing the window while leaving its Win32 visibility state intact -> zero flicker, instant workspace switching.

### Critical Real-World Pitfall: Cross-Process `E_ACCESSDENIED`
On Windows, `DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, ...)` can return **`E_ACCESSDENIED` (`0x80070005`)** for:
- Elevated (Administrator) windows when `wm-daemon` runs at Medium integrity.
- Certain protected UWP / `ApplicationFrameWindow` or system windows.

**Clean Architecture Rule:** Wrap workspace hiding behind a small strategy helper in `platform/visibility.rs`:
1. Try `DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, TRUE)`.
2. If `Ok(())`, record `hwnd` in the `cloaked_windows` safety set (for crash uncloaking!).
3. If `Err(E_ACCESSDENIED)`, log once and fall back gracefully (e.g., `SetWindowPos` off-screen or `ShowWindow(SW_HIDE)` if configured, or mark window as sticky/unmanaged). **Never crash the daemon.**

---

## 3. Custom Border / Glow Overlay Window (Phase 5)

Native `DWMWA_BORDER_COLOR` is limited to a **1px solid color** on Windows 11. For Hyprland-style thick borders, gradients, or glow:

### Required Window Styles
Create a lightweight borderless overlay window (`CreateWindowExW`) with:
- **Style:** `WS_POPUP`
- **Extended Styles:**
  - `WS_EX_LAYERED` — allows per-pixel alpha transparency (`UpdateLayeredWindow` or DirectComposition + `wgpu`/D2D).
  - `WS_EX_TRANSPARENT` — makes the overlay **100% click-through** (mouse clicks pass directly to the window beneath).
  - `WS_EX_NOACTIVATE` — prevents the overlay from ever stealing keyboard focus.
  - `WS_EX_TOOLWINDOW` — hides the overlay from Alt-Tab and the Windows Taskbar.

### Keeping the Border Synced Without Flicker
- Position the overlay around the focused window's **`DWMWA_EXTENDED_FRAME_BOUNDS`** rect (expanded by border thickness).
- Match Z-order using `SetWindowPos(overlay_hwnd, hwnd_insert_after, ..., SWP_NOACTIVATE | SWP_SHOWWINDOW)` where `hwnd_insert_after` is the focused window's `HWND` (or `GetWindow(focused_hwnd, GW_HWNDPREV)` so it sits immediately above/below without being permanently `HWND_TOPMOST` over fullscreen games!).
- Hide the overlay immediately when the focused window is fullscreen (`rcWindow == rcMonitor`) or minimized.

---

## 4. VSync-Locked Animations (`DwmFlush`)

Never use `std::thread::sleep(Duration::from_millis(16))` for window animations — Windows timer resolution is coarse (~15.6 ms) and drifts out of phase with the display refresh rate, causing stutter.

### APIs
- **`DwmFlush()`** (`windows::Win32::Graphics::Dwm`)
  - Blocks the calling thread until the next Desktop Window Manager composition pass (true VSync at 60Hz / 120Hz / 144Hz / 240Hz!).
  - **Must run on its own dedicated animation thread (Thread E)** — never call `DwmFlush()` on the Main WM State Thread or any hook thread!
- **`DwmGetCompositionTimingInfo(None, &mut timing)`**
  - Queries the exact DWM refresh rate (`rateRefresh`) to compute frame delta time cleanly.

### Performance Tip for Electron / WinUI Apps
Resizing heavy apps (VS Code, Discord, Chrome) every frame at 144Hz triggers layout recalculations inside those apps and causes severe lag.
- **Best practice:** Animate **position** smoothly (or use short 120–180 ms cubic Bézier curves) and apply the **final size immediately** on frame 0 for known heavy apps, or throttle resize frames cleanly.
