# 03 — Win32 Message Loop, `SetWinEventHook` & Global Keybinds

> **Covers:** Phase 2 (Event Engine) and Phase 4 (Global Keybinds).
> **Required `windows` features:** `Win32_Foundation`, `Win32_UI_WindowsAndMessaging`, `Win32_UI_Accessibility`, `Win32_UI_Input_KeyboardAndMouse`.

---

## 1. The Win32 Message Loop

Both `SetWinEventHook(WINEVENT_OUTOFCONTEXT)` and `SetWindowsHookExW(WH_KEYBOARD_LL)` require the **installing thread** to continuously pump a Win32 message queue. Without this loop, your callbacks will **never fire**.

### Core APIs
- **`GetMessageW(&mut msg, HWND::default(), 0, 0)`**
  - Blocks until a message arrives. Returns `0` on `WM_QUIT`, `-1` on error.
- **`TranslateMessage(&msg)`** / **`DispatchMessageW(&msg)`**
  - Dispatches messages to window procedures and hook callbacks.
- **`PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0))`**
  - Cleanly shuts down a message loop thread from another thread! (Store the OS thread ID via `GetCurrentThreadId()` when starting the thread.)

```rust
let mut msg = MSG::default();
unsafe {
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}
```

---

## 2. Window Lifecycle Events (`SetWinEventHook`)

### Why `WINEVENT_OUTOFCONTEXT`?
- **`WINEVENT_OUTOFCONTEXT`** runs your callback inside `wm-daemon`'s own process (no DLL injection into other apps -> zero antivirus/anti-cheat flags, works across 32-bit and 64-bit apps).
- Combine with **`WINEVENT_SKIPOWNPROCESS`** so `wm-daemon` ignores events from its own overlay/helper windows.
- `hmodWinEventProc` **must be `None` / `NULL`** when using `WINEVENT_OUTOFCONTEXT`.

### Signature
```rust
unsafe {
    SetWinEventHook(
        event_min,
        event_max,
        None,
        Some(win_event_proc),
        0, // all processes
        0, // all threads
        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
    )
}
```

### Events to Subscribe To
Register narrow ranges (or one hook per logical range) rather than `EVENT_MIN..=EVENT_MAX` to avoid flooding your callback with thousands of accessibility/cursor events per second:

| Constant | Value | Meaning for `yuki-wm` |
| :--- | :--- | :--- |
| `EVENT_OBJECT_CREATE` | `0x8000` | New window created (often still invisible — wait for `SHOW` too). |
| `EVENT_OBJECT_DESTROY` | `0x8001` | Window destroyed -> remove from BSP tree & reflow. |
| `EVENT_OBJECT_SHOW` | `0x8002` | Window became visible -> run `is_manageable_window` & insert into tree. |
| `EVENT_OBJECT_HIDE` | `0x8003` | Window hidden by app -> untile (ignore if cloaked by us!). |
| `EVENT_OBJECT_NAMECHANGE` | `0x800C` | Window title changed -> re-evaluate title-based rules & update bar via IPC. |
| `EVENT_OBJECT_CLOAKED` | `0x8017` | Window was cloaked (by UWP/OS/us). |
| `EVENT_OBJECT_UNCLOAKED` | `0x8018` | Window was uncloaked (e.g., UWP app woken up!). |
| `EVENT_SYSTEM_FOREGROUND` | `0x0003` | Active focused window changed -> sync focus border & workspace focus. |
| `EVENT_SYSTEM_MOVESIZESTART` | `0x000A` | User started dragging/resizing a window with mouse. |
| `EVENT_SYSTEM_MOVESIZEEND` | `0x000B` | User finished dragging/resizing -> swap tiles, update split ratio, or snap back. |
| `EVENT_SYSTEM_MINIMIZESTART` | `0x0016` | Window minimized -> remove from active tile layout. |
| `EVENT_SYSTEM_MINIMIZEEND` | `0x0017` | Window restored from minimized -> re-insert into active workspace. |

### Critical Callback Filter (Prevent Event Storms!)
Windows fires `EVENT_OBJECT_*` for **every child button, scrollbar, caret, and text run** inside every app. Always filter at the top of `win_event_proc`:

```rust
extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    // 1. Ignore child UI controls (scrollbars, buttons, carets)
    if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
        return;
    }
    // 2. Ignore null handles
    if hwnd.is_invalid() {
        return;
    }
    // 3. Non-blocking send to Main WM State Thread
    if let Some(tx) = EVENT_TX.get() {
        let _ = tx.try_send(RawWinEvent { event, hwnd: hwnd.0 as isize });
    }
}
```

---

## 3. Global Keybinds: `RegisterHotKey` vs `WH_KEYBOARD_LL`

| Feature | `RegisterHotKey` | `SetWindowsHookExW(WH_KEYBOARD_LL)` |
| :--- | :--- | :--- |
| **Ease of use** | Very simple (`WM_HOTKEY` message) | Moderate (manual modifier state tracking) |
| **Intercept `Win + 1..9`, `Win + L`, `Win + Tab`** | **No** (Explorer reserves many `Win+*` combos) | **Yes** (except `Ctrl+Alt+Del` & `Win+L` lock screen) |
| **Suppress Start Menu on `Win` release** | No | **Yes** |
| **Timeout danger** | None | **300 ms hard limit** (`LowLevelHooksTimeout`) |
| **Works over elevated windows?** | Only if same/higher integrity | Only if same/higher integrity (UIPI) |

**Recommendation for `yuki-wm`:**
- Start with `RegisterHotKey` if you want a 10-minute prototype, OR go straight to **`WH_KEYBOARD_LL`** on its own dedicated thread (Thread A) since `yuki-wm` uses `Win + 1..9` and `Win + Shift + R` heavily.

### `WH_KEYBOARD_LL` Rules (Anti-Freeze Checklist)
1. **Dedicated high-priority thread** (`SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST)`).
2. **Zero blocking in the callback:**
   - Read `KBDLLHOOKSTRUCT` from `lparam`.
   - Ignore injected keys (`(kbd.flags.0 & LLKHF_INJECTED.0) != 0`) so your own `SendInput` calls don't trigger infinite recursion!
   - Maintain a tiny bitmask of held modifiers (`Win`, `Shift`, `Ctrl`, `Alt`) right in the hook thread.
   - Look up `(modifiers, kbd.vkCode)` in an `ArcSwap<HashMap<(u32, u16), Action>>` (lock-free, ~10 nanoseconds!).
   - If matched: `try_send(action)` to Thread C and **return `LRESULT(1)`** to swallow the keystroke!
   - If not matched: **return `CallNextHookEx(None, code, wparam, lparam)`**.
3. **Suppressing the Start Menu when using `Win` as your mod key:**
   - When `Win + <key>` matches a bind, Windows may still open the Start Menu when `VK_LWIN` is released because Explorer saw `VK_LWIN` down + up with no other key reaching it.
   - **Standard Win32 trick:** Before swallowing a `Win + <key>` bind, inject a harmless dummy key (e.g., `VK_F24` or `0xFF` unassigned key) via `SendInput` (marked `KEYEVENTF_KEYUP`), which cancels Explorer's Start Menu trigger without affecting any app.
4. **Always check `nCode >= 0`:** Per Microsoft docs, if `code < 0`, you **must** immediately return `CallNextHookEx`.
