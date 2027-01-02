//! What makes the bar feel alive: coming out from under the pointer, icons that give way and hop,
//! light spreading from a click. All of it runs in the compositor. Sizes are physical pixels.
use crate::glass::{fade, fade_late, go, scale, single, span, ui_color, Glass};
use crate::{Bitmap, Gfx, Painter};
use smooth_motion::Spring;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// How far something is from its place, and how large.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Away {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

/// Takes a piece of glass over the edge of the screen and back. What the glass does by itself
/// happens inside, so neither has to know about the other.
pub struct Carrier {
    pub visual: ContainerVisual,
    /// From when on nothing of it can be seen.
    gone: Cell<Option<Instant>>,
}

impl Carrier {
    pub fn new(gfx: &Gfx, glass: &Glass) -> Result<Carrier> {
        let visual = gfx.compositor.CreateContainerVisual()?;
        visual.Children()?.InsertAtTop(&glass.root)?;
        glass.rest(&visual.cast()?)?;
        Ok(Carrier { visual, gone: Cell::new(None) })
    }
    /// Out of sight, at once.
    pub fn stow(&self) -> Result<()> {
        self.gone.set(Some(Instant::now()));
        fade(&self.visual, None, 0.0, Duration::ZERO, Duration::ZERO)
    }
    /// True when the carrier has finished hiding and is completely out of sight.
    pub fn is_hidden(&self) -> bool {
        self.gone.get().is_some_and(|t| Instant::now() >= t)
    }
    /// Come from there to where it belongs. If it has not quite left yet, it just turns around.
    pub fn enter(&self, from: Away, on: Option<Spring>, after: Duration, time: Duration) -> Result<()> {
        let hidden = self.gone.take().is_some_and(|t| Instant::now() >= t);
        let start = |v| hidden.then_some(v);
        let after = if hidden { after } else { Duration::ZERO };
        go(&self.visual, h!("Offset.X"), start(from.x), 0.0, on, after)?;
        go(&self.visual, h!("Offset.Y"), start(from.y), 0.0, on, after)?;
        scale(&self.visual, start(from.scale), 1.0, on, after)?;
        fade(&self.visual, start(0.0), 1.0, time, after)
    }
    /// Go there and disappear.
    pub fn leave(&self, to: Away, on: Option<Spring>, after: Duration, time: Duration) -> Result<()> {
        self.gone.set(Some(Instant::now() + after + time));
        go(&self.visual, h!("Offset.X"), None, to.x, on, after)?;
        go(&self.visual, h!("Offset.Y"), None, to.y, on, after)?;
        scale(&self.visual, None, to.scale, on, after)?;
        fade_late(&self.visual, 0.0, time, after)
    }
}

/// Leave the ground and land again, `up` pixels away from the edge, squashed a little on both occasions.
/// The centre point of the visual is where it stands.
pub fn hop(v: &Visual, up: f32, vertical_bar: bool, time: Duration) -> Result<()> {
    if time.is_zero() {
        return Ok(());
    }
    let c = v.Compositor()?;
    let rise = c.CreateCubicBezierEasingFunction(Vector2 { X: 0.2, Y: 0.75 }, Vector2 { X: 0.45, Y: 1.0 })?;
    let fall = c.CreateCubicBezierEasingFunction(Vector2 { X: 0.55, Y: 0.0 }, Vector2 { X: 0.8, Y: 0.25 })?;
    let move_through = |name: &HSTRING, keys: &[(f32, f32, &CubicBezierEasingFunction)]| -> Result<()> {
        let a = c.CreateScalarKeyFrameAnimation()?;
        for (t, x, e) in keys {
            a.InsertKeyFrameWithEasingFunction(*t, *x, *e)?;
        }
        a.SetDuration(span(time))?;
        v.StartAnimation(name, &a)
    };
    let (axis, delta, sx, sy) = if vertical_bar {
        (h!("Offset.X"), up, h!("Scale.Y"), h!("Scale.X"))
    } else {
        (h!("Offset.Y"), -up, h!("Scale.X"), h!("Scale.Y"))
    };
    move_through(axis, &[(0.08, 0.0, &fall), (0.36, delta, &rise), (0.64, 0.0, &fall), (0.80, delta * 0.16, &rise), (1.0, 0.0, &fall)])?;
    move_through(sx, &[(0.08, 1.08, &fall), (0.24, 0.95, &rise), (0.60, 0.98, &fall), (0.70, 1.10, &rise), (1.0, 1.0, &rise)])?;
    move_through(sy, &[(0.08, 0.88, &fall), (0.24, 1.07, &rise), (0.60, 1.02, &fall), (0.70, 0.88, &rise), (1.0, 1.0, &rise)])
}
/// Lively macOS-style double-bounce away from the screen edge to draw attention to unread alerts.
pub fn alert_bounce(v: &Visual, up: f32, vertical_bar: bool, time: Duration) -> Result<()> {
    if time.is_zero() {
        return Ok(());
    }
    let c = v.Compositor()?;
    let rise = c.CreateCubicBezierEasingFunction(Vector2 { X: 0.16, Y: 0.82 }, Vector2 { X: 0.42, Y: 1.0 })?;
    let fall = c.CreateCubicBezierEasingFunction(Vector2 { X: 0.58, Y: 0.0 }, Vector2 { X: 0.84, Y: 0.22 })?;
    let move_through = |name: &HSTRING, keys: &[(f32, f32, &CubicBezierEasingFunction)]| -> Result<()> {
        let a = c.CreateScalarKeyFrameAnimation()?;
        for (t, x, e) in keys {
            a.InsertKeyFrameWithEasingFunction(*t, *x, *e)?;
        }
        a.SetDuration(span(time))?;
        v.StartAnimation(name, &a)
    };
    let (axis, delta, sx, sy) = if vertical_bar {
        (h!("Offset.X"), up, h!("Scale.Y"), h!("Scale.X"))
    } else {
        (h!("Offset.Y"), -up, h!("Scale.X"), h!("Scale.Y"))
    };
    move_through(
        axis,
        &[
            (0.0, 0.0, &fall),
            (0.07, 0.0, &fall),
            (0.28, delta, &rise),
            (0.50, 0.0, &fall),
            (0.56, 0.0, &fall),
            (0.74, delta * 0.56, &rise),
            (0.92, 0.0, &fall),
            (1.0, 0.0, &rise),
        ],
    )?;
    move_through(
        sx,
        &[
            (0.0, 1.0, &fall),
            (0.07, 1.10, &fall),
            (0.22, 0.93, &rise),
            (0.50, 1.0, &fall),
            (0.56, 1.11, &fall),
            (0.70, 0.95, &rise),
            (0.92, 1.05, &fall),
            (1.0, 1.0, &rise),
        ],
    )?;
    move_through(
        sy,
        &[
            (0.0, 1.0, &fall),
            (0.07, 0.87, &fall),
            (0.22, 1.09, &rise),
            (0.50, 1.0, &fall),
            (0.56, 0.87, &fall),
            (0.70, 1.06, &rise),
            (0.92, 0.94, &fall),
            (1.0, 1.0, &rise),
        ],
    )
}
/// Sink by about `down` pixels towards the edge and come back: what it stands for went away.
pub fn dip(v: &Visual, down: f32, vertical_bar: bool, on: Option<Spring>) -> Result<()> {
    let Some(s) = on else { return Ok(()) };
    let a = v.Compositor()?.CreateSpringScalarAnimation()?;
    a.SetDampingRatio(s.zeta)?;
    a.SetPeriod(span(s.period()))?;
    a.SetFinalValue(&single(0.0)?)?;
    a.SetInitialVelocity((if vertical_bar { -down } else { down }) * s.omega * 1.7)?;
    v.StartAnimation(if vertical_bar { h!("Offset.X") } else { h!("Offset.Y") }, &a)?;
    scale(v, None, 1.0, on, Duration::ZERO)
}

/// Round light, fading towards its rim.
fn light(c: &Compositor, col: Color) -> Result<CompositionRadialGradientBrush> {
    let b = c.CreateRadialGradientBrush()?;
    for (at, k) in [(0.0, 1.0), (0.35, 0.62), (0.7, 0.18), (1.0, 0.0)] {
        b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(col.alpha(col.a * k)))?)?;
    }
    Ok(b)
}

/// Something in the air above everything else, with its shadow. `w` and `h` as they are on the screen.
fn afloat(gfx: &Rc<Gfx>, w: f32, h: f32, k: f32, draw: impl Fn(&mut Painter)) -> Result<ContainerVisual> {
    let c = &gfx.compositor;
    let l = gfx.layer()?;
    l.paint(w / k, h / k, k, draw)?;
    let shadow = c.CreateDropShadow()?;
    shadow.SetMask(l.brush())?;
    shadow.SetBlurRadius(26.0 * k)?;
    shadow.SetOffset(Vector3 { X: 0.0, Y: 8.0 * k, Z: 0.0 })?;
    shadow.SetOpacity(0.45)?;
    l.visual.SetShadow(&shadow)?;
    let v = c.CreateContainerVisual()?;
    v.Children()?.InsertAtTop(&l.visual)?;
    Ok(v)
}

/// What hangs on the pointer while it is dragged. It leans back from the way it goes.
pub struct Held {
    /// Its origin is the pointer.
    pub root: ContainerVisual,
    body: ContainerVisual,
}
impl Held {
    /// `grip` is the place in the picture the pointer has it by.
    pub fn new(gfx: &Rc<Gfx>, b: &Bitmap, (w, h): (f32, f32), grip: (f32, f32), k: f32, spring: Option<Spring>) -> Result<Held> {
        let body = afloat(gfx, w, h, k, |p| p.image(b, p.area(), 0.0, 1.0))?;
        body.SetCenterPoint(Vector3 { X: grip.0, Y: grip.1, Z: 0.0 })?;
        body.SetOffset(Vector3 { X: -grip.0, Y: -grip.1, Z: 0.0 })?;
        // The place below it can still be made out.
        body.SetOpacity(0.92)?;
        if spring.is_some() {
            scale(&body, Some(1.18), 1.0, spring, Duration::ZERO)?;
        }
        let root = gfx.compositor.CreateContainerVisual()?;
        root.Children()?.InsertAtTop(&body)?;
        Ok(Held { root, body })
    }
    pub fn at(&self, x: f32, y: f32) -> Result<()> {
        self.root.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })
    }
    pub fn lean(&self, degrees: f32, spring: Option<Spring>) -> Result<()> {
        go(&self.body, h!("RotationAngleInDegrees"), None, degrees, spring, Duration::ZERO)
    }
    /// It goes into what it was dropped on.
    pub fn leave(&self, spring: Option<Spring>, time: Duration) -> Result<()> {
        scale(&self.body, None, 0.35, spring, Duration::ZERO)?;
        fade(&self.body, None, 0.0, time, Duration::ZERO)
    }
}

/// A picture that flies from one place to another and shrinks on the way. `from` and `to` have the
/// same shape. A `fresh` one pops up where it starts. It is gone when `time` is over.
#[allow(clippy::too_many_arguments)]
pub fn fly(gfx: &Rc<Gfx>, b: &Bitmap, k: f32, from: Rect, to: Rect, radius: f32, fresh: bool, time: Duration) -> Result<ContainerVisual> {
    let c = &gfx.compositor;
    // It lands with the corners of the place it lands on.
    let q = radius * from.w / to.w.max(1.0);
    let v = afloat(gfx, from.w, from.h, k, |p| {
        let a = p.area();
        p.image(b, a, q / k, 1.0);
        p.stroke(a, q / k, 1.0, Color::WHITE.alpha(0.28));
    })?;
    // The way starts slowly and ends fast on one axis, the other way round on the other: a curve.
    let ease = |a: (f32, f32), b: (f32, f32)| c.CreateCubicBezierEasingFunction(Vector2 { X: a.0, Y: a.1 }, Vector2 { X: b.0, Y: b.1 });
    let (pop, side, down) = (ease((0.2, 0.9), (0.3, 1.0))?, ease((0.5, 0.0), (0.3, 1.0))?, ease((0.6, -0.12), (0.45, 1.0))?);
    let small = to.w / from.w.max(1.0);
    let keys = |name: &HSTRING, start: f32, there: f32, end: f32, on: &CubicBezierEasingFunction| -> Result<()> {
        let a = c.CreateScalarKeyFrameAnimation()?;
        if fresh {
            a.InsertKeyFrame(0.0, start)?;
            a.InsertKeyFrameWithEasingFunction(0.24, there, &pop)?;
        } else {
            a.InsertKeyFrame(0.0, there)?;
        }
        a.InsertKeyFrameWithEasingFunction(1.0, end, on)?;
        a.SetDuration(span(time))?;
        v.StartAnimation(name, &a)
    };
    let (x, y) = (from.cx() - from.w * 0.35, from.cy() - from.h * 0.35);
    keys(h!("Offset.X"), x, from.x, to.x, &side)?;
    keys(h!("Offset.Y"), y, from.y, to.y, &down)?;
    keys(h!("Scale.X"), 0.7, 1.0, small, &side)?;
    keys(h!("Scale.Y"), 0.7, 1.0, small, &side)?;
    if fresh {
        let a = c.CreateScalarKeyFrameAnimation()?;
        [(0.0, 0.0), (0.12, 1.0), (1.0, 1.0)].iter().try_for_each(|(t, o)| a.InsertKeyFrame(*t, *o))?;
        a.SetDuration(span(time))?;
        v.StartAnimation(h!("Opacity"), &a)?;
    }
    Ok(v)
}

/// Tactile macOS Launchpad bloom when clicking an app tile in the Start menu: the icon leaps out
/// along a smooth arc with a soft accent halo and dissolves cleanly. Coordinates are physical pixels.
pub fn launch_bloom(gfx: &Rc<Gfx>, icon: Option<&Bitmap>, accent: Color, k: f32, from: Rect, left_edge: bool, time: Duration) -> Result<ContainerVisual> {
    let c = &gfx.compositor;
    let w = from.w.max(44.0 * k);
    let h = from.h.max(44.0 * k);
    let v = afloat(gfx, w, h, k, |p| {
        let a = p.area();
        let rad = (12.0_f32).min(a.w / 3.0);
        p.fill(a, rad, accent.alpha(0.24));
        p.stroke(a, rad, 1.2, accent.alpha(0.75));
        if let Some(b) = icon {
            let s = (a.w.min(a.h) * 0.68).clamp(20.0, 42.0);
            p.image(b, a.center(s, s), 7.0, 1.0);
        }
    })?;
    v.SetCenterPoint(Vector3 { X: w / 2.0, Y: h / 2.0, Z: 0.0 })?;
    let ease = c.CreateCubicBezierEasingFunction(Vector2 { X: 0.16, Y: 0.88 }, Vector2 { X: 0.32, Y: 1.0 })?;
    let (dx, dy) = if left_edge { (72.0 * k, -10.0 * k) } else { (0.0, -56.0 * k) };
    let anim = |prop: &HSTRING, a0: f32, a1: f32| -> Result<()> {
        let a = c.CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrame(0.0, a0)?;
        a.InsertKeyFrameWithEasingFunction(1.0, a1, &ease)?;
        a.SetDuration(span(time))?;
        v.StartAnimation(prop, &a)
    };
    anim(h!("Offset.X"), from.cx() - w / 2.0, from.cx() - w / 2.0 + dx)?;
    anim(h!("Offset.Y"), from.cy() - h / 2.0, from.cy() - h / 2.0 + dy)?;
    anim(h!("Scale.X"), 0.92, 1.46)?;
    anim(h!("Scale.Y"), 0.92, 1.46)?;
    let op = c.CreateScalarKeyFrameAnimation()?;
    [(0.0, 0.0), (0.14, 0.96), (0.55, 0.65), (1.0, 0.0)].iter().try_for_each(|(t, o)| op.InsertKeyFrame(*t, *o))?;
    op.SetDuration(span(time))?;
    v.StartAnimation(h!("Opacity"), &op)?;
    Ok(v)
}

/// Smooth macOS-style window unfold flying from a Start menu tile or dock icon (`from`) straight
/// into the app window's desktop rectangle (`to`), melting cleanly into the live window.
#[allow(clippy::too_many_arguments)]
pub fn window_emerge(gfx: &Rc<Gfx>, icon: Option<&Bitmap>, bg: Color, rim: Color, accent: Color, k: f32, from: Rect, to: Rect, time: Duration) -> Result<ContainerVisual> {
    let c = &gfx.compositor;
    let w = to.w.max(120.0 * k);
    let h = to.h.max(90.0 * k);
    // Paint at a crisp bounded resolution and stretch to `w x h` so giant maximized windows stay instant & light on VRAM.
    let paint_w = (w / k).min(640.0).max(160.0);
    let paint_h = (paint_w * h / w).clamp(110.0, 420.0);
    let l = gfx.layer()?;
    l.paint(paint_w, paint_h, 1.0, |p| {
        let a = p.area();
        let rad = 12.0;
        p.fill(a, rad, bg.alpha(0.86));
        p.fill(rect(a.x + 12.0, a.y + 1.0, (a.w - 24.0).max(0.0), 2.0), 1.0, accent.alpha(0.85));
        p.stroke(a, rad, 1.2, rim.alpha(0.70));
        if let Some(b) = icon {
            let s = (a.w.min(a.h) * 0.22).clamp(32.0, 56.0);
            p.image(b, a.center(s, s), 9.0, 0.96);
        }
    })?;
    l.stretch()?;
    l.visual.SetSize(Vector2 { X: w, Y: h })?;
    let shadow = c.CreateDropShadow()?;
    shadow.SetMask(l.brush())?;
    shadow.SetBlurRadius(28.0 * k)?;
    shadow.SetOffset(Vector3 { X: 0.0, Y: 10.0 * k, Z: 0.0 })?;
    shadow.SetOpacity(0.40)?;
    l.visual.SetShadow(&shadow)?;

    let v = c.CreateContainerVisual()?;
    v.Children()?.InsertAtTop(&l.visual)?;
    v.SetCenterPoint(Vector3 { X: 0.0, Y: 0.0, Z: 0.0 })?;

    let ease_x = c.CreateCubicBezierEasingFunction(Vector2 { X: 0.16, Y: 0.90 }, Vector2 { X: 0.30, Y: 1.0 })?;
    let ease_y = c.CreateCubicBezierEasingFunction(Vector2 { X: 0.22, Y: 1.02 }, Vector2 { X: 0.36, Y: 1.0 })?;
    let sx0 = (from.w / w).clamp(0.06, 0.95);
    let sy0 = (from.h / h).clamp(0.06, 0.95);
    let anim = |prop: &HSTRING, a0: f32, a1: f32, ease: &CubicBezierEasingFunction| -> Result<()> {
        let a = c.CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrame(0.0, a0)?;
        a.InsertKeyFrameWithEasingFunction(1.0, a1, ease)?;
        a.SetDuration(span(time))?;
        v.StartAnimation(prop, &a)
    };
    anim(h!("Offset.X"), from.x, to.x, &ease_x)?;
    anim(h!("Offset.Y"), from.y, to.y, &ease_y)?;
    anim(h!("Scale.X"), sx0, 1.0, &ease_x)?;
    anim(h!("Scale.Y"), sy0, 1.0, &ease_y)?;

    let op = c.CreateScalarKeyFrameAnimation()?;
    [(0.0, 0.0), (0.14, 0.90), (0.58, 0.72), (1.0, 0.0)].iter().try_for_each(|(t, o)| op.InsertKeyFrame(*t, *o))?;
    op.SetDuration(span(time))?;
    v.StartAnimation(h!("Opacity"), &op)?;
    Ok(v)
}

/// Light that spreads from the point of a click inside a rounded place. Stays for `time`.
pub fn bloom(gfx: &Gfx, r: Rect, radius: f32, at: (f32, f32), col: Color, time: Duration) -> Result<ContainerVisual> {
    let c = &gfx.compositor;
    let spot = c.CreateContainerVisual()?;
    spot.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0.0 })?;
    spot.SetSize(Vector2 { X: r.w, Y: r.h })?;
    let geo = c.CreateRoundedRectangleGeometry()?;
    geo.SetSize(Vector2 { X: r.w, Y: r.h })?;
    let q = radius.min(r.w / 2.0).min(r.h / 2.0);
    geo.SetCornerRadius(Vector2 { X: q, Y: q })?;
    spot.SetClip(&c.CreateGeometricClipWithGeometry(&geo)?)?;
    let (x, y) = (at.0 - r.x, at.1 - r.y);
    // As far as the furthest corner.
    let reach = x.max(r.w - x).hypot(y.max(r.h - y)) * 1.35;
    let v = c.CreateSpriteVisual()?;
    v.SetSize(Vector2 { X: reach * 2.0, Y: reach * 2.0 })?;
    v.SetOffset(Vector3 { X: x - reach, Y: y - reach, Z: 0.0 })?;
    v.SetCenterPoint(Vector3 { X: reach, Y: reach, Z: 0.0 })?;
    v.SetBrush(&light(c, col)?)?;
    spot.Children()?.InsertAtTop(&v)?;
    crate::glass::zoom(&v, Some(0.12), 1.0, time)?;
    shine(&v, &[(0.0, 0.7), (0.15, 1.0), (0.4, 0.75), (1.0, 0.0)], time)?;
    Ok(spot)
}
/// Brightness over time.
fn shine(v: &SpriteVisual, keys: &[(f32, f32)], time: Duration) -> Result<()> {
    let a = v.Compositor()?.CreateScalarKeyFrameAnimation()?;
    keys.iter().try_for_each(|(t, k)| a.InsertKeyFrame(*t, *k))?;
    a.SetDuration(span(time))?;
    v.StartAnimation(h!("Opacity"), &a)
}

/// A glow on the edge of the screen where the pointer touches it.
pub struct Touch {
    pub visual: SpriteVisual,
    size: (f32, f32),
}
impl Touch {
    pub fn new(gfx: &Gfx, size: (f32, f32), col: Color) -> Result<Touch> {
        let c = &gfx.compositor;
        let visual = c.CreateSpriteVisual()?;
        visual.SetSize(Vector2 { X: size.0, Y: size.1 })?;
        visual.SetCenterPoint(Vector3 { X: size.0 / 2.0, Y: size.1 / 2.0, Z: 0.0 })?;
        visual.SetBrush(&light(c, col)?)?;
        visual.SetOpacity(0.0)?;
        Ok(Touch { visual, size })
    }
    pub fn tint(&self, col: Color) -> Result<()> {
        self.visual.SetBrush(&light(&self.visual.Compositor()?, col)?)
    }
    /// Light up around a point and go out again.
    pub fn at(&self, x: f32, y: f32, time: Duration) -> Result<()> {
        if time.is_zero() {
            return Ok(());
        }
        self.visual.SetOffset(Vector3 { X: x - self.size.0 / 2.0, Y: y - self.size.1 / 2.0, Z: 0.0 })?;
        shine(&self.visual, &[(0.0, 0.0), (0.16, 1.0), (1.0, 0.0)], time)?;
        crate::glass::zoom(&self.visual, Some(0.35), 1.0, time)
    }
}
