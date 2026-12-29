# Left-Edge Vertical Dock (`Edge::Left`) with macOS-Style Auto-Hide

## Intent & Why
Install **Smooth** on the user's Windows 11 machine as a replacement for the Windows taskbar, modified so the bar lives vertically on the **left edge** of the screen (`Edge::Left`) and **auto-hides like the macOS Dock** (`Hide::Always`), revealing smoothly when the cursor touches the left edge.

The user wants the vertical layout to read top-to-bottom as:
1. **Start** button at the top,
2. **App icons** in the middle,
3. **Compact Pill** (music / timer / notifications / volume / home) in between or below apps,
4. **Clock numbers & Status** at the bottom.

## Goals
- Add first-class `Edge::Left` support to `smooth_core::config::Edge` alongside `Bottom` and `Top` (serialized as `"left"` in `config.toml`, selectable in Settings and Welcome).
- Render all bar islands cleanly in a vertical column (~50 DIP wide) along the left screen edge, centered vertically on the monitor.
- Order the vertical bar so **Start** is at the very top of `Island::Apps`, app icons flow downward beneath it, and `Island::Status` (with stacked two-line clock `HH` / `MM` + compact status icons) sits at the bottom.
- Preserve Smooth's signature feel on the left edge:
  - Auto-hide (`Hide::Always`, `Hide::Covered`, `Hide::Never`) sliding in/out along the X axis from the left edge, with edge touch detection along `x <= threshold` and a 2px left-edge hit-test trigger strip.
  - Vertical icon magnification (`Lens`) along the Y axis, vertical `emerge` wave, horizontal `lift` toward the right, horizontal `hop`/`dip` animations, and vertical drag-reordering for apps and islands.
  - All popovers, floating panels, window previews, tooltips, and context menus open **to the right** of the bar, clamped inside the monitor.
  - `Island::Pill` stays compact (~50 px wide) in the vertical column when idle/media/timer, and expands horizontally to the right (or shows a horizontal card from the left edge) when showing wide transient content (toasts, volume slider, login codes, screenshot previews) so text remains readable.
  - When `Hide::Never` + `reserve_space = true`, `Strip` reserves an `ABE_LEFT` AppBar strip on the left edge.
- Build a release binary (`cargo build --release`), verify with unit tests (`cargo test`), test safely with `--try`, and install it on this Windows machine (`smooth.exe --install`) with initial configuration set to `edge = "left"`, `hide = "always"`, and vertical-friendly island order (`[apps, pill, status]`).

## Non-Goals
- Right-edge (`Edge::Right`) support (can follow the same pattern later, out of scope here).
- Redesigning internal panel layouts (Start menu, Home panel, Quick Settings, Settings) — they keep their existing dimensions and simply open to the right of the left bar.
- Changing Windows 11 taskbar restoration or guard-process mechanics.

## Anti-Goals
- Never break `Edge::Bottom` or `Edge::Top` behavior or existing unit tests.
- Never clip clock digits, app icons, or toast notifications inside a narrow vertical column.
- Never leave the user without a working taskbar if anything fails (always test via `--try` first before replacing the taskbar).

## Constraints
- Rust workspace (`rustc 1.100`, `cargo`, Windows 11 x64, `windows = 0.62.2`).
- Native Windows Composition (`UI.Composition`) animations and hit-test regions (`win::region`).
- Existing `config.toml` at `%LOCALAPPDATA%\Smooth\config.toml` must remain backwards-compatible.

## Approaches Considered

### Approach 1: First-Class `Edge::Left` Across the Existing Bar Pipeline *(Selected)*
Extend `Edge` with `Left` and an `Edge::vertical(self) -> bool` helper, generalizing axis-dependent math across `smooth-core`, `smooth-compose`, `smooth-platform`, and `smooth-shell`:
- **Core & Shell Layout (`crates/core/src/layout.rs`, `crates/shell/src/layout.rs`)**: Generalize `row`/`grow` along the primary axis (`Y` when vertical, `X` when horizontal). `islands()` computes a vertical column of width `BAR_W` (~50–52 DIP) at `x = MARGIN`, centered vertically on `ctx.h`. `popover()`, `above()`, and `at()` place panels to the right of the bar (`x = MARGIN + bar_w + gap`, clamped to `ctx.w`), vertically aligned to `from.cy()` and clamped to `ctx.h`. For `Edge::Left`, panels open as floating panels beside the bar (not morphing vertically in-column) so Start/Home/Quick Settings keep their full width cleanly.
- **Vertical Island Rendering (`crates/shell/src/views/bar.rs`)**: Introduce vertical sizing & drawing paths when `st.cfg.bar.edge.vertical()`:
  - `Apps`: Start mark at top → app icons stacked vertically (`SLOT` height each) → active-window indicator pill vertical on the left edge of each slot (`x = 2..5`, centered on `r.cy()`) → overflow `+` button at bottom.
  - `Status`: Compact vertical stack inside `BAR_W`: optional weather icon+temp, quick-settings icons (network, volume, battery/mic/cam), and at the bottom a stacked clock (`HH` on top, `MM` below, plus short day/date) so digits are crisp and readable.
  - `Pill`: Compact vertical pill (`BAR_W × ~46–52`) for `Idle` (accent dot / Home icon), `Media` (album cover / app icon + mini indicator), `Timer` (progress ring + `MM:SS` compact), `Agents` (icon + badge). For transient wide states (`Toast`, `Volume`, `Code`, `Shot`, `Next`), render horizontally as today so text/slider/digits are fully legible, anchored at `x = MARGIN` extending rightward.
  - `Tray` & other optional widgets (`Memory`, `Cpu`, `Disk`, `Network`, `Ai`, `Github`, `ScreenTime`, `Wallpaper`): Compact vertical rings/icons fitting `BAR_W`.
- **Compositor & Animations (`crates/compose/src/parts.rs`, `crates/compose/src/play.rs`, `crates/shell/src/surface.rs`, `crates/shell/src/overlay.rs`)**:
  - `Lens::attach` accepts a `vertical: bool` parameter (using `Offset.Y + Size.Y / 2` when vertical).
  - `Carrier` enter/leave (`overlay::carry`) slides along X (`dx = -76.0 * scale`, `pull` along Y) for `Edge::Left`.
  - `Overlay::touched` blooms at `(0.0, y * scale)`. `Overlay::lift` shifts right (`+3.0 * scale` along X) instead of Y.
  - `Overlay::to_the_edge` and `Overlay::mask` extend hit-test regions to `x = 0` and place the 2px auto-hide trigger strip along `(0, 0, strip, m.h)`.
  - `Overlay::nest` extends from `0` to `pop.right()`.
  - `Surface::ground` / `poke` / `emerge` / `carry` use X/Y appropriately when vertical.
- **Input & App (`crates/shell/src/app.rs`, `crates/shell/src/input.rs`)**:
  - `depth()` measures `x - s.m.x` for `Edge::Left`; `along()` measures `y - s.m.y`.
  - `point()`, `lens_to()`, `magnify()`, `drag_app()`, and `drag_island()` pass `y` instead of `x` when `edge.vertical()`.
- **AppBar (`crates/platform/src/taskbar.rs`)**: Update `Strip::set` to take an edge (`Bottom`/`Top`/`Left` or `ABE_*`) so `ABE_LEFT` reserves `(m.x, m.y, m.x + width, m.y + m.h)`.
- **Settings, Welcome & i18n (`crates/shell/src/views/settings.rs`, `crates/shell/src/views/welcome.rs`, `crates/core/src/pl.txt`)**: Add `"Left"` to the edge selector in Settings and Welcome.

*Trade-off:* Touches ~10 files, but preserves 100% of Smooth's animations, magnification, drag-and-drop, and architectural cleanliness.

### Approach 2: Minimal Vertical Mode *(Rejected)*
Same `Edge::Left` layout and auto-hide, but without vertical `Lens` magnification or vertical drag-reordering. Rejected because the user explicitly wants the full macOS-like Dock feel (Approach 1).

## User Decisions
- **Column layout:** Everything in one vertical column on the left edge (not a split dock + top bar).
- **Order:** Start at the top, app icons in the middle, clock/numbers at the bottom.
- **Auto-hide:** Always hidden until cursor touches the left edge (`Hide::Always`), like macOS.
- **Approach:** Approach 1 (full native vertical mode).

## Left to the Builder
- Exact pixel dimensions of `BAR_W` (target ~50–52 DIP) and vertical padding/font sizes for the two-line clock and compact widgets.
- Whether `Glass::lift` in `crates/compose/src/glass.rs` needs a `lift_x` / axis parameter for horizontal hover lift.
- Exact default `config.toml` setup on installation (preserving any existing user config if present, or writing `edge = "left"`, `hide = "always"`, `order = ["apps", "pill", "status"]`).
- Running `cargo test`, `cargo build --release`, smoke-testing with `--try`, and installing with `--install`.
