# 01 — Architecture, FFI Boundary & Anti-Spaghetti Rules

Building a Window Manager on Windows turns into spaghetti code fast when **Win32 `unsafe` calls, threading, layout math, and event callbacks** get mixed together. This document defines the strict boundaries that keep `yuki-wm` clean, testable, and crash-safe.

---

## 1. The 3-Layer Isolation Rule

Never call raw Win32 functions directly from layout, workspace, or command-handling code. Split responsibilities into three layers:

```text
┌────────────────────────────────────────────────────────────────┐
│ Layer 1: Pure Domain (`wm-core`)                               │
│  - BSP/Dwindle tree (SlotMap), Workspaces, Monitor rects       │
│  - ZERO `windows` crate imports, ZERO `unsafe`                 │
│  - Input:  WmEvent / WmCommand (pure Rust enums)               │
│  - Output: Vec<WindowAction> (MoveResize, Cloak, Uncloak, ...) │
├────────────────────────────────────────────────────────────────┤
│ Layer 2: Safe Platform Facade (`wm-daemon/src/platform/`)      │
│  - Newtypes: WindowHandle(isize), MonitorHandle(isize)         │
│  - Safe methods: .rect(), .extended_frame_bounds(), .cloak()   │
│  - RAII guards: WinEventHookGuard, KeyboardHookGuard, DwpBatch │
│  - Translates Win32 HRESULT / GetLastError -> PlatformError    │
├────────────────────────────────────────────────────────────────┤
│ Layer 3: Raw Win32 FFI (`unsafe` blocks inside `platform/`)    │
│  - `EnumWindows`, `DeferWindowPos`, `DwmSetWindowAttribute`    │
│  - Extern callbacks (`extern "system"`) that ONLY send events  │
└────────────────────────────────────────────────────────────────┘
```

### Why this prevents spaghetti
1. **Unit-testable tiling:** You can test BSP splits, monitor hotplugs, workspace switches, and window rules in `cargo test` with fake `WindowId`s and `Rect`s — no real windows needed.
2. **Diff-based reconciliation:** `wm-core` computes the desired geometry for all windows on a workspace, and `platform/` applies them in a single `BeginDeferWindowPos` / `EndDeferWindowPos` batch.
3. **Localized `unsafe`:** Every `unsafe` block lives inside `wm-daemon/src/platform/` with a `// SAFETY:` comment explaining invariants.

---

## 2. Threading Topology (Critical!)

Win32 has **thread affinity** rules that will silently break your WM if ignored:
- `SetWinEventHook` (`WINEVENT_OUTOFCONTEXT`) callbacks are only delivered if the **installing thread** runs a Win32 message loop (`GetMessageW`).
- `SetWindowsHookExW(WH_KEYBOARD_LL)` callbacks are also delivered on the **installing thread's message loop**, and **Windows silently removes the hook** if your callback blocks for > ~300 ms (`LowLevelHooksTimeout`).
- Doing IPC, file I/O, or spawning Python inside either hook thread will freeze keyboard input across the entire OS.

Use a **dedicated, message-passing thread topology**:

```text
[Thread A: Keyboard Hook Thread]   (High priority, own GetMessageW loop)
   └─ WH_KEYBOARD_LL callback -> non-blocking lookup in ArcSwap<Keymap>
      -> sends WmCommand via crossbeam_channel::Sender (try_send)

[Thread B: WinEvent Loop Thread]   (Own GetMessageW loop)
   └─ SetWinEventHook callback -> filters OBJID_WINDOW/CHILDID_SELF
      -> sends RawWinEvent via crossbeam_channel::Sender

[Thread C: Main WM State Thread]   (Single owner of WmState — NO Mutex soup!)
   └─ select! / recv loop over:
      - RawWinEvent (from Thread B)
      - WmCommand   (from Thread A & IPC)
      - ConfigReloaded (from Config Compiler thread)
   └─ Mutates WmState -> executes batched DeferWindowPos / DWM calls
   └─ Broadcasts StateEvent to IPC subscribers & Animation thread

[Thread D: IPC / Tokio Runtime]    (Async Named Pipe server)
   └─ Accepts wm-cli & noctalia-win connections
   └─ Forwards commands to Thread C; streams JSON events out

[Thread E: Animation / Overlay]    (Optional Phase 5, synced to DwmFlush)
   └─ Receives target rects -> interpolates -> updates border overlay / positions
```

> **Golden Rule:** `WmState` is owned by **one thread (Thread C)**. Never wrap the entire window tree in `Arc<Mutex<WmState>>` shared across callbacks — that guarantees deadlocks when Win32 sends synchronous messages back to your process.

---

## 3. RAII Wrappers & Panic/Exit Safety

### Always wrap Win32 handles in `Drop` guards
If your daemon exits cleanly or panics, OS hooks and handles must be released:

```rust
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{HHOOK, UnhookWindowsHookEx};

pub struct WinEventHookGuard(pub HWINEVENTHOOK);

impl Drop for WinEventHookGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Handle was returned by SetWinEventHook on this thread.
            unsafe { let _ = UnhookWinEvent(self.0); }
        }
    }
}

pub struct WindowsHookGuard(pub HHOOK);

impl Drop for WindowsHookGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Handle was returned by SetWindowsHookExW.
            unsafe { let _ = UnhookWindowsHookEx(self.0); }
        }
    }
}
```

### Mandatory: Uncloak All Windows on Exit or Panic!
If `yuki-wm` cloaks windows on inactive workspaces and then crashes, **those windows remain invisible until the user reboots or manually uncloaks them**.

Protect against this from Day 1:
1. Keep a lightweight, lock-free or `Mutex<Vec<isize>>` registry of currently cloaked `HWND`s.
2. Install a `std::panic::set_hook` and a Ctrl-C / `SetConsoleCtrlHandler` / `WM_ENDSESSION` handler that iterates over every tracked `HWND` and calls `DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, FALSE)`.
3. Also provide a `wm-cli uncloak-all` (or startup recovery scan) that enumerates windows and uncloaks any stray managed windows.

---

## 4. Handling Stale `HWND`s and `E_ACCESSDENIED`

Because `WINEVENT_OUTOFCONTEXT` is asynchronous, a window can close **between** the moment Windows emits an event and the moment Thread C processes it.

Define a clean error enum in `platform/error.rs`:

```rust
#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("window handle is no longer valid")]
    InvalidWindow,
    #[error("access denied (UIPI / elevated window)")]
    AccessDenied,
    #[error("win32 error: {0}")]
    Win32(#[from] windows::core::Error),
}
```

- Check `IsWindow(hwnd)` before expensive queries, and treat `ERROR_INVALID_WINDOW_HANDLE` (`0x80070578`) as a normal "window closed" signal — **never panic**.
- Treat `E_ACCESSDENIED` (`0x80070005`) as a non-fatal warning (happens on Task Manager, elevated terminals, and protected system frames unless running elevated / `uiAccess`).

---

## 5. Passing State into `extern "system"` Callbacks

Win32 callbacks like `EnumWindowsProc` and `MonitorEnumProc` take an `LPARAM` user pointer. `SetWinEventHook` and `WH_KEYBOARD_LL` do **not** take a user pointer.

- **For `EnumWindows` / `EnumDisplayMonitors`:** Pass a `&mut Vec<...>` pointer via `LPARAM(&mut vec as *mut _ as isize)`. Always catch panics (`std::panic::catch_unwind`) or keep the callback infallible — **unwinding across an `extern "system"` FFI boundary is Undefined Behavior**.
- **For `SetWinEventHook` / `WH_KEYBOARD_LL`:** Store the `Sender` in a `std::sync::OnceLock<Sender<...>>` (or `thread_local!`) initialized right before installing the hook. Keep the callback < 20 lines: validate -> construct enum -> `try_send` -> return.
