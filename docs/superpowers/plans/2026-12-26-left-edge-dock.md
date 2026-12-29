# Left-Edge Vertical Dock (`Edge::Left`) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add first-class `Edge::Left` vertical dock support (Start at top, app icons in the middle, compact Pill, stacked clock/Status at the bottom) with macOS-style auto-hide, build the release binary, verify with tests and `--try`, and install it on this Windows 11 machine.

**Architecture:** Extend `smooth_core::config::Edge` with `Left` and `Edge::vertical()`, then adapt each layer cleanly for vertical orientation: `smooth-compose` (`Lens`, `Glass::lift`, `play::hop`/`dip`), `smooth-platform` (`Strip::set` with `ABE_LEFT`), and `smooth-shell` (`views/bar.rs`, `layout.rs`, `overlay.rs`, `surface.rs`, `app.rs`, `input.rs`, `views/settings.rs`, `views/welcome.rs`). Horizontal `Bottom`/`Top` paths remain untouched and covered by existing tests.

**Tech Stack:** Rust 1.100, Cargo workspace (`smooth-core`, `smooth-compose`, `smooth-platform`, `smooth-shell`), `windows = 0.62.2` (Win32 + `UI.Composition` + `SHAppBarMessage`).

**Spec:** [docs/superpowers/specs/2026-12-26-left-edge-dock-design.md](docs/superpowers/specs/2026-12-26-left-edge-dock-design.md)

## Global Constraints
- Must preserve `Edge::Bottom` and `Edge::Top` behavior and pass all existing `cargo test` suites.
- Vertical bar column width is `BAR_W = 52.0` DIP, placed at `x = MARGIN`, vertically centered on `ctx.h`.
- Vertical island order puts Start at the top of `Island::Apps`, app icons downward beneath it, and stacked clock digits (`HH` / `MM`) inside `Island::Status` at the bottom.
- Never replace the Windows taskbar before verifying compilation, unit tests, and `--try` smoke check.
- Target config on install: `edge = "left"`, `hide = "always"`, `order = ["apps", "pill", "status"]` in `%LOCALAPPDATA%\Smooth\config.toml`.

## Review Focus
- **Wide transient Pill states on `Edge::Left`:** When a toast, volume slider, login code, screenshot, or next-event alert triggers on `Edge::Left`, the Pill must render horizontally extending rightward from `x = MARGIN` so text and sliders are never clipped inside 52px.
- **Popover clamping on short/portrait screens:** Popovers (`Start`, `Home`, `Quick`, `Windows`, `Menu`) opening to the right of a left bar must clamp both `x` (`MARGIN + bar_w + gap` to `ctx.w - w - MARGIN`) and `y` (`MARGIN` to `ctx.h - h - MARGIN`), and never overlap any bar island.
- **Auto-hide edge trigger & click-through on `Edge::Left`:** When hidden (`Side::Gone` / `Side::Pill`), the 2px hit-test strip must be vertical `(0, 0, strip, m.h)` and `depth()` must measure `x - m.x`, not `y - m.y`.
- **Corner radius of tall vertical islands:** `views::radius(&What::Island(_), ...)` currently uses `h / 2.0` for horizontal pills; for a 400px-tall vertical `Apps` island, `h / 2.0` would distort into a huge radius. It must use `w.min(h) / 2.0` (or `BAR_W / 2.0` capped at ~22–26 DIP).
- **App icon overflow on short vertical monitors:** When many apps are open on a vertical bar, `islands()` must drop non-fixed widgets first and fit apps along `ctx.h` (using `SLOT` height) with the `+` overflow button at the bottom.

---

### Task 1: Core `Edge::Left` Config & Platform `Strip` (`ABE_LEFT`)

**Files:**
- Modify: `crates/core/src/config.rs` (`Edge` enum + `Edge::vertical()`)
- Modify: `crates/platform/src/taskbar.rs` (`Strip::set` supporting `ABE_BOTTOM`, `ABE_TOP`, `ABE_LEFT`)
- Modify: `crates/core/src/pl.txt` (Polish translation for `"Left"`)

**Interfaces:**
- Produces:
  - `smooth_core::config::Edge::Left`
  - `Edge::vertical(self) -> bool` (`matches!(self, Edge::Left)`)
  - `smooth_platform::taskbar::Strip::set(&self, m: &Monitor, edge: smooth_core::config::Edge, thickness: i32)` (or `u32` `ABE_*` constant so `platform` stays decoupled from `core::config` if `platform` doesn't depend on `core` — check `crates/platform/Cargo.toml`; use `pub enum StripEdge { Bottom, Top, Left }` or `u32` if needed).

- [ ] **Step 1: Write failing unit tests in `crates/core/src/config.rs`**
  Add test `left_edge_round_trips_and_is_vertical`: parse `"[bar]\nedge = \"left\""`, assert `c.bar.edge == Edge::Left`, `c.bar.edge.vertical()`, `!Edge::Bottom.vertical()`, `!Edge::Top.vertical()`, and round-trip serialization contains `edge = "left"`.

- [ ] **Step 2: Run test to verify it fails**
  Run: `cargo test -p smooth-core left_edge_round_trips_and_is_vertical`
  Expected: FAIL (compile error: `Edge::Left` and `vertical` not found).

- [ ] **Step 3: Implement `Edge::Left`, `Edge::vertical()`, and `Strip::set` edge support**
  - In `crates/core/src/config.rs`, change `choice!(Edge { Bottom, Top });` to `choice!(Edge { Bottom, Top, Left });` and add `impl Edge { pub fn vertical(self) -> bool { matches!(self, Edge::Left) } }`.
  - In `crates/platform/src/taskbar.rs`, update `Strip::set(&self, m: &crate::util::Monitor, edge: u32, thickness: i32)` (or `pub enum Edge { Bottom, Top, Left }`) to compute `(left, top, right, bottom)` for `ABE_TOP`, `ABE_BOTTOM`, and `ABE_LEFT` (`(m.x, m.y, m.x + thickness, m.y + m.h)`). Update the single callsite in `crates/shell/src/overlay.rs:280`.
  - Add `"Left"` entry to `crates/core/src/pl.txt` (`Lewa`).

- [ ] **Step 4: Run tests to verify pass**
  Run: `cargo test -p smooth-core`
  Expected: PASS.

---

### Task 2: Compositor Vertical Primitives (`Lens`, `Glass::lift`, `play::hop`/`dip`)

**Files:**
- Modify: `crates/compose/src/parts.rs` (`Lens::attach`)
- Modify: `crates/compose/src/glass.rs` (`Glass::lift`)
- Modify: `crates/compose/src/play.rs` (`hop`, `dip` axis support)

**Interfaces:**
- Produces:
  - `Lens::attach(&self, v: &Visual, reach: f32, max: f32, vertical: bool) -> Result<()>`
  - `Glass::lift(&self, dx: f32, dy: f32, on: Option<Spring>) -> Result<()>`
  - `play::hop_axis(v: &Visual, dist: f32, vertical_bar: bool, time: Duration) -> Result<()>` (moves along `Offset.X` with `+dist` when `vertical_bar` is true, or `Offset.Y` with `-dist` when false)
  - `play::dip_axis(v: &Visual, dist: f32, vertical_bar: bool, on: Option<Spring>) -> Result<()>`

- [ ] **Step 1: Update `Lens::attach` in `crates/compose/src/parts.rs`**
  When `vertical == true`, use `Max(0, 1 - Abs(this.Target.Offset.Y + this.Target.Size.Y / 2 - l.x) / r)` for `near`; otherwise keep the existing `Offset.X + Size.X / 2` expression.

- [ ] **Step 2: Update `Glass::lift` in `crates/compose/src/glass.rs`**
  Change `lifted: Cell<f32>` to `lifted: Cell<(f32, f32)>` and `lift(&self, dx: f32, dy: f32, on: Option<Spring>)` to drive `Offset.X` to `dx` and `Offset.Y` to `dy`.

- [ ] **Step 3: Add axis-aware `hop` / `dip` in `crates/compose/src/play.rs`**
  Update `hop` and `dip` (or add `vertical: bool` param) so icons on a left vertical dock hop rightward (`+X`) and dip leftward (`-X`) instead of up/down.

- [ ] **Step 4: Verify `smooth-compose` compiles**
  Run: `cargo check -p smooth-compose`
  Expected: PASS.

---

### Task 3: Vertical Bar Views (`views/bar.rs` & Corner Radius)

**Files:**
- Modify: `crates/shell/src/views/bar.rs`
- Modify: `crates/shell/src/views/mod.rs` (`radius`)

**Interfaces:**
- Consumes: `Edge::vertical()` from Task 1.
- Produces:
  - `bar::BAR_W: f32 = 52.0`
  - `bar::size(st, sh, ctx, i) -> (f32, f32)` returning vertical `(BAR_W, h)` for `Edge::Left` (except transient wide `Pill` states `Toast | Volume | Code | Shot | Next`, which return their horizontal `(w, h)`).
  - `bar::draw(ui, i)` rendering vertical layouts for `Apps` (Start at top, app icons stacked by `SLOT`, vertical active dot at left edge `x = 3.0`), `Status` (optional weather, quick-settings icons, stacked 2-line clock `HH` / `MM` + short date at bottom), `Pill` (compact square/vertical indicator for `Idle`/`Media`/`Timer`/`Agents`, horizontal card for `Toast`/`Volume`/`Code`/`Shot`/`Next`), `Tray` (vertical stack), and compact vertical rings/icons for widgets (`Memory`, `Cpu`, `Disk`, `Network`, `Ai`, `Github`, `ScreenTime`, `Wallpaper`).
  - `views::radius(&What::Island(_), w, h)` using `w.min(h) / 2.0` so tall vertical islands keep a clean pill-cap radius (`~26.0` DIP) instead of `h / 2.0`.

- [ ] **Step 1: Add `BAR_W` and vertical `Flow` support (`VFlow` or `vertical: bool` in `Flow`) in `crates/shell/src/views/bar.rs`**
  Implement vertical sizing & drawing for:
  - `apps_vertical`: Start mark at top (`SLOT`), then `n` app icons stacked vertically (`SLOT` each) with left-edge indicator pill (`rect(3.0, r.cy() - h/2.0, 3.4, h)`), then `+` overflow button if `n < tasks.len()`.
  - `status_vertical`: Weather (compact icon + temp), Quick Settings (compact grid/stack of net + volume + mic/cam/battery), and Clock at the very bottom (`HH` on top line, `MM` on second line, subtle `DD` day below).
  - `pill_vertical`: For `Idle` (accent dot / Home button, `52 × 46`), `Media` (album cover / app icon + wave dot, `52 × 52`), `Timer` (ring + compact countdown, `52 × 56`), `Agents` (icon + badge, `52 × 46`). For `Toast | Volume | Code | Shot | Next`, delegate to horizontal `pill()` so text/sliders stay readable.
  - `tray_vertical` and compact vertical widgets (ring/icon centered in `BAR_W`).

- [ ] **Step 2: Fix `views::radius` in `crates/shell/src/views/mod.rs`**
  Ensure island corner radius uses `w.min(h) / 2.0` (so horizontal islands keep `h / 2.0` and vertical islands get `BAR_W / 2.0`).

- [ ] **Step 3: Verify `bar.rs` compiles and add unit test for vertical sizes**
  Add tests in `crates/shell/src/views/bar.rs` verifying `bar::size` on `Edge::Left` returns `w == BAR_W` for `Apps`, `Status`, `Pill::Idle`, and `w > BAR_W` for `Pill::Volume`.

---

### Task 4: Vertical Layout & Popover Placement (`crates/shell/src/layout.rs`)

**Files:**
- Modify: `crates/shell/src/layout.rs`

**Interfaces:**
- Consumes: `Edge::Left`, `Edge::vertical()`, `bar::BAR_W`, `bar::size`.
- Produces:
  - `layout::islands(st, sh, ctx, grown)` laying out islands vertically centered on `ctx.h` at `x = MARGIN` when `edge.vertical()`, dropping non-fixed widgets before apps when vertical space is tight, and keeping transient wide `Pill` anchored at `x = MARGIN`.
  - `layout::popover(st, ctx, from, size)` opening to the right of the left bar (`x = MARGIN + BAR_W + gap`), centered vertically on `from.cy()`, clamped to `[MARGIN, ctx.h - h - MARGIN]`.
  - `layout::above(st, ctx, from, s, gap)` opening to the right of `from` (`x = from.right().max(MARGIN + BAR_W - 3.0) + gap`), vertically centered on `from.cy()` and clamped.
  - `layout::at(st, ctx, x, y, s)` placing context menus beside the left bar when `x < STRIP_W` (`MARGIN + BAR_W + 4.0`).

- [ ] **Step 1: Write failing tests in `crates/shell/src/layout.rs`**
  Add tests:
  - `vertical_islands_stack_along_left_edge_and_drop_widgets_first`: on `Edge::Left` across `(1920, 1080)`, `(1366, 768)`, `(800, 600)`, all islands have `r.x == MARGIN`, stay within `[0..w, 0..h]`, are ordered top-to-bottom without overlap, and `Apps`, `Pill`, `Status` survive tight heights.
  - `popovers_clear_the_left_bar`: for `Edge::Left`, every popover satisfies `r.x >= island.right() + 10.0` and stays inside `[MARGIN..w-MARGIN, MARGIN..h-MARGIN]`.

- [ ] **Step 2: Run tests to verify they fail**
  Run: `cargo test -p smooth-shell vertical_islands`
  Expected: FAIL.

- [ ] **Step 3: Implement vertical paths in `layout::islands`, `popover`, `above`, and `at`**
  Keep `Edge::Bottom` and `Edge::Top` identical to today.

- [ ] **Step 4: Run all `layout` tests**
  Run: `cargo test -p smooth-shell layout::tests`
  Expected: PASS (both existing horizontal tests and new vertical tests).

---

### Task 5: Overlay, Surface, Input, App & Settings Integration

**Files:**
- Modify: `crates/shell/src/overlay.rs`
- Modify: `crates/shell/src/surface.rs`
- Modify: `crates/shell/src/app.rs`
- Modify: `crates/shell/src/input.rs`
- Modify: `crates/shell/src/views/settings.rs`
- Modify: `crates/shell/src/views/welcome.rs`

**Interfaces:**
- Consumes: Tasks 1–4.
- Produces: Full end-to-end `Edge::Left` runtime behavior across rendering, animations, auto-hide, hit-testing, magnification, drag-reordering, and UI settings.

- [ ] **Step 1: Update `crates/shell/src/overlay.rs`**
  - `grows_from`: return `None` when `st.cfg.bar.edge.vertical()` (panels always float to the right).
  - `reserve`: pass `ABE_LEFT` and `(layout::STRIP_W * self.scale).round() as i32` when `Edge::Left`.
  - `area`: for `Edge::Left`, return `(m.x, m.y, m.x + w, m.y + m.h)`.
  - `refresh`:
    - `edge` anchor = `(0.0, 0.5)` for `Edge::Left`.
    - `self.alone` centers `Pill` vertically (`p.1.y = ((self.ctx.h - p.1.h) / 2.0).round()`).
    - `shown.held` updates `p.1.y = pos - p.1.h / 2.0` when vertical.
    - Popover `pop_in` origin uses `(r.x, p.from.cy())` when `Edge::Left`.
    - Floating panel condition includes `st.cfg.bar.edge.vertical()`.
  - `mask` & `to_the_edge`:
    - Hidden trigger strip for `Edge::Left`: `(0, 0, strip, self.m.h, 0)`.
    - `to_the_edge` for `Edge::Left`: `rect(0.0, r.y, r.cx(), r.h)`.
    - `hit` edge-fallback local coords: `(f.rect.w / 2.0, y - f.rect.y)` when vertical.
    - `nest` for `Edge::Left`: `rect(0.0, r.y, r.right(), r.h)`.
  - `magnify` & `lens_to`: pass `(y - top) * self.scale` when vertical.
  - `carry`: for `Edge::Left`, slide along X (`dx = -76.0 * self.scale`), compute `far` and `pull` along Y, and pass `y - s.rect.y` to `s.page.emerge`.
  - `touched`: bloom at `(0.0, pos * self.scale)` when `Edge::Left`.
  - `lift`: lift rightward `(+3.0 * self.scale, 0.0)` for `Edge::Left`, `(0.0, dy)` for `Bottom`/`Top`.

- [ ] **Step 2: Update `crates/shell/src/surface.rs`**
  - `Lens::attach` call passes `cx.st.cfg.bar.edge.vertical()`.
  - `carry` moves sprite along Y (`s.r.x`, `pos - s.r.h / 2.0`) when vertical.
  - `ground` / `poke` / `emerge` handle `Edge::Left` (pivot on left edge `x = 0`, hop rightward `+X`, emerge from `-30.0 * scale` along `Offset.X` with wave distance along `r.cy()`).

- [ ] **Step 3: Update `crates/shell/src/app.rs` & `crates/shell/src/input.rs`**
  - `app.rs`:
    - `depth()`: `x - s.m.x` for `Edge::Left`.
    - `along()`: `s.point(0, y - s.m.y).1` for `Edge::Left`.
  - `input.rs`:
    - Pass `y` instead of `x` to `lens_to`, `magnify`, `drag_app`, and `drag_island` when `self.st.cfg.bar.edge.vertical()`.
    - Update `drag_app` centres (`p.r.cy() + s.rect.y`) and `drag_island` neighbour comparison (`b.1.rect.cy() > pos`, `rect.y`) when vertical.

- [ ] **Step 4: Update `crates/shell/src/views/settings.rs` and `crates/shell/src/views/welcome.rs`**
  - Add `tr("Left") => Edge::Left` to the edge picker in Settings and Welcome.

- [ ] **Step 5: Run full workspace tests and release build**
  Run: `cargo test`
  Expected: All workspace tests PASS.
  Run: `cargo build --release`
  Expected: Clean release build producing `target\release\smooth.exe`.

---

### Task 6: Configure, Smoke-Test (`--try`), and Install on Windows

**Files:**
- Configure: `%LOCALAPPDATA%\Smooth\config.toml`
- Run: `target\release\smooth.exe --try` (brief verification) and `target\release\smooth.exe --install`

- [ ] **Step 1: Check existing `%LOCALAPPDATA%\Smooth\config.toml` (if any) and configure left-edge auto-hide defaults**
  Set under `[bar]`:
  ```toml
  edge = "left"
  hide = "always"
  order = ["apps", "pill", "status"]
  ```
  (Preserving any existing user settings if the file already exists.)

- [ ] **Step 2: Smoke-test with `target\release\smooth.exe --try`**
  Verify the binary starts cleanly without panics or errors.

- [ ] **Step 3: Install via `target\release\smooth.exe --install`**
  Copies `smooth.exe` to `%LOCALAPPDATA%\Programs\Smooth\smooth.exe`, creates Start Menu shortcut + Installed Apps entry, and launches Smooth with the left auto-hiding dock.
