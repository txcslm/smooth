//! One screen: its two windows, the islands and whatever is open above them.
use crate::clips::Flight;
use crate::layout;
use crate::state::*;
use crate::surface::{px, Cx, Place, Surface};
use crate::ui::{Ctx, Spot};
use crate::views;
use crate::win;
use smooth_compose::parts::{Frame, Lens};
use smooth_compose::play::{Away, Carrier, Held, Touch};
use smooth_compose::{Backdrop, Bitmap, Gfx, Glass, GlassStyle, Layer, Shape, Thumbs};
use smooth_core::color::Color;
use smooth_core::config::{Backing, Corner, Edge, Island, StartAt, SwitcherAt, TrayDrop};
use smooth_core::{rect, Rect};
use smooth_motion::Motion;
use smooth_platform::taskbar::Strip;
use smooth_platform::util::Monitor;
use smooth_platform::wins::Landing;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::RECT;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// The three buttons of a window together, in pixels at 100 % scaling.
const BUTTONS: f32 = 138.0;

/// Pixels those buttons take on a screen. They follow its scaling, not the size chosen for the bar.
fn buttons(scale: f32, width: i32) -> i32 {
    ((BUTTONS * scale).round() as i32).min(width)
}

/// Something open on a screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub what: What,
    pub monitor: isize,
    /// What it belongs to: an island, a button, the point of a click.
    pub from: Rect,
}

/// A window taken from the bar by its picture, on its way to another place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cargo {
    pub win: isize,
    /// The pointer, on the desktop, and where on the picture it holds it, in units of the interface.
    pub at: (i32, i32),
    pub grip: (f32, f32),
    /// The part of the desktop where letting go puts it back.
    pub home: Rect,
    /// Where it goes when it is let go now, if anywhere.
    pub to: Option<Landing>,
}

/// Which island a panel grows out of, if it does.
pub fn grows_from(st: &State, w: &What) -> Option<Island> {
    panel_owner(w).filter(|_| !floats(st, w))
}
/// Whether a panel that could grow out of an island opens beside the bar instead. Start can do so on its own.
pub fn floats(st: &State, w: &What) -> bool {
    panel_owner(w).is_some() && (st.cfg.bar.floating_panels || st.cfg.bar.edge.vertical() || *w == What::Start && st.cfg.search.start_at != StartAt::Pill)
}

/// The island that normally expands, even when the panel is set to float.
pub fn panel_owner(w: &What) -> Option<Island> {
    match w {
        What::Home | What::Player | What::Start | What::Code | What::Clips | What::Shot | What::Update => Some(Island::Pill),
        What::Quick(_) => Some(Island::Status),
        _ => layout::widget_owner(w),
    }
}
pub fn in_the_middle(w: &What) -> bool {
    matches!(w, What::Settings(_) | What::Welcome(_) | What::Switcher)
}

/// Room around the bar for its shadow, for magnified apps and for the light where the pointer calls it.
const REACH: f32 = 40.0;

/// Tie what is drawn to the edge of the window that stays where it is when its height changes.
fn pin(desk: &ContainerVisual, edge: Edge, h: i32) -> Result<()> {
    let (part, y) = if edge == Edge::Bottom { (1.0, -h as f32) } else { (0.0, 0.0) };
    desk.SetRelativeOffsetAdjustment(Vector3 { X: 0.0, Y: part, Z: 0.0 })?;
    desk.SetOffset(Vector3 { X: 0.0, Y: y, Z: 0.0 })
}

/// How much of the bar a screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Here,
    /// Only the pill, because it has something to say.
    Pill,
    /// Nothing of it, but there is a panel in the middle of the screen.
    Panel,
    /// Nothing at all, and the window is gone too.
    Gone,
}

/// What decides about that.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene {
    /// The bar is not wanted right now.
    pub away: bool,
    /// The pointer called it back.
    pub revealed: bool,
    /// Something belonging to the bar is open.
    pub used: bool,
    pub middle: bool,
    pub news: bool,
}
impl Side {
    pub fn of(s: Scene) -> Side {
        match s {
            _ if !s.away || s.revealed || s.used => Side::Here,
            _ if s.news => Side::Pill,
            _ if s.middle => Side::Panel,
            _ => Side::Gone,
        }
    }
    pub fn shows(self, i: Island) -> bool {
        match self {
            Side::Here => true,
            Side::Pill => i == Island::Pill,
            Side::Panel | Side::Gone => false,
        }
    }
}

#[derive(Default, Clone)]
pub struct Shown {
    pub panel: Option<Panel>,
    pub menu: Option<Panel>,
    pub tip: Option<Panel>,
    /// The colour preview outlives hover and the bar itself.
    pub picker: Option<Panel>,
    /// An island that is being dragged: on which screen, and where its middle is. On the others it only changes places.
    pub held: Option<(isize, Island, f32)>,
    pub cargo: Option<Cargo>,
}

/// The layers of a screen, from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Menu,
    Note,
    Bounce,
    CornerMusic,
    Sheet,
    Pop,
    Bar(Island),
}

/// How often to ask again for the same strip. Explorer may have its reasons, and asking moves maximised windows.
const STRIP_TRIES: u8 = 5;

/// Whether to ask Explorer for the strip once more. It gets a few tries, and all of them again once the strip has held.
fn ask_again(tries: &mut u8, lost: bool) -> bool {
    *tries = if lost { tries.saturating_add(1) } else { 0 };
    lost && *tries <= STRIP_TRIES
}

pub struct Overlay {
    pub m: Monitor,
    pub scale: f32,
    pub ctx: Ctx,
    pub show: isize,
    /// How much of the screen `show` covers, from the edge of the bar.
    show_h: i32,
    /// Holds everything at its place on the screen, whatever the height of `show`.
    desk: ContainerVisual,
    edge: Edge,
    /// How far the bar reaches from the edge, in units of the interface.
    depth: f32,
    pub input: isize,
    pub input_bounds: (i32, i32, i32, i32),
    gfx: Rc<Gfx>,
    _target: DesktopWindowTarget,
    /// A point of glass above the bar, see `feel`.
    feeler: SpriteVisual,
    /// One piece of glass from side to side, under the islands.
    band: Option<Glass>,
    /// A window fills this screen, up to the bar.
    pub filled: bool,
    /// The thin line where a hidden bar is, and its colour.
    line: Option<(Frame, Color)>,
    /// The islands, and what opens above them.
    bars: ContainerVisual,
    panels: ContainerVisual,
    touch: Touch,
    style: GlassStyle,
    wall: Option<Layer>,
    lens: Lens,
    thumbs: Thumbs,
    thumbs_at: Option<Instant>,
    thumbs_for: Vec<(isize, Rect)>,
    strip: Option<Strip>,
    strip_at: Option<Instant>,
    strip_tries: u8,
    pub bar: Vec<(Island, Surface)>,
    /// What takes each of them over the edge and back.
    carriers: Vec<(Island, Carrier)>,
    pop: Option<Surface>,
    sheet: Option<Surface>,
    menu: Option<Surface>,
    note: Option<Surface>,
    tip: Option<Surface>,
    /// Click-through floating HUD (keyboard layout, Caps Lock, mic mute).
    hud: Option<Surface>,
    /// Always-visible quiet Braille CPU/RAM corner badge.
    corner: Option<Surface>,
    /// Whether the pointer is currently hovering the corner clock (faded to translucent ghost).
    corner_ghost: bool,
    /// Compact clickable mini music strip above the corner clock while music is active.
    corner_music: Option<Surface>,
    /// Persistent macOS-style bouncing notification app icon at the screen edge while the bar is hidden.
    pub bounce: Option<Surface>,
    /// The picture under the pointer, and the outline and the shade of the place the window goes to.
    cargo: Option<Surface>,
    target: Option<[Frame; 2]>,
    leaving: Vec<(Surface, Option<Carrier>)>,
    /// Drag previews fading out after a drop, and when to remove them.
    fading_drags: Vec<(ContainerVisual, Instant)>,
    /// Only one screenshot can own the pill. Fading clipboard drags are independent.
    shot_flight: Option<ContainerVisual>,
    /// What is being dragged out of the stash.
    held: Option<Held>,
    region: Vec<(i32, i32, i32, i32, i32)>,
    pub side: Side,
    /// The pill is out without the others, so it takes the middle of the screen.
    alone: bool,
    /// What was out of sight goes to its new place unseen.
    unseen: bool,
    /// Something is full screen here, and the edge belongs to it.
    kept_off: bool,
    /// Every click on this screen ends up with us.
    covers: bool,
    /// Pixels at the right end of that edge which are left to the buttons of a window.
    spared: i32,
    /// What a tray icon has opened, while this is to stay below it.
    guest: isize,
    hide_at: Option<Instant>,
    /// The showing window is gone from the screen.
    out: bool,
}

impl Overlay {
    /// `covered`: something is full screen there, so it starts out of sight. `game`: as after `vanish`.
    pub fn new(gfx: &Rc<Gfx>, st: &State, m: &Monitor, covered: bool, game: bool) -> Result<Overlay> {
        let (show, input) = win::pair(m.x, m.y, m.w, m.h)?;
        Self::inside(gfx, st, m, show, input, covered, game).inspect_err(|_| {
            win::destroy(input);
            win::destroy(show);
        })
    }
    fn inside(gfx: &Rc<Gfx>, st: &State, m: &Monitor, show: isize, input: isize, covered: bool, game: bool) -> Result<Overlay> {
        let scale = m.scale * st.cfg.general.size / 100.0;
        let c = &gfx.compositor;
        // Not the topmost layer: live pictures of windows go above it.
        let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(smooth_platform::util::hwnd(show), false)? };
        let root = c.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        target.SetRoot(&root)?;
        let desk = c.CreateContainerVisual()?;
        root.Children()?.InsertAtTop(&desk)?;
        pin(&desk, st.cfg.bar.edge, m.h)?;
        let (bars, panels) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let touch = Touch::new(gfx, (620.0 * scale, 150.0 * scale), Self::glow(st))?;
        let feeler = c.CreateSpriteVisual()?;
        feeler.SetSize(Vector2 { X: 1.0, Y: 1.0 })?;
        desk.Children()?.InsertAtTop(&feeler)?;
        desk.Children()?.InsertAtTop(&touch.visual)?;
        desk.Children()?.InsertAtTop(&bars)?;
        desk.Children()?.InsertAtTop(&panels)?;
        let o = Overlay {
            ctx: Ctx { apps: 0, monitor: m.id, w: m.w as f32 / scale, h: m.h as f32 / scale },
            m: m.clone(),
            scale,
            show,
            show_h: m.h,
            desk,
            edge: st.cfg.bar.edge,
            depth: layout::strip(st),
            input,
            input_bounds: (0, 0, 1, 1),
            gfx: gfx.clone(),
            _target: target,
            feeler,
            band: None,
            line: None,
            filled: false,
            bars,
            panels,
            touch,
            style: GlassStyle::new(gfx, Backdrop::Solid, scale, Self::shadow(st), st.cfg.bar.edge == Edge::Top)?,
            wall: None,
            lens: Lens::new(gfx)?,
            thumbs: Thumbs::new(show),
            thumbs_at: None,
            thumbs_for: vec![],
            strip: None,
            strip_at: None,
            strip_tries: 0,
            bar: vec![],
            carriers: vec![],
            pop: None,
            sheet: None,
            menu: None,
            note: None,
            tip: None,
            hud: None,
            corner: None,
            corner_ghost: false,
            corner_music: None,
            bounce: None,
            cargo: None,
            target: None,
            leaving: vec![],
            fading_drags: vec![],
            shot_flight: None,
            held: None,
            region: vec![],
            side: if covered { Side::Gone } else { Side::Here },
            alone: false,
            unseen: false,
            kept_off: covered,
            covers: false,
            spared: 0,
            guest: 0,
            hide_at: None,
            out: false,
        };
        if !covered {
            win::visible(show, true);
        }
        if !game {
            win::visible(input, true);
        }
        Ok(o)
    }
    /// Where the icon of an app rests, in pixels of the desktop.
    pub fn icon(&self, id: &str) -> Option<[i16; 4]> {
        let bar = self.surface(Slot::Bar(Island::Apps)).filter(|_| self.side.shows(Island::Apps))?;
        let r = bar.page.out.sprites.iter().find(|s| s.key == id)?.r.offset(bar.rect.x, bar.rect.y);
        pixels(r, self.scale, (self.m.x, self.m.y))
    }
    /// How strong the shadows are, and how round.
    fn shadow(st: &State) -> (f32, f32) {
        (if st.pal.edge.is_some() { 0.0 } else { st.cfg.look.shadows / 100.0 } * if st.pal.dark { 1.0 } else { 0.55 }, st.cfg.look.corners / 100.0)
    }
    fn glow(st: &State) -> Color {
        st.pal.accent.alpha(0.55)
    }
    /// Pixels of the window as units of the interface.
    pub fn point(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.scale, y as f32 / self.scale)
    }
    /// The keyboard on the screen covers this part of the desktop: everything moves above it.
    pub fn make_room(&mut self, keyboard: Option<(i32, i32, i32, i32)>) {
        let m = &self.m;
        let free = keyboard.map_or(m.h, |r| smooth_core::layout::above_keyboard((m.x, m.y, m.x + m.w, m.y + m.h), r));
        self.ctx.h = free as f32 / self.scale;
    }
    /// Pixels of the desktop as units of the interface on this screen.
    pub fn desktop_point(&self, sx: i32, sy: i32) -> (f32, f32) {
        self.point(sx - self.m.x, sy - self.m.y)
    }
    /// The other way round: a point, and the rectangle it is in.
    pub fn on_desktop(&self, at: (f32, f32), r: Rect) -> (i32, i32, RECT) {
        let point = |x: f32, y: f32| (self.m.x + (x * self.scale).round() as i32, self.m.y + (y * self.scale).round() as i32);
        let ((x, y), (left, top), (right, bottom)) = (point(at.0, at.1), point(r.x, r.y), point(r.right(), r.bottom()));
        (x, y, RECT { left, top, right, bottom })
    }

    /// Glass made of a blurred picture of the wallpaper; `None` for live blur or a plain colour.
    pub fn restyle(&mut self, st: &State, motion: Motion, solid: bool, wall: Option<&Rc<Bitmap>>) -> Result<()> {
        let backdrop = match wall {
            _ if solid => Backdrop::Solid,
            Some(b) => {
                let l = self.gfx.layer()?;
                l.paint(b.w as f32, b.h as f32, 1.0, |p| p.image(b, p.area(), 0.0, 1.0))?;
                l.stretch()?;
                let brush = l.brush().cast()?;
                self.wall = Some(l);
                Backdrop::Wallpaper(brush)
            }
            None => Backdrop::Live,
        };
        self.style = GlassStyle::new(&self.gfx, backdrop, self.scale, Self::shadow(st), st.cfg.bar.edge == Edge::Top)?;
        self.feel(st)?;
        let mut done = Ok(());
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.note, &mut self.tip, &mut self.hud, &mut self.corner, &mut self.corner_music, &mut self.bounce, &mut self.cargo].into_iter().flatten()) {
            // As in `refresh`, one that fails does not keep the others from it.
            done = done.and(s.redo(&cx, &self.style));
        }
        if let Some(b) = &self.band {
            b.style(&self.style, &st.pal)?;
        }
        self.target = None;
        if let Some((l, _)) = self.line.take() {
            self.bars.Children()?.Remove(&l.visual)?;
        }
        done.and(self.touch.tint(Self::glow(st)))
    }

    /// Keep maximised windows off the bar.
    pub fn reserve(&mut self, st: &State, on: bool) {
        if !on {
            self.forget_strip();
            return;
        }
        let size = (layout::strip(st) * self.scale).round() as i32;
        self.strip.get_or_insert_with(|| Strip::new(self.show, win::STRIP)).set(&self.m, st.cfg.bar.edge, size);
        self.strip_at = Some(Instant::now());
    }
    /// Reserve the strip again if Explorer dropped it from this screen's work area. As a new one, since the old one may still
    /// be on Explorer's list without counting.
    pub fn check_strip(&mut self, st: &State) {
        if self.strip.is_none() || self.strip_at.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        let size = (layout::strip(st) * self.scale).round() as i32;
        let Some(work) = smooth_platform::taskbar::work_area(self.m.id) else { return };
        if ask_again(&mut self.strip_tries, smooth_platform::taskbar::strip_uncovered(work, &self.m, st.cfg.bar.edge, size)) {
            self.strip = None;
            self.reserve(st, true);
        }
    }
    /// The part of the monitor the bar needs, down to the edge: `left, top, right, bottom`.
    pub fn area(&self, st: &State) -> (i32, i32, i32, i32) {
        let m = &self.m;
        match st.cfg.bar.edge {
            Edge::Bottom => {
                let h = ((st.cfg.bar.distance + views::bar::PILL_H) * self.scale).round() as i32;
                (m.x, m.y + m.h - h, m.x + m.w, m.y + m.h)
            }
            Edge::Top => {
                let h = ((st.cfg.bar.distance + views::bar::PILL_H) * self.scale).round() as i32;
                (m.x, m.y, m.x + m.w, m.y + h)
            }
            Edge::Left => {
                let w = ((st.cfg.bar.distance + views::bar::BAR_W) * self.scale).round() as i32;
                (m.x, m.y, m.x + w, m.y + m.h)
            }
        }
    }
    pub fn forget_strip(&mut self) {
        self.strip = None;
        self.strip_at = None;
        self.strip_tries = 0;
    }

    /// The bar is one piece now. What is full screen has nothing of the kind next to it.
    fn whole(&self, st: &State) -> bool {
        if st.cfg.bar.edge.vertical() {
            return false;
        }
        let wanted = match st.cfg.bar.backing {
            Backing::Off => false,
            Backing::Filled => self.filled,
            Backing::Always => !self.kept_off,
        };
        wanted && self.side == Side::Here
    }
    /// All that is kept free for the bar, in pixels: exactly as high as `reserve` has it, or a line of the desktop would show.
    fn band_place(&self, st: &State) -> Rect {
        let h = (layout::strip(st) * self.scale).round();
        rect(0.0, if st.cfg.bar.edge == Edge::Bottom { self.m.h as f32 - h } else { 0.0 }, self.m.w as f32, h)
    }
    /// Is this point, in units of the interface, on the bar while that is one piece? There may be no island there.
    pub fn on_band(&self, st: &State, x: f32, y: f32) -> bool {
        self.whole(st) && self.band_place(st).contains(x * self.scale, y * self.scale)
    }
    /// Live glass is blurred together with what lies around it, but only as far as there is glass in the same window. The
    /// islands would get brighter or darker whenever something opens above them, so a point of it lies there at all times.
    fn feel(&self, st: &State) -> Result<()> {
        let live = matches!(self.style.backdrop, Backdrop::Live) && self.side == Side::Here;
        if live {
            let (r, far) = (self.band_place(st), (REACH - 2.0) * self.scale);
            let y = if st.cfg.bar.edge == Edge::Bottom { r.y - far } else { r.bottom() + far };
            self.feeler.SetOffset(Vector3 { X: self.m.w as f32 / 2.0, Y: y.round(), Z: 0.0 })?;
            if let (Err(_), Ok(b)) = (self.feeler.Brush(), self.gfx.compositor.CreateHostBackdropBrush()) {
                self.feeler.SetBrush(&b)?;
            }
        }
        self.feeler.SetIsVisible(live)
    }
    /// One strip of glass with everything on it, or a piece for each island.
    fn unite(&mut self, st: &State, motion: Motion, held: Option<Island>) -> Result<()> {
        let (whole, time) = (self.whole(st), motion.popover());
        if whole && self.band.is_none() {
            let b = Glass::new(&self.gfx, (self.m.w as f32, self.m.h as f32))?;
            b.style(&self.style, &st.pal)?;
            b.flat()?;
            self.bars.Children()?.InsertAtBottom(&b.root)?;
            self.band = Some(b);
        }
        if let Some(b) = &self.band {
            // Past the edges of the screen, so that its rim only shows towards the windows.
            const OVER: f32 = 4.0;
            let r = self.band_place(st);
            let y = if st.cfg.bar.edge == Edge::Bottom { r.y } else { r.y - OVER };
            b.move_to(Shape { rect: rect(r.x - OVER, y, r.w + 2.0 * OVER, r.h + OVER), radius: 0.0 }, None)?;
            match (whole, b.visible()) {
                (true, false) => b.fade_in(time)?,
                (false, true) => b.fade_out(time)?,
                _ => {}
            }
        }
        // Islands that are leaving stay as they are.
        if self.side != Side::Gone {
            for (i, s) in &self.bar {
                // A panel, a message that is higher than the strip and what hangs on the pointer have glass of their own.
                let flat = matches!(s.what, What::Island(_)) && s.rect.h <= views::bar::PILL_H && held != Some(*i);
                s.glass.bare(whole && flat, time)?;
            }
        }
        Ok(())
    }

    /// Leave a thin line where the bar went, or take it away. The window stays with it.
    fn trace(&mut self, st: &State, motion: Motion) -> Result<()> {
        let (wanted, time) = (st.cfg.bar.line && !self.kept_off, motion.popover());
        if self.side == Side::Gone {
            if !wanted {
                self.hide_at = self.hide_at.or((!self.out).then(|| Instant::now() + time));
            } else if self.out {
                self.wake();
            } else {
                self.hide_at = None;
            }
        }
        if !wanted || self.side == Side::Here {
            return self.line.as_ref().map_or(Ok(()), |l| l.0.hide(time));
        }
        // The island that would turn amber is away, so the line does.
        let alert = st.tasks_on(self.m.id).iter().any(|t| st.alert(t));
        let color = if alert { st.pal.warn } else { st.pal.accent.alpha(0.8) };
        if self.line.is_none() {
            let f = Frame::new(&self.gfx, (self.m.w as f32, self.m.h as f32), 0.0, color)?;
            self.bars.Children()?.InsertAtBottom(&f.visual)?;
            self.line = Some((f, color));
        }
        let Some((line, was)) = &mut self.line else { return Ok(()) };
        if std::mem::replace(was, color) != color {
            line.color(&self.gfx, color)?;
        }
        // Where the pill comes out.
        let r = if st.cfg.bar.edge.vertical() {
            const SIZE: (f32, f32) = (3.0, 120.0);
            rect(SIZE.0, ((self.ctx.h - SIZE.1) / 2.0).round(), SIZE.0, SIZE.1)
        } else {
            const SIZE: (f32, f32) = (120.0, 3.0);
            let y = if st.cfg.bar.edge == Edge::Bottom { self.ctx.h - 2.0 * SIZE.1 } else { SIZE.1 };
            rect(layout::alone(st, self.ctx, SIZE.0), y, SIZE.0, SIZE.1)
        };
        line.go(px(r, self.scale), 1.5 * self.scale, None, time)
    }

    /// Bring everything on this screen in line with the state.
    pub fn refresh(&mut self, st: &State, motion: Motion, shown: &Shown, dirty: u32) -> Result<()> {
        let sh = self.gfx.shared.clone();
        let mine = |p: &Option<Panel>| p.clone().filter(|p| p.monitor == self.m.id);
        let (panel, menu, tip) = (mine(&shown.panel), mine(&shown.menu), mine(&shown.picker).or_else(|| mine(&shown.tip)));
        let card = self.card(st).map(|c| Panel { what: What::Note, monitor: self.m.id, from: layout::corner(st, self.ctx, c, views::size(st, &sh, self.ctx, &What::Note)) });
        // On a screen where its island is left out, a panel floats.
        let owner = |w: &What| grows_from(st, w).filter(|o| st.islands_on(self.m.id).any(|i| i == *o));
        let grown = panel.as_ref().and_then(|p| Some((owner(&p.what)?, views::size(st, &sh, self.ctx, &p.what))));
        let mut places = layout::islands(st, &sh, &mut self.ctx, grown);
        // Adding a pin changes the width of the whole bar. Keep the switches under the pointer.
        if let Some(what @ What::Quick(Quick::Tray | Quick::Main)) = panel.as_ref().map(|p| &p.what) {
            if let Some(x) = self.surface(Slot::Bar(Island::Status)).filter(|s| s.what == *what).map(|s| s.rect.x) {
                layout::hold(st, self.ctx, &mut places, Island::Status, x);
            }
        }
        if self.alone {
            if let Some(p) = places.iter_mut().find(|p| p.0 == Island::Pill) {
                if st.cfg.bar.edge.vertical() {
                    p.1.y = ((self.ctx.h - p.1.h) / 2.0).round();
                } else {
                    p.1.x = layout::alone(st, self.ctx, p.1.w);
                }
            }
        }
        let held = shown.held.filter(|h| h.0 == self.m.id).map(|h| (h.1, h.2));
        if let Some((i, pos)) = held {
            if let Some(p) = places.iter_mut().find(|p| p.0 == i) {
                if st.cfg.bar.edge.vertical() {
                    p.1.y = (pos - p.1.h / 2.0).clamp(0.0, (self.ctx.h - p.1.h).max(0.0));
                } else {
                    p.1.x = (pos - p.1.w / 2.0).clamp(0.0, (self.ctx.w - p.1.w).max(0.0));
                }
            }
        }
        self.depth = layout::strip(st);
        if self.edge != st.cfg.bar.edge {
            self.edge = st.cfg.bar.edge;
            // The whole screen is the same from all edges.
            self.span(self.m.h);
            pin(&self.desk, self.edge, self.m.h)?;
        }
        let bottom = st.cfg.bar.edge == Edge::Bottom;
        if self.whole(st) {
            for (_, r) in places.iter_mut().filter(|p| p.1.h <= views::bar::PILL_H) {
                r.y += if bottom { layout::sink(st) } else { -layout::sink(st) };
            }
        }
        let edge = match st.cfg.bar.edge {
            Edge::Bottom => (0.5, 1.0),
            Edge::Top => (0.5, 0.0),
            Edge::Left => (0.0, 0.5),
        };
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let size = (self.m.w as f32, self.m.h as f32);
        let first = self.bar.is_empty();
        let unseen = std::mem::take(&mut self.unseen);

        // One island that cannot be painted must not take the others with it: each one stays known, or it could never be
        // taken away again. The first thing that went wrong is told at the end.
        let mut failed = Ok(());
        let mut note = |r: Result<()>| {
            if failed.is_ok() {
                failed = r;
            }
        };
        let quiet = st.cfg.alerts.do_not_disturb || st.timer.as_ref().is_some_and(|t| t.focus && t.paused.is_none());
        let want_bounce = self.side != Side::Here && !self.kept_off && !quiet && !st.alerting_apps(self.m.id).is_empty();
        let mut shut = false;
        let mut old = std::mem::take(&mut self.bar);
        for (i, r) in &places {
            let what = panel.as_ref().map(|p| &p.what).filter(|_| grown.is_some_and(|(owner, _)| owner == *i)).cloned().unwrap_or(What::Island(*i));
            match old.iter().position(|b| b.0 == *i) {
                Some(k) => {
                    let (_, mut s) = old.remove(k);
                    let held = held.is_some_and(|h| h.0 == *i);
                    let opens = matches!(s.what, What::Island(_)) && !matches!(what, What::Island(_));
                    shut |= !matches!(s.what, What::Island(_)) && matches!(what, What::Island(_));
                    // Defer D2D repaints for hidden bar islands until they actually come back on screen.
                    if !self.side.shows(*i) && matches!(what, What::Island(_)) && !(*i == Island::Apps && want_bounce) {
                        s.deferred_dirty |= dirty;
                        self.bar.push((*i, s));
                        continue;
                    }
                    let effective_dirty = dirty | std::mem::take(&mut s.deferred_dirty);
                    // Growing swings a little, going back does not.
                    let spring = match panel {
                        _ if held || unseen => None,
                        None if r.w <= s.rect.w && r.h <= s.rect.h => motion.retreat(),
                        _ => motion.panel(),
                    };
                    let mut update = || -> Result<()> {
                        // It is raised in any case: when painting is tried again, it counts as open already.
                        let painted = s.update(&cx, &what, *r, effective_dirty, spring);
                        if opens || held {
                            s.glass.lift(0.0, 0.0, motion.feedback())?;
                            // Panels lie above the other islands.
                            if let Some((_, c)) = self.carriers.iter().find(|c| c.0 == *i) {
                                self.bars.Children()?.Remove(&c.visual)?;
                                self.bars.Children()?.InsertAtTop(&c.visual)?;
                            }
                        }
                        if *i == Island::Apps {
                            s.page.turn(&cx, panel.as_ref().is_some_and(|p| p.what == What::Start))?;
                        }
                        painted
                    };
                    note(update());
                    self.bar.push((*i, s));
                }
                None => {
                    // Over the edge, as when it comes alone, once the others have begun to make room.
                    let slides = *i == Island::Pill && what == What::Island(*i);
                    let make = || -> Result<(Surface, Carrier)> {
                        let s = Surface::new(&cx, &self.style, size, &what, *r, edge)?;
                        let c = Carrier::new(&self.gfx, &s.glass)?;
                        self.bars.Children()?.InsertAtTop(&c.visual)?;
                        Ok((s, c))
                    };
                    let enter = |s: &Surface, c: &Carrier| -> Result<()> {
                        if first || slides || !self.side.shows(*i) {
                            c.stow()?;
                            s.glass.show()?;
                            if !first && self.side.shows(*i) {
                                c.enter(Away { x: 0.0, y: self.below(st), scale: 0.5 }, motion.emerge(0.4), motion.content_out(), motion.content_out())?;
                            }
                            return Ok(());
                        }
                        let from = if *i == Island::Pill { (r.cx() * self.scale, if bottom { r.bottom() } else { r.y } * self.scale) } else { px(*r, self.scale).center_point() };
                        s.glass.pop_in(from, motion.popover())
                    };
                    match make() {
                        Ok((s, c)) => {
                            note(enter(&s, &c));
                            self.carriers.push((*i, c));
                            self.bar.push((*i, s));
                        }
                        Err(e) => note(Err(e)),
                    }
                }
            }
        }
        if shut {
            self.freshen();
        }
        for (i, s) in old {
            note(s.glass.pop_out(motion.popover()));
            let c = self.carriers.iter().position(|c| c.0 == i).map(|k| self.carriers.remove(k).1);
            if let (Island::Pill, Some(c)) = (i, &c) {
                note(c.leave(Away { x: 0.0, y: self.below(st), scale: 0.72 }, motion.sink(), Duration::ZERO, motion.popover()));
            }
            self.leaving.push((s, c));
        }

        self.unite(st, motion, held.map(|h| h.0))?;
        self.trace(st, motion)?;
        self.feel(st)?;
        if first {
            self.carry(st, motion, None, |i| self.side.shows(i).then_some(true));
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };

        // What floats: at most one popover, one sheet, one menu, one tooltip.
        let floating =
            |p: &Option<Panel>, sheet: bool| p.clone().filter(|p| grown.is_none() && in_the_middle(&p.what) == sheet).map(|p| Panel { from: layout::anchored(&p.what, p.from, &places), ..p });
        let apps = places.iter().find(|i| i.0 == Island::Apps && st.cfg.bar.magnify).map(|i| i.1);
        let at_bar = st.cfg.switcher.place == SwitcherAt::Bar && panel.as_ref().is_some_and(|p| p.what == What::Switcher);
        let is_centred = |w: &What| *w == What::Start && st.cfg.search.start_at == StartAt::Middle;
        let rect_of = |p: &Panel| {
            let s = views::size(st, &sh, cx.ctx, &p.what);
            match &p.what {
                What::Settings(_) => layout::aside(cx.ctx, s, st.settings_at).0,
                What::Switcher if at_bar => layout::above(st, cx.ctx, rect(cx.ctx.w / 2.0, if bottom { cx.ctx.h } else { 0.0 }, 0.0, 0.0), s, 10.0),
                w if in_the_middle(w) => layout::middle(cx.ctx, s),
                w if is_centred(w) => views::start::middle(st, cx.ctx, s),
                What::StartFolder(_) => p.from.center(s.0, s.1),
                What::Stage => layout::stage(cx.ctx, s),
                What::Note => p.from,
                What::Menu(_) => layout::at(st, cx.ctx, p.from.x, p.from.y, s),
                // Magnified apps reach above the bar.
                What::Tip(_) => layout::above(st, cx.ctx, p.from, s, if apps.is_some_and(|a| a.contains(p.from.cx(), p.from.cy())) { 19.0 } else { 9.0 }),
                w if floats(st, w) => layout::popover(st, cx.ctx, p.from, s),
                _ => layout::above(st, cx.ctx, p.from, s, 10.0),
            }
        };
        // Start itself stays in the bar or the popover. Its folder gets the sheet above it.
        let mut sheet = floating(&panel, true);
        let mut folder_icon = None;
        if let Some(p) = panel.as_ref().filter(|p| p.what == What::Start) {
            if let Some(f) = st.start_folder() {
                let from = grown.and_then(|(i, _)| self.island(i)).unwrap_or_else(|| rect_of(p));
                sheet = Some(Panel { what: What::StartFolder(f.id), monitor: p.monitor, from });
            }
            // On close, the state no longer carries the id but the retiring sheet still does.
            let change = sheet.as_ref().map(|p| &p.what).xor(self.sheet.as_ref().map(|s| &s.what));
            if let Some(What::StartFolder(id)) = change {
                let parent = self.surface(grown.map_or(Slot::Pop, |(i, _)| Slot::Bar(i)));
                folder_icon = parent.and_then(|s| s.folder_icon(*id, self.scale));
            }
        }
        let popover = floating(&panel, false);
        let grows = if popover.as_ref().is_some_and(|p| p.what == What::Stage) {
            (1.0, 0.5)
        } else if popover.as_ref().is_some_and(|p| is_centred(&p.what)) {
            (0.5, 0.5)
        } else {
            edge
        };
        let slots = [
            (&mut self.pop, popover, grows),
            (&mut self.sheet, sheet, if at_bar { edge } else { (0.5, 0.5) }),
            (&mut self.menu, menu, (0.0, 0.0)),
            (&mut self.note, card, (0.5, 0.5)),
            (&mut self.tip, tip, edge),
        ];
        for (slot, want, anchor) in slots {
            match (slot.as_mut(), want) {
                (Some(s), Some(p)) => {
                    let r = rect_of(&p);
                    let jump = matches!(p.what, What::Menu(_)) && s.what != p.what;
                    // From one app to the next the pointer is waiting for the pictures.
                    let quick = s.what == p.what || matches!((&s.what, &p.what), (What::Windows(_), What::Windows(_)));
                    note(s.update(&cx, &p.what, r, dirty, if jump { None } else { motion.follow().filter(|_| quick).or(motion.panel()) }));
                }
                (None, Some(p)) => {
                    let r = rect_of(&p);
                    if matches!(p.what, What::StartFolder(_)) {
                        let mut make = || -> Result<Surface> {
                            let s = match self.leaving.iter().position(|(s, _)| s.what == p.what) {
                                Some(i) => {
                                    let mut s = self.leaving.remove(i).0;
                                    self.panels.Children()?.Remove(&s.glass.root)?;
                                    s.update(&cx, &p.what, r, views::topic::ALL, motion.panel())?;
                                    s
                                }
                                None => Surface::new(&cx, &self.style, size, &p.what, r, anchor)?,
                            };
                            self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                            s.unfold(&cx, folder_icon)?;
                            Ok(s)
                        };
                        match make() {
                            Ok(s) => *slot = Some(s),
                            Err(e) => note(Err(e)),
                        }
                        continue;
                    }
                    let make = || -> Result<Surface> {
                        let s = Surface::new(&cx, &self.style, size, &p.what, r, anchor)?;
                        // A notification must not cover what somebody has opened.
                        let all = self.panels.Children()?;
                        if p.what == What::Note {
                            all.InsertAtBottom(&s.glass.root)?
                        } else {
                            all.InsertAtTop(&s.glass.root)?
                        }
                        Ok(s)
                    };
                    let s = match make() {
                        Ok(s) => s,
                        Err(e) => {
                            note(Err(e));
                            continue;
                        }
                    };
                    let at = match &p.what {
                        What::Menu(_) => (p.from.x, p.from.y),
                        What::Stage => (r.right(), r.cy()),
                        _ if anchor == (0.5, 0.5) => (r.cx(), r.cy()),
                        What::Switcher => (r.cx(), if bottom { r.bottom() } else { r.y }),
                        _ => match st.cfg.bar.edge {
                            Edge::Bottom => (p.from.cx(), r.bottom()),
                            Edge::Top => (p.from.cx(), r.y),
                            Edge::Left => (r.x, p.from.cy()),
                        },
                    };
                    // Alt+Tab has waited already, and somebody is waiting for it.
                    let time = if p.what == What::Switcher { motion.popover().mul_f32(0.4) } else { motion.popover() };
                    let pop_spring = if p.what == What::Switcher { None } else { motion.pop_spring() };
                    note(s.glass.pop_in_spring((at.0 * self.scale, at.1 * self.scale), time, pop_spring));
                    if p.what == What::Stage {
                        if let Some(sp) = motion.pop_spring() {
                            note(smooth_compose::glass::go(&s.glass.root, h!("Offset.X"), Some(22.0 * self.scale), 0.0, Some(sp), Duration::ZERO));
                        }
                    } else if st.cfg.bar.edge == Edge::Left
                        && matches!(p.what, What::Start | What::Windows(_) | What::Home | What::Quick(_) | What::Widget(_))
                    {
                        if let Some(sp) = motion.pop_spring() {
                            note(smooth_compose::glass::go(&s.glass.root, h!("Offset.X"), Some(-28.0 * self.scale), 0.0, Some(sp), Duration::ZERO));
                        }
                    }
                    *slot = Some(s);
                }
                (Some(_), None) => {
                    let s = slot.take().unwrap();
                    note(match s.what {
                        What::StartFolder(_) => s.fold(motion, folder_icon),
                        _ => s.glass.pop_out(motion.popover().mul_f32(0.8)),
                    });
                    self.leaving.push((s, None));
                }
                (None, None) => {}
            }
        }
        let want_hud = st.hud.is_some_and(|(_, until, mon)| until > Instant::now() && mon == self.m.id);
        match (self.hud.as_mut(), want_hud) {
            (Some(s), true) => {
                let r = layout::hud(cx.ctx, views::size(st, &sh, cx.ctx, &What::Hud));
                note(s.update(&cx, &What::Hud, r, dirty, motion.follow()));
            }
            (None, true) => {
                let r = layout::hud(cx.ctx, views::size(st, &sh, cx.ctx, &What::Hud));
                let make = || -> Result<Surface> {
                    let s = Surface::new(&cx, &self.style, size, &What::Hud, r, (0.5, 0.5))?;
                    self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                    s.glass.pop_in_spring((r.cx() * self.scale, r.cy() * self.scale), motion.popover(), motion.pop_spring())?;
                    Ok(s)
                };
                match make() {
                    Ok(s) => self.hud = Some(s),
                    Err(e) => note(Err(e)),
                }
            }
            (Some(_), false) => {
                let s = self.hud.take().unwrap();
                note(s.glass.pop_out(motion.popover().mul_f32(0.8)));
                self.leaving.push((s, None));
            }
            (None, false) => {}
        }
        let want_corner = st.cfg.bar.corner_stats && !self.kept_off && self.m.id == st.main;
        let corner_rect = layout::corner_stats(cx.ctx, views::size(st, &sh, cx.ctx, &What::CornerStats));
        match (self.corner.as_mut(), want_corner) {
            (Some(s), true) => {
                note(s.update(&cx, &What::CornerStats, corner_rect, dirty, None));
            }
            (None, true) => {
                self.corner_ghost = false;
                let make = || -> Result<Surface> {
                    let s = Surface::new(&cx, &self.style, size, &What::CornerStats, corner_rect, (1.0, 1.0))?;
                    self.panels.Children()?.InsertAtBottom(&s.glass.root)?;
                    s.glass.pop_in_spring((corner_rect.right() * self.scale, corner_rect.bottom() * self.scale), motion.popover(), motion.pop_spring())?;
                    Ok(s)
                };
                match make() {
                    Ok(s) => self.corner = Some(s),
                    Err(e) => note(Err(e)),
                }
            }
            (Some(_), false) => {
                self.corner_ghost = false;
                let s = self.corner.take().unwrap();
                note(s.glass.pop_out(motion.popover().mul_f32(0.8)));
                self.leaving.push((s, None));
            }
            (None, false) => {}
        }
        let want_corner_music = want_corner && st.music().is_some();
        match (self.corner_music.as_mut(), want_corner_music) {
            (Some(s), true) => {
                let r = layout::corner_music(cx.ctx, views::size(st, &sh, cx.ctx, &What::CornerMusic), corner_rect);
                note(s.update(&cx, &What::CornerMusic, r, dirty, motion.follow()));
            }
            (None, true) => {
                let r = layout::corner_music(cx.ctx, views::size(st, &sh, cx.ctx, &What::CornerMusic), corner_rect);
                let make = || -> Result<Surface> {
                    let s = Surface::new(&cx, &self.style, size, &What::CornerMusic, r, (1.0, 1.0))?;
                    self.panels.Children()?.InsertAtBottom(&s.glass.root)?;
                    s.glass.pop_in_spring((r.cx() * self.scale, r.bottom() * self.scale), motion.popover(), motion.pop_spring())?;
                    Ok(s)
                };
                match make() {
                    Ok(s) => self.corner_music = Some(s),
                    Err(e) => note(Err(e)),
                }
            }
            (Some(_), false) => {
                let s = self.corner_music.take().unwrap();
                note(s.glass.pop_out(motion.popover().mul_f32(0.8)));
                self.leaving.push((s, None));
            }
            (None, false) => {}
        }
        let bounce_at = want_bounce.then(|| self.bounce_anchor(st)).flatten();
        match (self.bounce.as_mut(), want_bounce) {
            (Some(s), true) => {
                let r = layout::bounce(st, cx.ctx, views::size(st, &sh, cx.ctx, &What::Bounce), bounce_at);
                note(s.update(&cx, &What::Bounce, r, dirty, motion.follow()));
            }
            (None, true) => {
                let r = layout::bounce(st, cx.ctx, views::size(st, &sh, cx.ctx, &What::Bounce), bounce_at);
                let make = || -> Result<Surface> {
                    let s = Surface::new(&cx, &self.style, size, &What::Bounce, r, edge)?;
                    self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                    let from = match st.cfg.bar.edge {
                        Edge::Left => (0.0, r.cy()),
                        Edge::Bottom => (r.cx(), cx.ctx.h),
                        Edge::Top => (r.cx(), 0.0),
                    };
                    s.glass.pop_in_spring((from.0 * self.scale, from.1 * self.scale), motion.popover(), motion.pop_spring())?;
                    Ok(s)
                };
                match make() {
                    Ok(s) => self.bounce = Some(s),
                    Err(e) => note(Err(e)),
                }
            }
            (Some(_), false) => {
                let s = self.bounce.take().unwrap();
                note(s.glass.pop_out(motion.popover().mul_f32(0.8)));
                self.leaving.push((s, None));
            }
            (None, false) => {}
        }
        note(self.haul(st, motion, shown.cargo.as_ref(), dirty));
        if self.cargo.is_none() {
            self.pictures(motion);
        }
        self.mask(st);
        failed
    }

    /// Take the settings along with the pointer, without a spring. Returns how far from the middle they are now.
    pub fn move_settings(&mut self, st: &State, motion: Motion, by: (f32, f32)) -> (f32, f32) {
        let Some(s) = self.sheet.as_mut().filter(|s| matches!(s.what, What::Settings(_))) else { return by };
        let (r, by) = layout::aside(self.ctx, (s.rect.w, s.rect.h), by);
        if r != s.rect {
            let what = s.what.clone();
            let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
            let _ = s.update(&cx, &what, r, 0, None);
            self.mask(st);
        }
        by
    }

    /// The corner of this screen that a notification shows in now, if it has a card.
    pub fn card(&self, st: &State) -> Option<Corner> {
        st.card(self.m.id).filter(|_| !self.kept_off || st.cfg.alerts.over_full)
    }

    /// The picture of a carried window, if any of it is on this screen.
    fn carried(&self, c: &Cargo) -> Option<Rect> {
        let (x, y) = self.point(c.at.0 - self.m.x, c.at.1 - self.m.y);
        let (w, h) = views::widgets::PREVIEW;
        let r = rect(x - c.grip.0, y - c.grip.1, w, h);
        (r.right() > 0.0 && r.x < self.ctx.w && r.bottom() > 0.0 && r.y < self.ctx.h).then_some(r)
    }
    pub fn concerns(&self, c: &Cargo) -> bool {
        c.to.is_some_and(|l| l.monitor == self.m.id) || self.carried(c).is_some()
    }
    /// The pointer moves with a window, or without one again. Screens next to each other each show
    /// their part of the picture.
    pub fn haul(&mut self, st: &State, motion: Motion, cargo: Option<&Cargo>, dirty: u32) -> Result<()> {
        if cargo.is_none() && self.cargo.is_none() && self.target.is_none() {
            return Ok(());
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let size = (self.m.w as f32, self.m.h as f32);
        let card = cargo.and_then(|c| Some((What::Carried(c.win), self.carried(c)?)));
        match (self.cargo.as_mut(), &card) {
            (Some(s), Some((what, r))) => s.update(&cx, what, *r, dirty, None)?,
            (None, Some((what, r))) => {
                // At once: it takes the place of what the pointer was on.
                let s = Surface::new(&cx, &self.style, size, what, *r, (0.0, 0.0))?;
                self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                let shown = s.glass.show();
                self.cargo = Some(s);
                shown?;
            }
            (Some(_), None) => {
                let s = self.cargo.take().unwrap();
                let gone = s.glass.pop_out(motion.popover());
                self.leaving.push((s, None));
                self.thumbs.clear();
                self.thumbs_for.clear();
                gone?;
            }
            (None, None) => {}
        }
        if self.cargo.is_some() {
            self.thumbs_at = None;
            self.thumbs_for.clear();
            let list = self.wanted_pictures();
            self.thumbs.show(&list, 9.0 * self.scale);
        }

        let k = self.scale;
        let to = cargo.and_then(|c| c.to).filter(|l| l.monitor == self.m.id).map(|l| l.seen.offset(-self.m.x as f32, -self.m.y as f32).inset(3.0 * k, 3.0 * k));
        match (to, &self.target) {
            (Some(to), t) => {
                if t.is_none() {
                    let accent = st.pal.accent;
                    let f = [Frame::new(&self.gfx, size, (2.0 * k).round(), accent)?, Frame::new(&self.gfx, size, 0.0, accent.alpha(0.12))?];
                    for f in &f {
                        self.panels.Children()?.InsertAtBottom(&f.visual)?;
                    }
                    self.target = Some(f);
                }
                for f in self.target.iter().flatten() {
                    // It opens out of the picture.
                    if let (None, Some((_, r))) = (f.at(), &card) {
                        f.go(px(*r, k), 15.0 * k, None, motion.popover())?;
                    }
                    f.go(to, 11.0 * k, motion.follow(), motion.popover())?;
                }
            }
            (None, Some(t)) => {
                for f in t {
                    f.hide(motion.popover())?;
                }
            }
            (None, None) => {}
        }
        Ok(())
    }
    /// The open popover and what is between it and the edge, on the desktop.
    pub fn nest(&self, st: &State) -> Option<Rect> {
        let p = self.pop.as_ref()?;
        let r = p.rect;
        let r = if p.what == What::Stage {
            rect(r.x, r.y, self.ctx.w - r.x, r.h)
        } else {
            match st.cfg.bar.edge {
                Edge::Bottom => rect(r.x, r.y, r.w, self.ctx.h - r.y),
                Edge::Top => rect(r.x, 0.0, r.w, r.bottom()),
                Edge::Left => rect(0.0, r.y, r.right(), r.h),
            }
        };
        Some(px(r, self.scale).offset(self.m.x as f32, self.m.y as f32))
    }
    /// Drop the thumbnail composition device after a display or graphics reset and refresh any open preview.
    pub fn recover_thumbs(&mut self) {
        self.thumbs.recover();
        self.thumbs_for.clear();
        let list = self.wanted_pictures();
        if list.is_empty() {
            self.thumbs_at = None;
        } else if self.menu.is_some() {
            // DWM thumbnails sit in a topmost DirectComposition target above glass; hide any
            // overlapped thumbnail immediately so the right-click menu is never covered.
            self.thumbs_at = None;
            self.thumbs.show(&list, 9.0 * self.scale);
        } else {
            self.thumbs_for = list;
            self.thumbs_at = Some(Instant::now());
        }
    }
    /// Ultra-light fast-path repaint strictly for the 60 FPS corner ASCII clock (skips layout, bar, mask, and UIA).
    pub fn refresh_corner(&mut self, st: &State, motion: Motion, dirty: u32) -> Result<()> {
        let Some(s) = self.corner.as_mut() else { return Ok(()) };
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let r = s.rect;
        s.update(&cx, &What::CornerStats, r, dirty, None)
    }
    /// Smoothly fade the click-through corner clock to translucent ghost opacity when the cursor approaches it,
    /// so windows and buttons underneath in the bottom-right corner stay completely legible and clickable.
    pub fn update_corner_ghost(&mut self, cursor: (i32, i32), motion: Motion) {
        let Some(s) = &self.corner else {
            self.corner_ghost = false;
            return;
        };
        let (x, y) = self.desktop_point(cursor.0, cursor.1);
        let ghost = s.rect.inset(-10.0, -10.0).contains(x, y);
        if ghost != self.corner_ghost {
            self.corner_ghost = ghost;
            let target = if ghost { 0.12 } else { 1.0 };
            let time = if motion.reduced {
                Duration::ZERO
            } else if ghost {
                Duration::from_millis(160)
            } else {
                Duration::from_millis(260)
            };
            let _ = smooth_compose::glass::fade(&s.glass.root, None, target, time, Duration::ZERO);
        }
    }
    /// Update the edge-touch glow brush to track the current (morphed) accent color.
    pub fn tint_touch(&self, st: &State) {
        let _ = self.touch.tint(Self::glow(st));
    }
    /// After the screen was off: nothing may be left halfway.
    pub fn settle(&self) {
        for s in self.bar.iter().map(|b| &b.1).chain([&self.pop, &self.sheet, &self.menu, &self.note, &self.tip, &self.hud, &self.corner, &self.corner_music, &self.bounce, &self.cargo].into_iter().flatten()) {
            let _ = s.glass.settle();
        }
    }
    /// Resting icon rect in the dock/tray for the first alerting app on this screen, so the
    /// hidden-bar notification bounce appears right where that app lives in the taskbar.
    fn bounce_anchor(&self, st: &State) -> Option<Rect> {
        let apps = st.alerting_apps(self.m.id);
        let first = apps.first()?;
        if let Some(bar) = self.surface(Slot::Bar(Island::Apps)) {
            let mut keys: Vec<String> = vec![first.clone()];
            for t in st.tasks_on(self.m.id) {
                if st.same_app(&t.id, first) {
                    keys.push(t.id.clone());
                    for &w in &t.windows {
                        keys.push(st.icon_of(&t.id, w));
                    }
                }
            }
            if let Some(sp) = bar.page.out.sprites.iter().find(|s| {
                !s.key.starts_with("dot:")
                    && s.key != views::bar::START
                    && (st.same_app(&s.key, first) || keys.iter().any(|k| k == &s.key))
            }) {
                return Some(sp.r.offset(bar.rect.x, bar.rect.y));
            }
        }
        if let Some(tray) = self.surface(Slot::Bar(Island::Tray)) {
            let name = st.app_name(first);
            if let Some(sp) = tray.page.out.spots.iter().find(|s| !name.is_empty() && s.label.eq_ignore_ascii_case(&name)) {
                return Some(sp.r.offset(tray.rect.x, tray.rect.y));
            }
            return Some(tray.rect);
        }
        if let Some(r) = self.island(Island::Apps) {
            return Some(if st.cfg.bar.edge.vertical() {
                rect(r.x, (r.bottom() - 28.0).max(r.y), r.w, 28.0)
            } else {
                rect((r.right() - 28.0).max(r.x), r.y, 28.0, r.h)
            });
        }
        self.island(Island::Status)
    }
    /// Lively macOS-style double-bounce of the edge notification icon away from the screen edge.
    pub fn bounce_hop(&self, st: &State, motion: Motion) {
        let Some(s) = &self.bounce else { return };
        let time = motion.alert_hop();
        if motion.reduced || time.is_zero() || !st.cfg.bar.hop {
            return;
        }
        let r = px(s.rect, self.scale);
        let vert = st.cfg.bar.edge.vertical();
        let dir = if st.cfg.bar.edge == Edge::Top { -1.0 } else { 1.0 };
        let (cx, cy) = match st.cfg.bar.edge {
            Edge::Left => (r.x, r.cy()),
            Edge::Bottom => (r.cx(), r.bottom()),
            Edge::Top => (r.cx(), r.y),
        };
        let _ = s.glass.root.SetCenterPoint(Vector3 { X: cx, Y: cy, Z: 0.0 });
        if let Ok(v) = s.glass.root.cast::<Visual>() {
            let _ = smooth_compose::play::alert_bounce(&v, 22.0 * self.scale * dir, vert, time);
        }
    }
    /// Rebuild thumbnails only when their composition device has been lost.
    pub fn check_thumbs(&mut self) {
        if !self.thumbs.healthy() {
            self.recover_thumbs();
        }
    }
    /// Live pictures of windows belong to the compositor, not to our glass, so they are placed by hand. They
    /// cannot travel with it: they go when it sets out, and come when it is there.
    fn pictures(&mut self, motion: Motion) {
        let list = self.wanted_pictures();
        let now = Instant::now();
        let there = self.pop.as_ref().map_or(Duration::ZERO, |s| s.glass.left(now));
        let delay = if self.sheet.is_some() { motion.content_out() / 2 } else { motion.popover().max(there) };
        match plan_thumbs(&list, self.thumbs.shows(&list), self.thumbs_at, &self.thumbs_for, now, delay) {
            ThumbPlan::Clear => {
                self.thumbs.clear();
                self.thumbs_at = None;
                self.thumbs_for.clear();
            }
            ThumbPlan::Shown => {
                self.thumbs_at = None;
                self.thumbs_for.clear();
            }
            ThumbPlan::Keep => {}
            ThumbPlan::Wait(at) => {
                if !self.thumbs.any(&list) {
                    // The windows of another app, whose panel this was a moment ago.
                    self.thumbs.clear();
                }
                self.thumbs_for = list;
                self.thumbs_at = Some(at);
            }
        }
    }
    fn wanted_pictures(&self) -> Vec<(isize, Rect)> {
        let k = self.scale;
        let covers: Vec<Rect> = [&self.menu, &self.hud].into_iter().flatten().map(|s| px(s.rect, k).inset(-6.0 * k, -6.0 * k)).collect();
        let blocked = |r: Rect| covers.iter().any(|m| r.x < m.right() && r.right() > m.x && r.y < m.bottom() && r.bottom() > m.y);
        [&self.sheet, &self.pop, &self.cargo]
            .into_iter()
            .flatten()
            .flat_map(|s| s.page.out.thumbs.iter().map(move |(h, r)| (*h, px(r.offset(s.rect.x, s.rect.y), k))))
            .filter(|(_, r)| !blocked(*r))
            .collect()
    }

    /// How thick the part of a hidden bar is that waits for the pointer.
    fn strip(&self) -> i32 {
        (2.0 * self.scale).round().max(2.0) as i32
    }

    /// Take clicks exactly where there is glass.
    fn mask(&mut self, st: &State) {
        let k = self.scale;
        let mut v: Vec<_> = vec![];
        if self.covers {
            v.push((0, 0, self.m.w, self.m.h, 0));
        }
        if self.side != Side::Here && !self.kept_off {
            // A thread at the edge brings the bar back.
            let strip = self.strip();
            match st.cfg.bar.edge {
                Edge::Bottom => v.push((0, self.m.h - strip, self.m.w - self.spared, self.m.h, 0)),
                Edge::Top => v.push((0, 0, self.m.w - self.spared, strip, 0)),
                Edge::Left => v.push((0, 0, strip, self.m.h, 0)),
            }
        }
        if st.cfg.bar.right_stage && !self.kept_off {
            // 2px right-edge trigger strip below the top-right window close-button zone.
            let strip = self.strip();
            let top = (48.0 * k).round() as i32;
            v.push((self.m.w - strip, top, self.m.w, self.m.h, 0));
        }
        if let Some(s) = self.pop.as_ref().filter(|s| s.what == What::Stage) {
            let r = px(s.rect, k);
            v.push((r.right() as i32, r.y as i32, self.m.w, r.bottom() as i32, 0));
        }
        if self.whole(st) {
            let r = self.band_place(st);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, 0));
        }
        let resting: Vec<Rect> = self.bar.iter().filter(|b| self.side.shows(b.0) && matches!(b.1.what, What::Island(_))).map(|b| self.to_the_edge(st, b.1.rect)).collect();
        for r in resting {
            let r = px(r, k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, 0));
        }
        for s in self.bar.iter().filter(|b| self.side.shows(b.0)).map(|b| &b.1).chain([&self.pop, &self.sheet, &self.note, &self.bounce, &self.corner_music, &self.menu].into_iter().flatten()) {
            let r = px(s.rect, k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, (views::radius(st, &s.what, s.rect.h) * k) as i32));
        }
        if v != self.region {
            let bounds = smooth_core::layout::input_bounds(&v, self.m.w, self.m.h);
            if bounds != self.input_bounds {
                win::place(self.input, self.m.x + bounds.0, self.m.y + bounds.1, bounds.2, bounds.3);
                self.input_bounds = bounds;
            }
            win::region(self.input, (bounds.0, bounds.1), &v);
            self.region = v;
        }
    }

    /// The part between the middle of an island and the edge of the screen. It belongs to the island
    /// too: the edge is easy to hit, and the pointer is there when it has called the bar. The first and the last one
    /// have all of their corner.
    fn to_the_edge(&self, st: &State, r: Rect) -> Rect {
        let margin = st.cfg.bar.distance + 1.0;
        let left = if r.x < margin { 0.0 } else { r.x };
        let right = if r.right() > self.ctx.w - margin { self.ctx.w } else { r.right() };
        let r = rect(left, r.y, right - left, r.h);
        match st.cfg.bar.edge {
            Edge::Bottom => rect(r.x, r.cy(), r.w, self.ctx.h - r.cy()),
            Edge::Top => rect(r.x, 0.0, r.w, r.cy()),
            Edge::Left => rect(0.0, r.y, r.cx(), r.h),
        }
    }

    /// The places whose list changed under its chrome since anyone asked.
    pub fn swapped(&mut self) -> Vec<Slot> {
        let mut out = vec![];
        for (i, s) in &mut self.bar {
            if std::mem::take(&mut s.swapped) {
                out.push(Slot::Bar(*i));
            }
        }
        for (slot, s) in [(Slot::Pop, &mut self.pop), (Slot::Sheet, &mut self.sheet), (Slot::Menu, &mut self.menu), (Slot::Note, &mut self.note), (Slot::Bounce, &mut self.bounce), (Slot::CornerMusic, &mut self.corner_music)] {
            if let Some(s) = s {
                if std::mem::take(&mut s.swapped) {
                    out.push(slot);
                }
            }
        }
        for s in [&mut self.tip, &mut self.cargo].into_iter().flatten() {
            s.swapped = false;
        }
        out
    }
    pub fn surface(&self, s: Slot) -> Option<&Surface> {
        match s {
            Slot::Menu => self.menu.as_ref(),
            Slot::Note => self.note.as_ref(),
            Slot::Bounce => self.bounce.as_ref(),
            Slot::CornerMusic => self.corner_music.as_ref(),
            Slot::Sheet => self.sheet.as_ref(),
            Slot::Pop => self.pop.as_ref(),
            Slot::Bar(i) => self.bar.iter().find(|b| b.0 == i).map(|b| &b.1),
        }
    }
    /// Do something to a surface that may paint.
    pub fn with<R>(&mut self, st: &State, motion: Motion, s: Slot, f: impl FnOnce(&Cx, &mut Surface) -> R) -> Option<R> {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let surface = match s {
            Slot::Menu => self.menu.as_mut(),
            Slot::Note => self.note.as_mut(),
            Slot::Bounce => self.bounce.as_mut(),
            Slot::CornerMusic => self.corner_music.as_mut(),
            Slot::Sheet => self.sheet.as_mut(),
            Slot::Pop => self.pop.as_mut(),
            Slot::Bar(i) => self.bar.iter_mut().find(|b| b.0 == i).map(|b| &mut b.1),
        }?;
        Some(f(&cx, surface))
    }
    /// Where a tray icon goes that is let go at this point. `pinned`: it was taken from the bar.
    pub fn tray_drop(&self, st: &State, (x, y): (f32, f32), key: &str, pinned: bool) -> TrayDrop {
        // Open panels are not the bar, even where they lie on it.
        let panels = [&self.menu, &self.sheet, &self.pop].into_iter().flatten().chain(self.bar.iter().map(|b| &b.1).filter(|s| !matches!(s.what, What::Island(_))));
        if let Some(s) = panels.into_iter().find(|s| s.rect.contains(x, y)) {
            let over = s.page.out.spots.iter().find(|p| p.drag.is_some() && p.r.inset(-2.0, -2.0).offset(s.rect.x, s.rect.y).contains(x, y));
            return over.and_then(|p| p.drag.clone()).map_or(TrayDrop::Keep, TrayDrop::Among);
        }
        let islands = self.bar.iter().filter(|b| self.side.shows(b.0) && matches!(b.1.what, What::Island(_))).map(|b| b.1.rect);
        let Some(all) = islands.reduce(|a, r| rect(a.x.min(r.x), a.y.min(r.y), a.right().max(r.right()) - a.x.min(r.x), a.bottom().max(r.bottom()) - a.y.min(r.y))) else { return TrayDrop::Keep };
        if !all.inset(-12.0, -12.0).contains(x, y) {
            return if pinned { TrayDrop::Out } else { TrayDrop::Keep };
        }
        let others: Vec<&String> = st.cfg.bar.tray_pins.iter().filter(|k| *k != key && st.tray.iter().any(|t| t.available() && t.pin_key == **k)).collect();
        // Without pins there is no place of their own yet, so the whole bar takes it.
        if others.is_empty() {
            return if pinned { TrayDrop::Keep } else { TrayDrop::Pin(None) };
        }
        let Some(tray) = self.surface(Slot::Bar(Island::Tray)).filter(|s| s.rect.inset(-14.0, -14.0).contains(x, y)) else { return TrayDrop::Keep };
        // The gap for the one on the pointer does not count.
        let centres = tray.page.out.spots.iter().filter_map(|p| Some((p.drag.as_ref()?, p.r.cx() + tray.rect.x))).filter(|p| p.0 != key);
        TrayDrop::Pin(centres.filter(|p| p.1 > x).map(|p| p.0.clone()).next())
    }
    /// What is at a point, from the top layer down.
    pub fn hit(&self, st: &State, x: f32, y: f32) -> Option<(Slot, Option<Place>)> {
        let mut slots = vec![Slot::Menu, Slot::Sheet, Slot::Pop, Slot::Note, Slot::Bounce, Slot::CornerMusic];
        // An open panel covers its neighbours.
        let (open, rest): (Vec<_>, Vec<_>) = self.bar.iter().filter(|b| self.side.shows(b.0)).partition(|b| !matches!(b.1.what, What::Island(_)));
        slots.extend(open.into_iter().chain(rest).map(|b| Slot::Bar(b.0)));
        slots.into_iter().find_map(|s| {
            let f = self.surface(s)?;
            let below = || {
                if !matches!(f.what, What::Island(_)) || !self.to_the_edge(st, f.rect).contains(x, y) {
                    return None;
                }
                if st.cfg.bar.edge.vertical() {
                    return Some((f.rect.w / 2.0, y - f.rect.y));
                }
                // Out in the corner it is the button next to it that is meant.
                let inside = f.rect.h / 2.0;
                let lx = if f.rect.x <= x && x < f.rect.right() { x - f.rect.x } else { (x - f.rect.x).clamp(inside, (f.rect.w - inside).max(inside)) };
                Some((lx, inside))
            };
            let (lx, ly) = f.local(x, y).or_else(below)?;
            Some((s, f.page.hit(lx, ly)))
        })
    }
    pub fn spot(&self, s: Slot, p: Place) -> Option<(&Spot, Rect)> {
        let f = self.surface(s)?;
        Some((f.page.spot(p)?, f.page.place(p)?.offset(f.rect.x, f.rect.y)))
    }
    /// Whether a list can be dragged by its edge there, and how far down the mark that is.
    pub fn edge(&self, s: Slot, x: f32, y: f32) -> Option<f32> {
        let f = self.surface(s)?;
        f.page.edge(x - f.rect.x, y - f.rect.y)
    }
    pub fn island(&self, i: Island) -> Option<Rect> {
        self.bar.iter().find(|b| b.0 == i).map(|b| b.1.rect)
    }
    /// Where an island goes once no panel is open on the bar.
    pub fn resting_island(&self, st: &State, i: Island) -> Option<Rect> {
        let mut ctx = self.ctx;
        layout::islands(st, &self.gfx.shared, &mut ctx, None).into_iter().find(|(k, _)| *k == i).map(|(_, r)| r)
    }

    /// The pill, or its place at the edge while it is not on the bar.
    pub fn anchor(&self, st: &State) -> Rect {
        let y = if st.cfg.bar.edge == Edge::Bottom { self.ctx.h - st.cfg.bar.distance } else { st.cfg.bar.distance };
        self.island(Island::Pill).unwrap_or(rect(layout::alone(st, self.ctx, 0.0), y, 0.0, 0.0))
    }

    /// The pointer is over the apps, at `pos` along the bar's axis in units of the interface, or no longer there.
    pub fn magnify(&self, st: &State, pos: Option<f32>, motion: Motion) {
        let _ = match pos {
            Some(pos) => {
                let start = self.island(Island::Apps).map_or(0.0, |r| if st.cfg.bar.edge.vertical() { r.y } else { r.x });
                self.lens.follow((pos - start) * self.scale)
            }
            None => Ok(()),
        }
        .and_then(|_| self.lens.strength(pos.is_some() as u8 as f32, motion.popover()));
    }
    pub fn lens_to(&self, st: &State, pos: f32) {
        let start = self.island(Island::Apps).map_or(0.0, |r| if st.cfg.bar.edge.vertical() { r.y } else { r.x });
        let _ = self.lens.follow((pos - start) * self.scale);
    }

    pub fn levels(&self, v: &[f32; 5], time: Duration) {
        for (_, s) in &self.bar {
            s.page.levels(v, time);
        }
        if let Some(s) = &self.corner_music {
            s.page.levels(v, time);
        }
    }
    pub fn has_wave(&self) -> bool {
        self.bar.iter().any(|b| self.side.shows(b.0) && b.1.page.has_wave()) || self.corner_music.as_ref().is_some_and(|s| s.page.has_wave())
    }

    /// How far an island goes to be over the edge of the screen.
    fn below(&self, st: &State) -> f32 {
        let far = (68.0 + st.cfg.bar.distance) * self.scale;
        if st.cfg.bar.edge == Edge::Bottom {
            far
        } else {
            -far
        }
    }
    /// Send islands over the edge (`false`) or bring them back (`true`), in a wave that starts at
    /// `from`, a place along the bar, or ends there. Returns how long the last one is on its way.
    fn carry(&self, st: &State, motion: Motion, from: Option<f32>, which: impl Fn(Island) -> Option<bool>) -> Duration {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let vert = st.cfg.bar.edge.vertical();
        let pos = from.unwrap_or(if vert { self.ctx.h / 2.0 } else { self.ctx.w / 2.0 });
        let far_off = self.below(st);
        let (dx, dy) = if vert { (far_off, 0.0) } else { (0.0, far_off) };
        // The pill alone comes out from below itself.
        let far = |r: Rect| {
            if self.alone {
                0.0
            } else if vert {
                (r.y - pos).max(pos - r.bottom()).max(0.0)
            } else {
                (r.x - pos).max(pos - r.right()).max(0.0)
            }
        };
        let list: Vec<_> = self.bar.iter().filter_map(|(i, s)| Some((*i, s, &self.carriers.iter().find(|c| c.0 == *i)?.1, which(*i)?))).collect();
        let (first, last) = list.iter().map(|l| far(l.1.rect)).fold((f32::MAX, 0.0f32), |a, f| (a.0.min(f), a.1.max(f)));
        let mut longest = Duration::ZERO;
        for (i, s, c, on) in list {
            let f = far(s.rect);
            // Gathered under the pointer, from where they spread out.
            let pull = if self.alone {
                0.0
            } else {
                let center = if vert { s.rect.cy() } else { s.rect.cx() };
                ((pos - center) * 0.24).clamp(-150.0, 150.0) * self.scale
            };
            let away = |k: f32| if vert { Away { x: dx, y: pull * k, scale: 0.72 } } else { Away { x: pull * k, y: dy, scale: 0.72 } };
            let _ = if on {
                let after = motion.wave(f - first);
                let emerging = c.is_hidden();
                if i == Island::Apps && emerging {
                    let local = if vert { pos - s.rect.y } else { pos - s.rect.x };
                    let _ = s.page.emerge(&cx, local, after);
                }
                // What grows from less swings further, so the place of the pointer stands out.
                let near = (1.0 - f / 600.0).max(0.0);
                let mut a = away(1.0);
                a.scale = 0.66 - 0.36 * near;
                c.enter(a, motion.emerge(near), after, motion.content_out())
            } else {
                // The furthest go first, the last one is where the pointer was.
                let after = motion.wave((last - f) * 0.4);
                longest = longest.max(after);
                c.leave(away(0.6), motion.sink(), after, motion.sinking())
            };
        }
        longest + motion.sinking()
    }

    /// Step aside, or come back. `from`: where along the bar the pointer is, if it is on this screen.
    pub fn step_aside(&mut self, st: &State, motion: Motion, side: Side, from: Option<f32>) {
        let was = std::mem::replace(&mut self.side, side);
        if was == side {
            return;
        }
        if side != Side::Here {
            // Drop any hover highlight or icon magnification so nothing freezes stuck while hidden.
            let _ = self.lens.strength(0.0, Duration::ZERO);
            let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
            for (_, s) in &mut self.bar {
                let _ = s.page.hover(&cx, None);
                let _ = s.glass.lift(0.0, 0.0, None);
            }
        }
        if side.shows(Island::Pill) {
            let alone = side == Side::Pill;
            self.unseen |= !was.shows(Island::Pill) && self.alone != alone;
            self.alone = alone;
        }
        let time = self.carry(st, motion, from, |i| Some(side.shows(i)).filter(|on| *on != was.shows(i)));
        if side == Side::Gone {
            // Gone from the screen altogether, so the system can hand it to the video or the game.
            self.hide_at = Some(Instant::now() + time + Duration::from_millis(60));
            if !self.kept_off {
                self.lift_up(self.input);
            }
        } else if was == Side::Gone {
            self.wake();
        }
        self.mask(st);
    }
    fn wake(&mut self) {
        self.hide_at = None;
        self.out = false;
        win::visible(self.show, true);
        self.lift_up(self.show);
        self.lift_up(self.input);
    }
    /// Leave the edge to what is full screen: neither the pointer nor clicks end up with us there.
    /// Returns whether that is news.
    pub fn keep_off(&mut self, st: &State, on: bool) -> bool {
        let news = std::mem::replace(&mut self.kept_off, on) != on;
        if news {
            self.mask(st);
        }
        news
    }
    /// Take the clicks of the whole screen, or only those on what is there. At once, and not with the next picture: what
    /// lies below must never be out of reach for longer than there is something to close.
    pub fn cover(&mut self, st: &State, on: bool) {
        if std::mem::replace(&mut self.covers, on) != on {
            if on {
                self.lift_up(self.input);
            }
            self.mask(st);
        }
    }
    /// The part of the strip at the top that lies over the buttons of a window in the right corner.
    pub fn corner(&self) -> (i32, i32, i32, i32) {
        let (m, w) = (&self.m, buttons(self.m.scale, self.m.w));
        (m.x + m.w - w, m.y, m.x + m.w, m.y + self.strip())
    }
    /// Leave that corner to the window there, so its buttons can be pointed at and clicked.
    pub fn spare(&mut self, st: &State, on: bool) {
        let w = if on { buttons(self.m.scale, self.m.w) } else { 0 };
        if std::mem::replace(&mut self.spared, w) != w {
            self.mask(st);
        }
    }
    /// Is this place along the desktop in a corner that was left? A bar that is out has all of its edge.
    pub fn spares(&self, x: i32) -> bool {
        self.side != Side::Here && x >= self.m.x + self.m.w - self.spared
    }
    /// Light up a crisp accent glow ripple right in a screen corner (macOS Hot Corner feedback).
    pub fn corner_glow(&mut self, c: Corner, motion: Motion) {
        let time = motion.bloom();
        if time.is_zero() {
            return;
        }
        if self.side == Side::Gone && (self.out || self.hide_at.is_some()) {
            self.wake();
            self.hide_at = Some(Instant::now() + time);
        }
        let (tx, ty) = match c {
            Corner::TopLeft => (0.0, 0.0),
            Corner::TopRight => (self.m.w as f32, 0.0),
            Corner::BottomLeft => (0.0, self.m.h as f32),
            Corner::BottomRight => (self.m.w as f32, self.m.h as f32),
            Corner::Off => return,
        };
        let _ = self.touch.at(tx, ty, time);
    }
    /// Immediate tactile macOS Launchpad icon bloom out of a Start menu tile or dock button.
    pub fn launch_bloom(&mut self, st: &State, motion: Motion, id: &str, from: Rect) {
        if motion.reduced {
            return;
        }
        let time = motion.flight().max(Duration::from_millis(360)).min(Duration::from_millis(440));
        if self.side == Side::Gone && (self.out || self.hide_at.is_some()) {
            self.wake();
            self.hide_at = Some(Instant::now() + time + Duration::from_millis(40));
        }
        let origin = if from.w >= 4.0 && from.h >= 4.0 { from } else { rect(st.cfg.bar.distance + 8.0, 28.0, 44.0, 44.0) };
        let icon = st.app_icon(id);
        if let Ok(v) = smooth_compose::play::launch_bloom(&self.gfx, icon.as_deref(), st.pal.accent, self.scale, px(origin, self.scale), st.cfg.bar.edge.vertical(), time) {
            if self.panels.Children().and_then(|c| c.InsertAtTop(&v)).is_ok() {
                self.fading_drags.push((v, Instant::now() + time));
            }
        }
    }
    /// Smooth macOS-style window unfold gliding from a Start menu tile / dock icon (`from` in UI units)
    /// into the newly opened or restored window's desktop bounds (`to_desktop` in physical pixels).
    pub fn window_emerge(&mut self, st: &State, motion: Motion, id: &str, from: Rect, to_desktop: Rect) {
        if motion.reduced {
            return;
        }
        let time = motion.flight().max(Duration::from_millis(360)).min(Duration::from_millis(460));
        if self.side == Side::Gone && (self.out || self.hide_at.is_some()) {
            self.wake();
            self.hide_at = Some(Instant::now() + time + Duration::from_millis(40));
        }
        let origin = if from.w >= 4.0 && from.h >= 4.0 { from } else { rect(st.cfg.bar.distance + 8.0, 28.0, 44.0, 44.0) };
        let to = to_desktop.offset(-self.m.x as f32, -self.m.y as f32);
        let icon = st.app_icon(id);
        if let Ok(v) = smooth_compose::play::window_emerge(
            &self.gfx,
            icon.as_deref(),
            st.pal.solid,
            st.pal.rim.0,
            st.pal.accent,
            self.scale,
            px(origin, self.scale),
            to,
            time,
        ) {
            if self.panels.Children().and_then(|c| c.InsertAtTop(&v)).is_ok() {
                self.fading_drags.push((v, Instant::now() + time));
            }
        }
    }
    /// The pointer touches the edge where the bar is hidden: answer at once.
    pub fn touched(&mut self, st: &State, motion: Motion, pos: f32) {
        let time = motion.bloom();
        if time.is_zero() || self.side == Side::Here {
            return;
        }
        // With a line there the window is up anyway, and stays.
        if self.side == Side::Gone && (self.out || self.hide_at.is_some()) {
            self.wake();
            self.hide_at = Some(Instant::now() + time);
        }
        let (tx, ty) = match st.cfg.bar.edge {
            Edge::Bottom => (pos * self.scale, self.m.h as f32),
            Edge::Top => (pos * self.scale, 0.0),
            Edge::Left => (0.0, pos * self.scale),
        };
        let _ = self.touch.at(tx, ty, time);
    }
    /// An island rises to meet the pointer.
    pub fn lift(&self, st: &State, i: Island, up: bool, motion: Motion) {
        let Some(s) = self.surface(Slot::Bar(i)).filter(|s| i != Island::Apps && (!up || matches!(s.what, What::Island(_)))) else { return };
        let (dx, dy) = if up && !motion.reduced {
            match st.cfg.bar.edge {
                Edge::Bottom => (0.0, (-3.0 * self.scale).round()),
                Edge::Top => (0.0, (3.0 * self.scale).round()),
                Edge::Left => ((3.0 * self.scale).round(), 0.0),
            }
        } else {
            (0.0, 0.0)
        };
        let _ = s.glass.lift(dx, dy, motion.follow());
    }
    /// Would something of this size show here, with the pointer there on the desktop?
    pub fn touches(&self, (w, h): (f32, f32), at: (i32, i32)) -> bool {
        // As it leans, it takes a little more.
        let (x, y, r) = (at.0 - self.m.x, at.1 - self.m.y, (w.max(h) * self.scale) as i32 + 40);
        x > -r && x < self.m.w + r && y > -r && y < self.m.h + r
    }
    /// Something of the stash hangs on the pointer. Screens next to each other show their part of it.
    pub fn hold(&mut self, motion: Motion, b: &Bitmap, size: (f32, f32), at: (i32, i32), lean: f32) -> Result<()> {
        let k = self.scale;
        if self.held.is_none() {
            if !self.touches(size, at) {
                return Ok(());
            }
            let (w, h) = ((size.0 * k).round(), (size.1 * k).round());
            // By its lower part, so that the place it goes to can be seen.
            let v = Held::new(&self.gfx, b, (w, h), (w / 2.0, h * 0.86), k, motion.follow())?;
            self.panels.Children()?.InsertAtTop(&v.root)?;
            self.held = Some(v);
            // Over windows that stay on top as well.
            self.raise();
        }
        let v = self.held.as_ref().unwrap();
        v.at((at.0 - self.m.x) as f32, (at.1 - self.m.y) as f32)?;
        v.lean(lean, motion.swing())
    }
    /// The button is up. What was held goes into the program below, or is gone at once.
    pub fn let_go(&mut self, motion: Motion, gently: bool) {
        let Some(v) = self.held.take() else { return };
        let time = if gently { motion.popover() } else { Duration::ZERO };
        if !time.is_zero() {
            let _ = v.leave(motion.retreat(), time);
        }
        self.fading_drags.push((v.root, Instant::now() + time));
    }
    pub fn end_flight(&mut self) -> bool {
        let Some(v) = self.shot_flight.take() else { return false };
        let _ = self.panels.Children().and_then(|c| c.Remove(&v));
        true
    }
    /// The picture of a screenshot flies from the pointer into the pill. Says when it is there; `None`
    /// if it cannot go.
    pub fn fly(&mut self, st: &State, motion: Motion, f: &Flight) -> Option<Duration> {
        if st.pill(self.m.id) != Pill::Shot {
            return None;
        }
        let (b, at) = (&f.picture, f.at);
        let time = motion.flight();
        let k = self.scale;
        let pill = self.surface(Slot::Bar(Island::Pill)).filter(|s| !time.is_zero() && self.side.shows(Island::Pill) && matches!(s.what, What::Island(_)))?.rect;
        let to = px(views::bar::shot_place(st)?.offset(pill.x, pill.y), k);
        // As large as the pointer can hold, and all of it on the screen.
        let w = (f.width * k).min(self.m.w as f32 / 3.0);
        let h = w * to.h / to.w;
        let on = |at: i32, size: f32, all: i32| (at as f32 - size / 2.0).clamp(12.0 * k, (all as f32 - size - 12.0 * k).max(12.0 * k));
        let from = rect(on(at.0 - self.m.x, w, self.m.w), on(at.1 - self.m.y, h, self.m.h), w, h);
        let v = smooth_compose::play::fly(&self.gfx, b, k, from, to, views::bar::SHOT_ROUND * k, f.fresh, time).ok()?;
        self.panels.Children().and_then(|c| c.InsertAtTop(&v)).ok()?;
        self.shot_flight = Some(v);
        Some(time)
    }
    /// Something has landed in an island: it gives way for a moment.
    pub fn land(&self, i: Island, motion: Motion) {
        if let Some(s) = self.surface(Slot::Bar(i)).filter(|_| !motion.reduced && self.side.shows(i)) {
            let _ = s.glass.press(true, None).and_then(|_| s.glass.press(false, motion.bounce()));
        }
    }
    /// For games: not even the thread at the edge stays.
    pub fn vanish(&self, gone: bool) {
        win::visible(self.input, !gone);
    }

    fn span(&mut self, h: i32) {
        if h != self.show_h {
            self.show_h = h;
            let y = if self.edge == Edge::Bottom { self.m.h - h } else { 0 };
            win::place(self.show, self.m.x, self.m.y + y, self.m.w, h);
        }
    }
    /// Cover no more of the screen than what is drawn needs. Whoever lets you pick a window, like the Snipping Tool,
    /// takes the topmost one under the pointer, and would find nothing but ours. Returns when to look again.
    fn fit(&mut self, now: Instant) -> Option<Instant> {
        let open = self.edge.vertical()
            || [&self.pop, &self.sheet, &self.menu, &self.note, &self.tip, &self.hud, &self.corner, &self.corner_music, &self.bounce, &self.cargo].into_iter().any(|s| s.is_some())
            || self.bar.iter().any(|b| !matches!(b.1.what, What::Island(_)))
            || !self.leaving.is_empty()
            || !self.fading_drags.is_empty()
            || self.shot_flight.is_some()
            || self.held.is_some()
            || self.target.iter().flatten().any(|f| f.at().is_some());
        let tallest = self.bar.iter().map(|b| if self.edge == Edge::Bottom { self.ctx.h - b.1.rect.y } else { b.1.rect.bottom() }).fold(self.depth, f32::max);
        let rest = (!open).then(|| ((tallest + REACH) * self.scale).ceil() as i32);
        let left = self.bar.iter().map(|b| b.1.glass.left(now)).max().unwrap_or_default();
        let h = |still| smooth_core::layout::show_height(self.show_h, rest, self.m.h, still);
        let (to, then) = (h(left.is_zero()), h(true));
        self.span(to);
        (to != then).then(|| now + left)
    }

    /// What was open is gone, but the blur of the islands may still be the one from before.
    fn freshen(&self) {
        if matches!(self.style.backdrop, Backdrop::Live) {
            for (_, s) in &self.bar {
                let _ = s.glass.freshen();
            }
        }
    }
    /// Finish what was scheduled. Returns when to look again.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut soon = |t: Option<Instant>| {
            if let Some(t) = t {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.note, &mut self.tip, &mut self.hud, &mut self.corner, &mut self.corner_music, &mut self.bounce, &mut self.cargo].into_iter().flatten()) {
            soon(s.tick(now));
        }
        soon(self.band.as_ref().and_then(|b| b.tick(now).ok().flatten()));
        let mut gone = false;
        self.leaving.retain_mut(|(s, c)| {
            let t = s.tick(now);
            soon(t);
            // A surface on its way out lives until its glass is hidden.
            let keep = s.glass.leaving();
            if !keep {
                // Tips come and go all the time, and are too small for it.
                gone |= !matches!(s.what, What::Tip(_));
                let _ = match c {
                    Some(c) => self.bars.Children().and_then(|k| k.Remove(&c.visual)),
                    None => self.panels.Children().and_then(|k| k.Remove(&s.glass.root)),
                };
            }
            keep
        });
        if gone {
            self.freshen();
        }
        if self.thumbs_at.is_some_and(|t| now >= t) {
            self.thumbs_at = None;
            self.thumbs_for.clear();
            let list = self.wanted_pictures();
            self.thumbs.show(&list, 9.0 * self.scale);
        }
        soon(self.thumbs_at);
        let panels = &self.panels;
        self.fading_drags.retain(|(v, t)| {
            if now >= *t {
                let _ = panels.Children().and_then(|c| c.Remove(v));
            }
            now < *t
        });
        soon(self.fading_drags.iter().map(|f| f.1).min());
        if self.hide_at.is_some_and(|t| now >= t) {
            self.hide_at = None;
            self.out = true;
            win::visible(self.show, false);
        }
        soon(self.hide_at);
        soon(self.fit(now));
        next
    }
    pub fn raise(&self) {
        if !self.out {
            self.lift_up(self.show);
        }
        if self.side != Side::Gone || !self.kept_off {
            self.lift_up(self.input);
        }
    }
    fn lift_up(&self, h: isize) {
        if self.guest != 0 && smooth_platform::wins::exists(self.guest) {
            win::below(h, self.guest);
        } else {
            win::raise(h);
        }
    }
    /// Stay below this window, or go on top again (0).
    pub fn make_way(&mut self, guest: isize) {
        if std::mem::replace(&mut self.guest, guest) != guest {
            self.raise();
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.thumbs.clear();
        self.strip = None;
        crate::uia::forget(self.input);
        crate::drop::refuse(self.input);
        win::destroy(self.input);
        win::destroy(self.show);
    }
}

#[derive(Debug, PartialEq)]
enum ThumbPlan {
    Clear,
    Shown,
    Keep,
    Wait(Instant),
}

/// Decide whether live window previews need a new reveal timer. Repeated refreshes while a popover
/// is still opening must keep the first deadline instead of pushing it forward indefinitely.
fn plan_thumbs(list: &[(isize, Rect)], shown: bool, pending_at: Option<Instant>, pending_for: &[(isize, Rect)], now: Instant, delay: Duration) -> ThumbPlan {
    if list.is_empty() {
        return ThumbPlan::Clear;
    }
    if shown {
        return ThumbPlan::Shown;
    }
    if pending_at.is_some() && pending_for == list {
        return ThumbPlan::Keep;
    }
    ThumbPlan::Wait(now + delay)
}

/// A place on a screen as pixels of the desktop, the short numbers Windows wants for it.
fn pixels(r: Rect, scale: f32, (x, y): (i32, i32)) -> Option<[i16; 4]> {
    let at = |from: i32, v: f32| i16::try_from(from + (v * scale).round() as i32).ok();
    Some([at(x, r.x)?, at(y, r.y)?, at(x, r.right())?, at(y, r.bottom())?])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_icon_has_a_place_on_the_desktop() {
        let icon = rect(300.0, 20.0, 24.0, 24.0);
        assert_eq!(pixels(icon, 1.25, (-1920, 120)), Some([-1545, 145, -1515, 175]));
        assert_eq!(pixels(icon, 1.5, (0, -1080)), Some([450, -1050, 486, -1014]));
        assert_eq!(pixels(icon, 1.0, (32700, 0)), None, "never at the other end of the desktop");
    }
    #[test]
    fn a_lost_strip_is_asked_for_a_few_times_only() {
        let mut tries = 0;
        assert!(!ask_again(&mut tries, false));
        let asked = (0..600).filter(|_| ask_again(&mut tries, true)).count();
        assert_eq!(asked, STRIP_TRIES as usize);
        // It is back, so the next loss is a new one.
        assert!(!ask_again(&mut tries, false));
        assert!(ask_again(&mut tries, true));
    }
    #[test]
    fn the_buttons_of_a_window_follow_the_scaling_of_its_screen() {
        assert_eq!([1.0, 1.25, 1.5, 2.0].map(|k| buttons(k, 3840)), [138, 173, 207, 276]);
        assert_eq!(buttons(2.0, 200), 200);
    }
    #[test]
    fn refreshes_do_not_starve_pending_window_previews() {
        let t0 = Instant::now();
        let delay = Duration::from_millis(180);
        let a = [(1, rect(10.0, 20.0, 160.0, 90.0))];
        let b = [(2, rect(10.0, 20.0, 160.0, 90.0))];

        assert_eq!(plan_thumbs(&a, false, None, &[], t0, delay), ThumbPlan::Wait(t0 + delay));
        // Another refresh arrives before the reveal deadline: keep the original deadline.
        assert_eq!(plan_thumbs(&a, false, Some(t0 + delay), &a, t0 + Duration::from_millis(80), delay), ThumbPlan::Keep);
        // Once shown on a healthy device, no extra timer is armed.
        assert_eq!(plan_thumbs(&a, true, None, &[], t0 + delay, delay), ThumbPlan::Shown);
        // Switching to another app reschedules for the new target.
        assert_eq!(plan_thumbs(&b, false, Some(t0 + delay), &a, t0 + Duration::from_millis(100), delay), ThumbPlan::Wait(t0 + Duration::from_millis(100) + delay));
        // If the preview device is lost (`shown == false`), a refresh schedules recovery immediately.
        assert_eq!(plan_thumbs(&a, false, None, &[], t0 + Duration::from_secs(5), delay), ThumbPlan::Wait(t0 + Duration::from_secs(5) + delay));
        assert_eq!(plan_thumbs(&[], false, Some(t0 + delay), &a, t0, delay), ThumbPlan::Clear);
    }
    #[test]
    fn floating_panels_leave_their_islands_in_place() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        for floating in [false, true, false] {
            st.cfg.bar.floating_panels = floating;
            for what in [What::Start, What::Home, What::Player, What::Clips, What::Code, What::Shot, What::Update] {
                assert_eq!(grows_from(&st, &what), (!floating).then_some(Island::Pill));
            }
            for what in [What::Quick(Quick::Main), What::Weather] {
                assert_eq!(grows_from(&st, &what), (!floating).then_some(Island::Status));
            }
            for i in [Island::Memory, Island::Cpu, Island::Gpu, Island::Disk, Island::Network, Island::Ai, Island::Github, Island::ScreenTime, Island::Wallpaper] {
                assert_eq!(grows_from(&st, &What::Widget(i)), (!floating).then_some(i), "{i:?}");
            }
            assert_eq!(grows_from(&st, &What::Widget(Island::Apps)), None);
            assert_eq!(grows_from(&st, &What::Windows("app".into())), None);
        }
    }
    #[test]
    fn start_opens_where_it_is_told_to() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        for floating in [false, true] {
            st.cfg.bar.floating_panels = floating;
            for at in [StartAt::Pill, StartAt::Middle, StartAt::Button] {
                st.cfg.search.start_at = at;
                assert_eq!(floats(&st, &What::Start), floating || at != StartAt::Pill);
                assert_eq!(floats(&st, &What::Home), floating, "the others do not care");
            }
        }
    }
    #[test]
    fn the_bar_leaves_only_when_nobody_needs_it() {
        let away = Scene { away: true, ..Default::default() };
        assert_eq!(Side::of(Scene { news: true, middle: true, ..Default::default() }), Side::Here);
        assert_eq!(Side::of(away), Side::Gone);
        assert_eq!(Side::of(Scene { revealed: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { used: true, news: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { news: true, middle: true, ..away }), Side::Pill);
        assert_eq!(Side::of(Scene { middle: true, ..away }), Side::Panel);
        assert!(Side::Pill.shows(Island::Pill) && !Side::Pill.shows(Island::Apps));
    }
}
