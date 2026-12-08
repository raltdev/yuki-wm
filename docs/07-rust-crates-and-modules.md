# Rust Crates vs. Modules — Quick Reference

A quick cheat sheet for organizing code in `yuki-wm` and importing code into `main.rs`.

## Crate vs. Module

- **Crate**: A separate Cargo package/compilation unit with its own `Cargo.toml` and root file (`src/lib.rs` for a library crate, `src/main.rs` for a binary crate). Imported in another crate via `Cargo.toml` + `use crate_name::...;`.
- **Module**: A file or folder inside an *existing* crate's `src/` directory. Declared in the crate root with `mod name;` and referenced via `name::...` or `crate::name::...`.

---

## Option 1: Create a Separate Library Crate

Use this when you want a reusable, independently compiled package (for example, `window`, `wm-core`, or `wm-config`).

### 1. Create the library crate

```powershell
cargo new --lib window
```

This generates:

```text
window/
├── Cargo.toml
└── src/
    └── lib.rs
```

### 2. Put your public API in `window/src/lib.rs`

Mark any structs, functions, or submodules you want callers to access as `pub`:

```rust
#[derive(Default)]
pub struct App {
    // ...
}

pub fn new_window() -> App {
    App::default()
}
```

### 3. Add its dependencies in `window/Cargo.toml`

```toml
[package]
name = "window"
version = "0.1.0"
edition = "2024"

[dependencies]
winit = "0.30.13"
```

### 4. Add it as a local `path` dependency in your binary's `Cargo.toml`

In `yuki_daemon/Cargo.toml`:

```toml
[dependencies]
window = { path = "../window" }
```

> **Tip (Cargo Workspace):** If you have multiple crates in the repo, create a root `Cargo.toml` so they share one `Cargo.lock` and `target/` directory:
>
> ```toml
> [workspace]
> resolver = "3"
> members = ["src/yuki_daemon", "src/window"]
> ```

### 5. Import it in `src/main.rs`

Use `use` (do **not** write `mod window;` for an external crate):

```rust
use window::new_window;
use winit::event_loop::{ControlFlow, EventLoop};

fn main() {
    let event_loop = EventLoop::new().unwrap();
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = new_window();
    event_loop.run_app(&mut app).unwrap();
}
```

---

## Option 2: Keep It as a Module Inside the Same Crate

Use this when the code only belongs to `yuki_daemon` and does not need its own `Cargo.toml`.

### Style A — Single file (modern Rust convention)

Put the code in `src/window.rs`, then in `src/main.rs`:

```rust
mod window;

fn main() {
    let mut app = window::new_window();
}
```

### Style B — Folder module with submodules

If you have a folder like `src/window/`:

```text
src/
├── main.rs
└── window/
    ├── mod.rs
    └── app.rs
```

1. **Every submodule file must be declared with `mod`** in `src/window/mod.rs` — otherwise Rust will not compile it:
   ```rust
   mod app;

   pub use app::{App, new_window};
   ```
2. Declare the module once in `src/main.rs`:
   ```rust
   mod window;

   fn main() {
       let mut app = window::new_window();
   }
   ```

> **Common gotcha:** Writing `pub use crate::window::App;` in `src/window/mod.rs` without `mod <filename>;` fails because Rust never loads `<filename>.rs` into the module tree.

---

## Quick Decision Guide

| Goal | Use | How `main.rs` imports it |
| :--- | :--- | :--- |
| Share code across multiple binaries / enforce strict boundaries (e.g. `wm-core` without `windows`) | **Library crate** (`cargo new --lib`) + `path = "..."` in `Cargo.toml` | `use my_crate::...;` |
| Split files inside one binary (`yuki_daemon`) | **Module** (`src/foo.rs` or `src/foo/mod.rs`) | `mod foo;` + `foo::...` |
