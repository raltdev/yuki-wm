# Plan de Implementación: Tiling WM estilo Hyprland + Noctalia Shell para Windows (en Rust)

## 1. Visión General y Principios de Arquitectura

En Windows no es posible reemplazar el compositor gráfico del sistema (`dwm.exe`) como en Wayland con Hyprland. En su lugar, este proyecto implementa:

1. **Un demonio en espacio de usuario (`wm-daemon`)** escrito 100% en Rust que controla la geometría, visibilidad y estética de las ventanas mediante APIs oficiales de Win32 y DWM.
2. **Un shell gráfico estilo Noctalia (`noctalia-win`)** (barra superior, launcher, centro de control, OSD, notificaciones y paletas dinámicas derivadas del wallpaper) que se comunica con el demonio por IPC y oculta o sustituye a `explorer.exe`.
3. **Un sistema de configuración expresivo con costo cero en reposo (`Python → IR binario`)**: `config.py` actúa como un compilador *one-shot* que produce un archivo binario (`config.ir.bin`) consumido directamente por Rust.

### Estructura del Repositorio (Cargo Workspace)

```text
yuki-wm/
├── Cargo.toml               # Configuración del Cargo Workspace
├── IMPLEMENTATION_PLAN.md   # Este documento
├── crates/
│   ├── wm-config/           # Esquema del IR, lector de cabecera binaria MWIR, evaluador AST y ArcSwap
│   ├── wm-ipc/              # Protocolo JSON y cliente/servidor sobre Windows Named Pipes
│   ├── wm-core/             # Lógica pura: árbol BSP/Dwindle, workspaces y reglas (testeable sin Win32)
│   ├── wm-daemon/           # Hooks Win32, DWM, atajos globales, motor de animaciones y recarga de config
│   ├── wm-cli/              # Binario CLI estilo hyprctl (comandos, inspección y `wm-cli reload`)
│   └── noctalia-win/        # Shell gráfico (barra, launcher, notificaciones, OSD, control center, temas)
└── sdk/
    └── python/
        └── mi_wm/           # DSL en Python + compilador one-shot hacia config.ir.bin
```

### Decisiones de Diseño Clave

* **Core 100% en Rust:**
  * Las ventanas cambian de estado continuamente (*tiled* ↔ *floating* ↔ *fullscreen* ↔ *minimized*). Modelarlo con `enum` algebraicos y composición evita inconsistencias de estado imposibles de prevenir con herencia clásica.
  * El árbol BSP/Dwindle usa un **Arena Allocator** (`slotmap`) con `NodeId` ligeros (`Copy`) en lugar de punteros padre-hijo, eliminando ciclos de memoria y fricción con el *borrow checker*.
* **Frontera híbrida opcional solo por proceso (IPC):**
  * Si en la Fase 6 el desarrollo de widgets WinRT/blur nativo en Rust frena demasiado el avance, `noctalia-win` puede implementarse en **C# (WinUI 3 o Avalonia)** como proceso independiente conectado al Named Pipe de `wm-daemon`.
* **Regla estricta del *Hot Path*:**
  * Nunca ejecutar Python ni IPC bloqueante dentro del hook `WH_KEYBOARD_LL` (Windows desengancha hooks lentos tras ~300 ms), ni dentro del bucle de animaciones (`DwmFlush`), ni en el filtrado base de eventos Win32.

---

## 2. Hoja de Ruta Paso a Paso

### Fase 1: Frontera FFI segura y estado de ventanas Win32
* **Crates:** `wm-core`, `wm-daemon`
* **Foco en Rust:** Cargo Workspaces, aislamiento de `unsafe`, *lifetimes* y patrón RAII (`Drop`).

1. Configurar el workspace con el crate oficial `windows` (`windows-rs`), activando únicamente las *feature flags* necesarias en `Cargo.toml`.
2. Aislar todo código `unsafe` en un módulo `platform/` exponiendo wrappers seguros sobre `HWND`, `HMONITOR` y `HWINEVENTHOOK`.
3. Implementar el trait `Drop` en los wrappers de hooks y handles para asegurar la ejecución de `UnhookWinEvent` y `CloseHandle` al salir o en caso de `panic!`.
4. Enumerar monitores y su área de trabajo (`RECT`) mediante `EnumDisplayMonitors`.
5. Enumerar ventanas abiertas mediante `EnumWindows` aplicando filtrado estricto de ventanas fantasma de Windows:
   * Verificar `IsWindowVisible`.
   * Descartar estilos auxiliares (`WS_EX_TOOLWINDOW`, tooltips, overlays del sistema).
   * Consultar `DWMWA_CLOAKED` con `DwmGetWindowAttribute` para ignorar apps UWP suspendidas en segundo plano.

---

### Fase 2: Motor de eventos y Message Loop de Windows
* **Crates:** `wm-daemon`
* **Foco en Rust:** Concurrencia, canales MPSC (`crossbeam_channel` o `tokio::sync::mpsc`), `Send`/`Sync`.

1. Crear un hilo dedicado al *Message Loop* de Win32 (`GetMessageW` / `DispatchMessageW`).
2. Registrar `SetWinEventHook` con `WINEVENT_OUTOFCONTEXT` (no inyecta DLLs en procesos de terceros, evitando bloqueos de antivirus o sistemas anti-cheat) para escuchar:
   * `EVENT_OBJECT_CREATE`, `EVENT_OBJECT_DESTROY`, `EVENT_OBJECT_SHOW`
   * `EVENT_OBJECT_NAMECHANGE` (cambios de título)
   * `EVENT_SYSTEM_FOREGROUND` (cambio de foco)
   * `EVENT_SYSTEM_MOVESIZEEND`, `EVENT_SYSTEM_MINIMIZESTART`
3. Mantener el callback `extern "system"` mínimo y sin bloqueos: convertir los eventos crudos en un `enum` tipado de Rust y empujarlos por un canal hacia el hilo principal de estado del WM.

---

### Fase 3: Algoritmo de Tiling (BSP/Dwindle) y Workspaces con Cloaking
* **Crates:** `wm-core`, `wm-daemon`
* **Foco en Rust:** `enum` algebraicos, Arena allocation (`slotmap`) y pruebas unitarias puras.

1. Implementar el árbol BSP/Dwindle dentro de `wm-core` (sin dependencias de Win32 para permitir tests unitarios rápidos):
   * Almacenar los nodos en un `SlotMap<NodeId, LayoutNode>`.
   * Cada `LayoutNode::Split` guarda `direction` (horizontal/vertical), `ratio: f32`, `first: NodeId` y `second: NodeId`.
   * Cada `LayoutNode::Leaf` guarda un `WindowId` y referencia a su padre mediante `Option<NodeId>`.
2. Implementar inserción, eliminación con reequilibrio, intercambio de nodos y ajuste de ratios.
3. Aplicar la geometría calculada en lote desde `wm-daemon` mediante `BeginDeferWindowPos`, `DeferWindowPos` y `EndDeferWindowPos` para evitar parpadeos.
4. Implementar workspaces instantáneos propios ocultando las ventanas inactivas con `DwmSetWindowAttribute` + `DWMWA_CLOAK` (oculta la ventana en la composición sin destruir su estado ni hacerla parpadear en la barra de tareas, evitando las APIs COM inestables de escritorios virtuales nativos).

---

### Fase 4: Atajos globales e IPC nativo
* **Crates:** `wm-ipc`, `wm-daemon`, `wm-cli`
* **Foco en Rust:** `serde`, traits, programación asíncrona y Named Pipes.

1. **Keybinds globales:**
   * Usar `RegisterHotKey` para combinaciones simples o implementar un hook `SetWindowsHookExW` (`WH_KEYBOARD_LL`) en un hilo dedicado de alta prioridad para interceptar la tecla `Win` (`VK_LWIN`) sin disparar el Menú Inicio.
   * Consultar los atajos directamente en un `HashMap` en memoria dentro de Rust (nunca esperar procesos externos dentro del callback).
2. **Servidor IPC:**
   * Exponer un bus sobre **Windows Named Pipes** (`\\.\pipe\mi-wm-ipc`) con soporte para comandos (*request/response*) y suscripción de eventos en tiempo real (*pub/sub* JSON: cambio de workspace, ventana enfocada, layout, recarga de config).
3. **Cliente CLI (`wm-cli`):**
   * Construir un binario ligero estilo `hyprctl` para enviar comandos (`focus`, `move`, `query`, `reload`) y depurar el árbol de ventanas desde terminal.

---

### Fase 4.5: Pipeline `Python → IR binario` y recarga atómica de configuración
* **Crates / Módulos:** `wm-config`, `wm-daemon`, `wm-ipc`, `sdk/python/mi_wm`
* **Foco en Rust:** `CommandExt::creation_flags`, AST con `enum`, serialización binaria (`rmp-serde`), SHA-256 (`sha2`) y `ArcSwap`.

El objetivo es mantener la expresividad de `config.py` sin dejar un intérprete de Python consumiendo RAM en segundo plano (**0 MB en reposo** y ~50–100 ms por recarga).

#### Formato del archivo compilado (`%APPDATA%\mi-wm\config.ir.bin`)

| Offset | Tamaño | Campo | Propósito |
| :--- | :--- | :--- | :--- |
| `0..4` | 4 bytes | **Magic bytes (`MWIR`)** | Verifica que el archivo es un IR válido del WM. |
| `4..6` | 2 bytes | **Schema version (`u16` LE)** | Detecta binarios de versiones antiguas y fuerza recompilación automática. |
| `6..38` | 32 bytes | **Source SHA-256** | Hash de `config.py` para omitir Python en arranques en frío sin cambios. |
| `38..N` | Variable | **Payload MessagePack** | Gaps, tema, atajos con `VirtualKey` pre-resuelto y reglas compiladas como AST. |

#### Tareas de implementación

1. **Definir el esquema IR y evaluador AST en `wm-config`:**
   * Guardar teclas ya resueltas como `(modifiers: u32, vk: u16)` y colores ya convertidos a `COLORREF` (`0x00BBGGRR`) para DWM + `RGBA` para el shell.
   * Modelar `RuleExpr` (`ExeEquals`, `ClassEquals`, `TitleContains`, `IsDialog`, `And`, `Or`, `Not`) y `Action` (`ReloadConfig`, `FocusWorkspace`, `MoveToWorkspace`, `SetFloating`, `Spawn`) con `#[derive(Deserialize)]`.
2. **Lector de cabecera y caché de arranque en frío:**
   * Validar longitud mínima (38 bytes), magic `b"MWIR"`, versión de esquema y deserializar `&bytes[38..]` con `rmp_serde::from_slice`.
   * Al iniciar `wm-daemon`, comparar el SHA-256 de la cabecera contra `config.py`: si coincide, cargar el IR en ~1–2 ms sin invocar Python.
3. **Construir `sdk/python/mi_wm` con escritura atómica:**
   * Exponer la DSL (`WM`, `When`, `Action`) con sobrecarga de operadores (`&`, `|`, `~`) para construir el AST compatible con el formato *externally tagged* de `serde`.
   * Validar teclas, colores y rangos antes de exportar, devolver errores claros por `stderr` y escribir atómicamente en `config.ir.bin.tmp` seguido de `os.replace(tmp, target)`.
   * Usar `msgpack` o un codificador MessagePack puro en Python (~50 líneas) para eliminar dependencias de entornos virtuales.
4. **Bind de recarga silenciosa y segura (`Win + Shift + R`):**
   * Reservar `Win + Shift + R` como atajo de emergencia con *fallback* en `wm-daemon` (y comando `wm-cli reload`).
   * Al dispararse, lanzar la compilación en un hilo secundario ejecutando `python config.py --compile --out <ruta>` con `creation_flags(0x08000000)` (`CREATE_NO_WINDOW`) y un *timeout* defensivo (ej. 5 segundos).
   * Forzar siempre la recompilación al invocar el bind manual para recoger cambios en módulos importados por `config.py`.
5. **Intercambio atómico, *rollback* y notificación:**
   * Mantener la configuración activa en `Arc<ArcSwap<CompiledConfig>>`.
   * Si Python devuelve `exit_code != 0` o el IR falla la validación, conservar la configuración previa y enviar `ConfigError { stderr }` por Named Pipe para mostrar el *traceback* en `noctalia-win`.
   * Si es válida, aplicar `config.store(Arc::new(new_cfg))`, refrescar atajos/gaps/bordes y emitir `ConfigReloaded` hacia el shell.

#### Contrato de referencia (Rust ↔ Python)

```rust
pub const MAGIC: &[u8; 4] = b"MWIR";
pub const SCHEMA_VERSION: u16 = 1;

#[derive(Debug, Deserialize)]
pub struct CompiledConfig {
    pub gaps_inner: i32,
    pub gaps_outer: i32,
    pub border_active_colorref: u32,
    pub binds: Vec<KeyBind>,
    pub rules: Vec<WindowRule>,
}

#[derive(Debug, Deserialize)]
pub enum RuleExpr {
    ExeEquals(String),
    TitleContains(String),
    IsDialog,
    And(Box<RuleExpr>, Box<RuleExpr>),
    Or(Box<RuleExpr>, Box<RuleExpr>),
    Not(Box<RuleExpr>),
}
```

```python
from mi_wm import WM, When, Action

wm = WM()
wm.gaps(inner=10, outer=16)

for i in range(1, 10):
    wm.bind(f"Win+{i}", Action.focus_workspace(i))
    wm.bind(f"Win+Shift+{i}", Action.move_to_workspace(i))

wm.bind("Win+Shift+R", Action.reload_config())

wm.rule(
    when=When.exe("Discord.exe") & ~When.title_contains("Popout"),
    then=Action.move_to_workspace(4),
)

if __name__ == "__main__":
    wm.compile()
```

---

### Fase 5: Estética estilo Hyprland (bordes, blur y animaciones)
* **Crates:** `wm-daemon`
* **Foco en Rust:** Geometría 2D, curvas cúbicas de Bézier y ventanas overlay por GPU.

1. Aplicar atributos DWM nativos con `DwmSetWindowAttribute`:
   * Esquinas redondeadas (`DWMWA_WINDOW_CORNER_PREFERENCE`).
   * Desactivar animaciones lentas nativas de Windows (`DWMWA_TRANSITIONS_FORCEDISABLED`).
   * Color de borde nativo de 1px en Windows 11 (`DWMWA_BORDER_COLOR`).
2. **Bordes con gradiente y *glow*:** Crear una ventana auxiliar transparente y *click-through* (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`) sincronizada con el `RECT` de la ventana enfocada para dibujar bordes personalizados.
3. **Animaciones fluidas:** Interpolar coordenadas durante 150–250 ms con una curva cúbica de Bézier sincronizada al refresco del monitor vía `DwmFlush`. Priorizar animación de posición (y tamaño final inmediato en apps Electron/WinUI si presentan lag al redimensionar en vivo).

---

### Fase 6: Shell gráfico estilo Noctalia (`noctalia-win`)
* **Crates:** `noctalia-win`, `wm-ipc`
* **Foco en Rust:** Renderizado GPU, arquitectura reactiva e integración WinRT/COM.

1. **Stack UI:** Elegir entre **iced** (arquitectura Elm sobre `wgpu`), **GPUI** o **Slint** en Rust — o bien **C# (WinUI 3 / Avalonia)** conectado al Named Pipe si se prioriza integración nativa inmediata con WinRT y Mica/Acrylic.
2. **Transparencia y reserva de pantalla:**
   * Aplicar `DWMWA_SYSTEMBACKDROP_TYPE` sobre ventanas sin bordes (`WS_POPUP`) para efecto vidrio/acrylic.
   * Registrar la barra superior con `SHAppBarMessage` (`ABM_NEW`, `ABM_SETPOS`) o descontar su altura directamente en `wm-daemon` vía IPC.
3. **Módulos del sistema (equivalentes a Wayland/D-Bus):**
   * **Audio y OSD:** Core Audio API / WASAPI (`IMMDeviceEnumerator`, `IAudioEndpointVolume`).
   * **Controles multimedia:** WinRT `GlobalSystemMediaTransportControlsSessionManager`.
   * **Notificaciones:** WinRT `UserNotificationListener` para capturar notificaciones del sistema y renderizar *toasts* e historial propios.
   * **Launcher y Centro de Control:** Ventanas flotantes invocadas por atajo desde `wm-daemon` vía IPC.
   * **Paleta dinámica desde wallpaper:** Leer el fondo actual (`SPI_GETDESKWALLPAPER`), extraer colores dominantes (cuantización / Material You en Rust) y propagar el tema tanto al shell como a los bordes de `wm-daemon`.

---

### Fase 7: Integración con el arranque y reemplazo seguro de `explorer.exe`
* **Foco:** Seguridad de Windows (UIPI), privilegios y recuperación ante fallos.

1. **Modo convivencia (primero):** Correr `wm-daemon` + `noctalia-win` junto a `explorer.exe` ocultando únicamente la barra de tareas nativa (`Shell_TrayWnd` y `Shell_SecondaryTrayWnd`).
2. **Ventanas con privilegios elevados (UIPI):** Para mover terminales o herramientas ejecutadas como Administrador, iniciar `wm-daemon` mediante una Tarea Programada con privilegios máximos o firmarlo localmente con `uiAccess="true"` en su manifiesto.
3. **Reemplazo del Shell por usuario (cuando sea estable):**
   * Configurar el valor `Shell` bajo `HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon` apuntando a un lanzador que inicie `wm-daemon.exe` y `noctalia-win.exe`.
   * Si se requiere bandeja del sistema (*System Tray*) sin `explorer.exe`, implementar una ventana oculta con clase `Shell_TrayWnd` para procesar mensajes `WM_COPYDATA` de `Shell_NotifyIconW`.
4. **Red de seguridad:** Mantener un atajo de emergencia para lanzar `explorer.exe` o una terminal, teniendo siempre presente que `Ctrl + Shift + Esc` abre el Administrador de Tareas desde Winlogon incluso si el shell falla.

---

## 3. Internos de Windows: Componentes a Estudiar (y Qué NO Modificar)

> **Regla crítica:** Nunca parches ni reemplaces binarios en `C:\Windows\System32\`. Están protegidos por Windows Resource Protection (WRP), se sobrescriben con Windows Update y pueden disparar falsos positivos en sistemas anti-cheat. Toda la integración debe ocurrir mediante **Registro**, **APIs Win32/DWM/WinRT** y **Hooks en espacio de usuario**.

| Componente / Ruta | Rol en Windows | ¿Modificar? | Qué estudiar de él |
| :--- | :--- | :--- | :--- |
| `winlogon.exe` y `userinit.exe` | Inicio de sesión interactivo, escritorio seguro (UAC/Lock Screen) y arranque del shell. | **No** (solo flujo) | `winlogon` invoca `userinit`, que lee la clave `Shell` del Registro para arrancar la interfaz del usuario. |
| `HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon` | Clave de registro por usuario (`Shell` `REG_SZ`). | **Sí** (Fase 7) | Permite reemplazar `explorer.exe` únicamente para tu cuenta sin afectar al resto del sistema. |
| `dwm.exe` y `dwmapi.dll` | Compositor gráfico (DirectComposition), ejecutado como proceso protegido (PPL). | **No** (consumir API) | Cómo interactúan `DwmSetWindowAttribute`, `DWMWA_CLOAK`, `DWMWA_SYSTEMBACKDROP_TYPE` y `DwmFlush`. |
| `user32.dll` y `win32kfull.sys` | Subsistemas de ventanas, entrada y colas de mensajes (modo usuario y kernel). | **No** (consumir API) | Afinidad de hilo de `HWND`, estilos `WS_*`/`WS_EX_*`, `DeferWindowPos` y colas de mensajes Win32. |
| `explorer.exe` y `Shell_TrayWnd` | Shell clásico (barra de tareas, escritorio, tray y explorador de archivos). | **Opcional** (ocultar/sustituir) | Clases `Shell_TrayWnd` / `Shell_SecondaryTrayWnd` y lanzamiento aislado del gestor de archivos con `explorer.exe /separate`. |
| `twinui.pcshell.dll` | Biblioteca COM para funciones modernas (Virtual Desktops, Action Center). | **No** (referencia) | Solo relevante si en el futuro se integra `IVirtualDesktopManagerInternal` en lugar de cloaking propio. |

---

## 4. Documentación y Código de Referencia

* **Arquitectura de Windows:** *Windows Internals, Part 1* (Pavel Yosifovich, Mark Russinovich) — capítulos de *System Architecture*, *Processes & Threads* y subsistema gráfico (`csrss` / `win32k`).
* **Documentación oficial:**
  * Microsoft Learn: *Win32 Windowing*, *Desktop Window Manager (DWM)*, *Application Desktop Toolbars (AppBars)*, *Core Audio (WASAPI)* y *WinRT Notifications/Media*.
  * Docs de `windows-rs`: `https://microsoft.github.io/windows-docs-rs` (para consultar firmas exactas y *feature flags*).
* **Proyectos de referencia:**
  * **Komorebi** (`LGUG2Z/komorebi`) y **GlazeWM** (`glzr-io/glazewm`): patrones en Rust para manejar DPI mixto, ventanas fantasma UWP y recuperación tras suspensión.
  * **Zebar** / **YASB**: consulta de métricas del sistema en Windows para barras externas.
  * **Noctalia (`ARCHITECTURE.md`)**: organización modular del shell, IPC y sincronización de temas.

---

## 5. Checklist de Progreso del Repositorio

- [ ] **Setup:** Inicializar Cargo Workspace (`wm-config`, `wm-ipc`, `wm-core`, `wm-daemon`, `wm-cli`, `noctalia-win`) y carpeta `sdk/python/mi_wm`.
- [ ] **Fase 1:** Wrappers RAII de Win32 + enumeración limpia de monitores y ventanas reales.
- [ ] **Fase 2:** Hilo de Message Loop + `SetWinEventHook` enviando eventos tipados por canal MPSC.
- [ ] **Fase 3:** Árbol BSP/Dwindle con `slotmap` + tests unitarios + `DeferWindowPos` + workspaces vía `DWMWA_CLOAK`.
- [ ] **Fase 4:** Hook de teclado `WH_KEYBOARD_LL` + servidor Named Pipes + `wm-cli`.
- [ ] **Fase 4.5:** Esquema IR binario (`MWIR` + MessagePack) + SDK `mi_wm` + recarga atómica (`Win+Shift+R`) con `CREATE_NO_WINDOW`, `ArcSwap` y *rollback*.
- [ ] **Fase 5:** Esquinas redondeadas, overlay de bordes personalizados y animaciones Bézier sincronizadas con `DwmFlush`.
- [ ] **Fase 6:** Shell `noctalia-win` (barra AppBar, blur, launcher, WASAPI OSD, media WinRT, notificaciones y paleta dinámica desde wallpaper).
- [ ] **Fase 7:** Manejo de UIPI + sustitución segura de `explorer.exe` en `HKCU\...\Winlogon` + atajo de recuperación.
