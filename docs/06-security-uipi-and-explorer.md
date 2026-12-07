# 06 — Security (UIPI), Privileges & `explorer.exe` Replacement

> **Covers:** Phase 7 (System Integration, UIPI & Shell Replacement).
> **Critical Rule:** Never patch or replace files in `C:\Windows\System32\`. All shell customization uses official Registry keys, Win32 APIs, and user-mode processes.

---

## 1. UIPI (User Interface Privilege Isolation)

Windows assigns every process an **Integrity Level**:
- **Medium Integrity:** Normal user apps (Explorer, browsers, `wm-daemon` by default).
- **High Integrity:** Elevated / Administrator apps (Admin Windows Terminal, Task Manager, installers).

### How UIPI Affects a Window Manager
When `wm-daemon` runs at **Medium Integrity**, Windows blocks it from:
- Moving, resizing, or cloaking **High Integrity** windows (`SetWindowPos`, `DeferWindowPos`, `DwmSetWindowAttribute` fail with `ERROR_ACCESS_DENIED` / `E_ACCESSDENIED`).
- Receiving `WH_KEYBOARD_LL` keystrokes while a High Integrity window has focus!

### Two Clean Solutions
| Approach | Pros | Cons |
| :--- | :--- | :--- |
| **1. Scheduled Task with "Run with highest privileges"** | Easy to set up, no code signing needed, works immediately on login. | Any child process spawned directly by `wm-daemon` inherits Admin privileges unless you explicitly drop tokens (use `explorer.exe` / `IShellDispatch2::ShellExecute` or `CreateProcessWithTokenW` using the desktop shell token to launch normal apps un-elevated!). |
| **2. Application Manifest `uiAccess="true"`** | Runs at Medium+UIPI bypass without full Admin rights; spawned apps stay Medium Integrity! | Executable **must** be digitally signed (a locally trusted self-signed certificate works for personal use) and installed under `C:\Program Files\` or `C:\Windows\System32\`. |

> **Anti-Spaghetti Tip:** If you run `wm-daemon` elevated via Task Scheduler, **do not** spawn user apps (browser, terminal, Discord) via plain `Command::new(...)` — they will all run as Administrator! Instead, write a single `platform/spawn.rs` helper that duplicates the medium-integrity token from the shell (`GetShellWindow` -> `OpenProcessToken` -> `DuplicateTokenEx` -> `CreateProcessWithTokenW`).

---

## 2. Phase 7A: Coexistence Mode (Recommended First!)

Before replacing `explorer.exe`, run `yuki-wm` alongside it and simply hide the native taskbar:

### APIs
- **`FindWindowW(w!("Shell_TrayWnd"), None)`** — Primary monitor taskbar `HWND`.
- **`FindWindowExW(None, prev, w!("Shell_SecondaryTrayWnd"), None)`** — Secondary monitor taskbars (loop until null).
- **`ShowWindow(hwnd, SW_HIDE)`** — Hides the taskbar.
- **`ShowWindow(hwnd, SW_SHOW)`** — **Must be called in your exit/panic handler** so the user gets their taskbar back when stopping `yuki-wm`!

---

## 3. Phase 7B: Per-User `explorer.exe` Replacement

Once `wm-daemon` and `noctalia-win` are rock-solid, you can replace the desktop shell **only for your user account** without touching system-wide settings:

### Registry Key
- **Path:** `HKEY_CURRENT_USER\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon`
- **Value:** `Shell` (`REG_SZ`)
- **Data:** Path to a tiny launcher executable (e.g., `C:\Users\<you>\yuki-wm\yuki-launcher.exe`) that starts `wm-daemon.exe` and `noctalia-win.exe`.

### Important Caveats When `explorer.exe` Is Not the Shell
1. **File Manager:** Running `explorer.exe` normally will try to start the desktop shell unless you pass `explorer.exe /separate` (or open a folder path directly).
2. **System Tray (`Shell_NotifyIconW`):** Background apps (Discord, Steam, VPNs) expect a window of class **`Shell_TrayWnd`** to exist and send `WM_COPYDATA` (`dwData == 1`, `NOTIFYICONDATA`) messages to register tray icons. If you want a native tray without `explorer.exe`, `noctalia-win` must register a hidden `Shell_TrayWnd` window class and broadcast `TaskbarCreated` (`RegisterWindowMessageW("TaskbarCreated")`).
3. **Wallpaper & Lock Screen:** `winlogon.exe` still handles `Ctrl+Alt+Del`, Lock Screen (`Win+L`), and UAC on the Secure Desktop automatically — your shell never needs to touch them.

---

## 4. Mandatory Emergency Safety Net

Never lock yourself out of your desktop while developing a Windows WM:
1. **Built-in Windows escape hatch:** `Ctrl + Shift + Esc` always opens **Task Manager** (via `winlogon`), where you can click *File -> Run new task -> `explorer.exe`*.
2. **Hardcoded emergency keybind in `wm-daemon`:** Even if `config.py` fails to compile, keep two fallback keybinds hardcoded in Rust:
   - `Win + Shift + R` -> Recompile & reload config.
   - `Win + Ctrl + Shift + E` -> Uncloak all windows, restore `Shell_TrayWnd`, launch `explorer.exe`, and exit cleanly.
