# 05 — IPC (Named Pipes), Config Subprocess & Shell (`noctalia-win`) APIs

> **Covers:** Phase 4 (IPC), Phase 4.5 (Python IR compiler), and Phase 6 (`noctalia-win` Shell).
> **Required `windows` features:** `Win32_System_Pipes`, `Win32_UI_Shell`, `Win32_System_Com`, `Win32_Media_Audio`, `Win32_Media_Audio_Endpoints`, `Media_Control`, `UI_Notifications_Management`.

---

## 1. Native Windows IPC: Named Pipes

Windows Named Pipes (`\\.\pipe\yuki-wm-ipc`) are the idiomatic equivalent of Unix domain sockets (`$XDG_RUNTIME_DIR/hypr/...socket.sock`). They support full-duplex framing, per-user ACL security, and zero TCP port conflicts.

### Option A (Recommended): Tokio Built-in Named Pipes
Avoid raw Win32 `OVERLAPPED` I/O boilerplate by using `tokio::net::windows::named_pipe`:
- **Server:** `ServerOptions::new().first_pipe_instance(true).create(r"\\.\pipe\yuki-wm-ipc")`
- **Client (`wm-cli`, `noctalia-win`):** `ClientOptions::new().open(r"\\.\pipe\yuki-wm-ipc")`
- Use **newline-delimited JSON (NDJSON)** or length-prefixed framing (`u32 LE` + payload) so partial reads never corrupt messages.
- Separate two logical modes on the pipe (or two pipes, like Hyprland's `.socket.sock` and `.socket2.sock`):
  1. **Command pipe (`\\.\pipe\yuki-wm-cmd`):** Request/Response (`wm-cli focus left`, `wm-cli query tree`, `wm-cli reload`).
  2. **Event stream pipe (`\\.\pipe\yuki-wm-events`):** Pub/Sub broadcast (`WorkspaceChanged`, `FocusChanged`, `ConfigReloaded`, `ConfigError`) consumed by `noctalia-win`.

### Option B: Raw Win32 APIs (if avoiding Tokio)
- `CreateNamedPipeW`, `ConnectNamedPipe`, `ReadFile`, `WriteFile`, `DisconnectNamedPipe`, `CloseHandle` (`Win32_System_Pipes` + `Win32_Storage_FileSystem`).

---

## 2. Silent Subprocess Execution (Phase 4.5: Python Compiler)

When `wm-daemon` (a GUI/windowless subsystem process) invokes `python config.py --compile`, Windows will briefly flash a black `cmd.exe` console window unless you pass **`CREATE_NO_WINDOW`**:

```rust
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

let output = Command::new("python")
    .args(["config.py", "--compile", "--out", out_path])
    .creation_flags(CREATE_NO_WINDOW)
    .output()?;
```

- Always run this on a **background worker thread** (never on the keyboard hook or main WM state thread) with a hard timeout (e.g. 5 seconds).
- Swap the compiled config atomically using `arc_swap::ArcSwap<CompiledConfig>` so the hook thread reads keybinds lock-free.

---

## 3. Screen Reservation for the Top Bar (`SHAppBarMessage`)

To reserve top-edge screen space for `noctalia-win` so maximized windows and native apps don't overlap your bar:

- **API:** `SHAppBarMessage(dwMessage, &mut app_bar_data)` (`windows::Win32::UI::Shell`)
- **Lifecycle:**
  1. `ABM_NEW` — Register the bar's `HWND` and callback message ID.
  2. `ABM_QUERYPOS` — Propose an edge (`ABE_TOP`) and desired `RECT`; Windows adjusts it around other AppBars.
  3. `ABM_SETPOS` — Commit the reserved space (updates every monitor's `rcWork`!).
  4. `ABM_REMOVE` — **Mandatory in `Drop`!** Unregisters the AppBar on exit so screen space isn't left stranded.

> **Alternative (Simpler for `yuki-wm`):** If `wm-daemon` manages all tiled windows, `noctalia-win` can simply tell `wm-daemon` its reserved inset via IPC (`SetReservedArea { monitor, top: 32 }`) while still optionally calling `SHAppBarMessage` for non-tiled/maximized windows.

---

## 4. Core Audio / WASAPI (Volume & OSD)

Windows audio volume and mute controls use **COM** (not plain Win32 functions).

### Initialization Rule
Every thread that calls COM must initialize it once:
- `CoInitializeEx(None, COINIT_MULTITHREADED)` (paired with `CoUninitialize()` in a `Drop` guard).

### Core Interfaces (`Win32_Media_Audio`, `Win32_Media_Audio_Endpoints`)
1. **`CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)`** -> **`IMMDeviceEnumerator`**
2. **`enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia)`** -> **`IMMDevice`**
3. **`device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)`** -> **`IAudioEndpointVolume`**
4. Operations on `IAudioEndpointVolume`:
   - `GetMasterVolumeLevelScalar()` / `SetMasterVolumeLevelScalar(0.0..=1.0, &GUID)`
   - `GetMute()` / `SetMute(bool, &GUID)`
   - `RegisterControlChangeNotify(&callback)` (`IAudioEndpointVolumeCallback`) -> push notifications whenever *any* app or hardware key changes volume (drives the OSD with zero polling!).
5. Register `IMMNotificationClient` on `IMMDeviceEnumerator` to detect default output device changes (e.g., plugging in headphones).

---

## 5. WinRT Media Controls & System Notifications

### Media Controls (`Windows.Media.Control`)
- **`GlobalSystemMediaTransportControlsSessionManager::RequestAsync()`**
  - Returns the active media session (Spotify, Chrome/YouTube, VLC, etc.).
  - `GetCurrentSession()` -> `TryGetMediaPropertiesAsync()` (title, artist, album art thumbnail stream), `GetPlaybackInfo()`, `TryTogglePlayPauseAsync()`, `TrySkipNextAsync()`, `TrySkipPreviousAsync()`.
  - Works from **unpackaged** desktop `.exe` apps on Windows 10 1809+ / Windows 11!

### Notifications (`Windows.UI.Notifications.Management`)
- **`UserNotificationListener::Current()`**
  - Call `RequestAccessAsync()` (prompts user for permission on first run).
  - Subscribe to `NotificationChanged` and query `GetNotificationsAsync(NotificationKinds::Toast)`.
  - **Important Caveat:** On Windows 10/11, `UserNotificationListener` requires **Package Identity** (an MSIX package or a sparse MSIX manifest registered via `Add-AppxPackage -ExternalLocation`) to grant `UserNotificationListenerAccessStatus::Allowed`. Plan for a lightweight sparse package manifest for `noctalia-win` when you reach Phase 6!

---

## 6. Dynamic Wallpaper Palette (`SPI_GETDESKWALLPAPER`)

- **API:** `SystemParametersInfoW(SPI_GETDESKWALLPAPER, buf.len() as u32, Some(buf.as_mut_ptr() as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))`
  - Reads the current wallpaper file path (UTF-16, allocate at least `MAX_PATH` / 260 `u16`s).
- Listen for `WM_SETTINGCHANGE` with `wparam == SPI_SETDESKWALLPAPER.0` on a hidden window to automatically recompute the Material You / dominant color palette whenever the user changes their wallpaper!
