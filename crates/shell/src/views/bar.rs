//! The bar: the islands and the pill at rest.
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_compose::Align;
use smooth_core::agents::Phase;
use smooth_core::color::{Color, Palette};
use smooth_core::config::{Ai, Count, Detail, DiskShows, Island};
use smooth_core::date::{countdown, minutes, span, Date};
use smooth_core::feeds::Sky;
use smooth_core::i18n::{plural, tr, weekday_short};
use smooth_core::{rect, Rect};

pub const H: f32 = 40.0;
pub const PILL_H: f32 = 46.0;
pub const BAR_W: f32 = 52.0;
pub const SLOT: f32 = 42.0;
/// The sprite of the mark, among those of the apps.
const START: &str = "start:";
/// The picture of a screenshot in the pill.
const SHOT_H: f32 = 34.0;
const SHOT_GAP: f32 = 6.0;
pub const SHOT_ROUND: f32 = 10.0;
pub const CODE_SIZE: (f32, f32) = (400.0, 196.0);

/// Lays things out from left to right. Without a painter it only measures.
struct Flow<'u, 'a, 'p> {
    ui: Option<&'u mut Ui<'a, 'p>>,
    sh: &'u Shared,
    c: Palette,
    x: f32,
    h: f32,
}
impl<'a, 'p> Flow<'_, 'a, 'p> {
    fn add(&mut self, w: f32, f: impl FnOnce(&mut Ui<'a, 'p>, Rect)) {
        let r = rect(self.x, 0.0, w, self.h);
        if let Some(ui) = &mut self.ui {
            f(ui, r);
        }
        self.x += w;
    }
    fn gap(&mut self, w: f32) {
        self.x += w;
    }
    fn text(&mut self, s: &str, size: f32, weight: u16, col: Color) {
        self.sized(s, s, size, weight, col);
    }
    /// Text in the space `like` would take, so that the island does not twitch with every digit.
    fn sized(&mut self, s: &str, like: &str, size: f32, weight: u16, col: Color) {
        let w = self.sh.measure(s, size, weight, None).0.max(self.sh.measure(like, size, weight, None).0).ceil() + 1.0;
        self.add(w, |ui, r| ui.text(s, r, size, weight, col));
    }
    fn icon(&mut self, glyph: char, size: f32, col: Color) {
        self.add(size + 2.0, |ui, r| ui.p.icon(glyph, r, size, col));
    }
}

/// Transient pill states that stay horizontal even on a vertical bar so text and controls remain readable.
pub fn pill_wide(st: &State) -> bool {
    matches!(st.pill(), Pill::Toast | Pill::Volume | Pill::Code | Pill::Shot | Pill::Next(_))
}

/// Lays things out from top to bottom inside a vertical bar column. Without a painter it only measures.
struct VFlow<'u, 'a, 'p> {
    ui: Option<&'u mut Ui<'a, 'p>>,
    c: Palette,
    y: f32,
    w: f32,
}
impl<'a, 'p> VFlow<'_, 'a, 'p> {
    fn add(&mut self, h: f32, f: impl FnOnce(&mut Ui<'a, 'p>, Rect)) {
        let r = rect(0.0, self.y, self.w, h);
        if let Some(ui) = &mut self.ui {
            f(ui, r);
        }
        self.y += h;
    }
    fn gap(&mut self, h: f32) {
        self.y += h;
    }
    fn center(&mut self, s: &str, h: f32, size: f32, weight: u16, col: Color) {
        self.add(h, |ui, r| ui.center(s, r, size, weight, col));
    }
    fn icon(&mut self, glyph: char, h: f32, size: f32, col: Color) {
        self.add(h, |ui, r| ui.p.icon(glyph, r, size, col));
    }
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, i: Island) -> (f32, f32) {
    if st.cfg.bar.edge.vertical() && !(i == Island::Pill && pill_wide(st)) {
        let mut f = VFlow { ui: None, c: st.pal, y: 0.0, w: BAR_W };
        island_v(&mut f, st, ctx, i);
        return (BAR_W, f.y.ceil());
    }
    let h = if i == Island::Pill { pill_height(st) } else { H };
    let mut f = Flow { ui: None, sh, c: st.pal, x: 0.0, h };
    island(&mut f, st, ctx, i);
    (f.x.ceil(), h)
}
pub fn pill_height(st: &State) -> f32 {
    match st.pill() {
        Pill::Toast => 62.0,
        _ => PILL_H,
    }
}
pub fn draw(ui: &mut Ui, i: Island) {
    let (st, ctx, c, area) = (ui.st, ui.ctx, ui.c, ui.p.area());
    let sh = ui.p.shared();
    if let Some(whole) = whole(st, i) {
        let s = ui.spot(area, &whole.0, area.w.min(area.h) / 2.0, whole.1);
        s.alt = Act::Open(What::Menu(Menu::Bar));
        s.detail = detail(st, i);
        s.take = st.shot.map(|s| s.id).filter(|_| i == Island::Pill && st.pill() == Pill::Shot);
        // Without words on it, it says them when pointed at.
        s.tip = (i == Island::Ai && (st.cfg.ai.detail == Detail::Rings || st.cfg.bar.edge.vertical())).then(|| s.detail.clone());
    }
    if st.cfg.bar.edge.vertical() && !(i == Island::Pill && pill_wide(st)) {
        island_v(&mut VFlow { ui: Some(ui), c, y: 0.0, w: area.w }, st, ctx, i);
    } else {
        island(&mut Flow { ui: Some(ui), sh, c, x: 0.0, h: area.h }, st, ctx, i);
    }
}

/// What an island says, in words.
fn detail(st: &State, i: Island) -> String {
    let s = &st.stats;
    match i {
        Island::Memory if s.mem_total > 0 => format!("{}, {}", percent(s.mem_used as f32 / s.mem_total as f32), bytes(s.mem_used)),
        Island::Cpu => percent(s.cpu),
        Island::Disk => s.disks.first().map_or(String::new(), |d| match st.cfg.bar.disk {
            DiskShows::Free => format!("{}: {} {}", d.letter, bytes(d.free), tr("free")),
            DiskShows::Activity => format!("{}: {} {}", d.letter, percent(d.busy), tr("active")),
        }),
        Island::Network => format!("{} {}, {} {}", tr("Download"), speed(s.down), tr("Upload"), speed(s.up)),
        Island::Ai => {
            let all: Vec<_> = on_bar(st).map(|(p, w)| format!("{} {}", p.name, percent(st.cfg.ai.shown(w.used / 100.0)))).collect();
            let what = if st.cfg.ai.count == Count::Left && !all.is_empty() { format!("{} ", tr("Left:")) } else { String::new() };
            what + &all.join(", ")
        }
        Island::ScreenTime => span(st.screen.total(Date::of(st.now))),
        _ => String::new(),
    }
}

/// Islands that are one big button: what they are called and what they open.
fn whole(st: &State, i: Island) -> Option<(String, Act)> {
    let w = |s: &'static str| Some((tr(s).to_string(), Act::Toggle(What::Widget(i))));
    match i {
        Island::Pill => Some(match st.pill() {
            Pill::Toast => {
                let t = st.toast.as_ref()?;
                (
                    format!("{}: {}. {}", t.note.app, t.note.title, t.note.body),
                    match &t.to {
                        To::Sender => Act::NoteOpen(t.note.id),
                        To::Thread(id) => Act::Agent(id.clone()),
                        To::Update => Act::Open(What::Update),
                    },
                )
            }
            Pill::Agents => match st.busy_agents()[..] {
                [a] => (format!("{}: {}", a.title, doing(a.phase)), Act::Agent(a.id.clone())),
                _ => ("T3 Code".into(), st.t3().map_or(Act::Toggle(What::Home), |a| Act::App(a.id.clone()))),
            },
            Pill::Shot => (tr("Screenshot").into(), Act::Open(What::Shot)),
            Pill::Code => (format!("{}: {}", tr("Copy"), st.code.as_ref()?.digits), Act::CopyCode),
            Pill::Media => (st.track.as_ref().map(|t| format!("{} – {}", t.title, t.artist))?, Act::Toggle(What::Home)),
            _ => (tr("Home").to_string(), Act::Toggle(What::Home)),
        }),
        Island::Memory => w("Memory"),
        Island::Cpu => w("Processor"),
        Island::Disk => w("Disks"),
        Island::Network => w("Network"),
        Island::Ai => w("AI limits"),
        Island::Github => w("GitHub"),
        Island::ScreenTime => w("Screen time"),
        Island::Wallpaper => w("Wallpaper"),
        Island::Status | Island::Apps | Island::Tray => None,
    }
}

/// The AI accounts on the bar, each with the limit that stands for it.
fn on_bar(st: &State) -> impl Iterator<Item = (&smooth_core::usage::Plan, smooth_core::usage::Window)> {
    let seats = smooth_core::usage::seats(&st.cfg.ai, &st.accounts);
    st.accounts.iter().zip(seats).filter(|x| x.1 == smooth_core::config::Seat::Bar).filter_map(|(p, _)| Some((p, p.main(st.cfg.ai.number, utc(st))?)))
}

pub fn percent(v: f32) -> String {
    format!("{}%", (v.clamp(0.0, 1.0) * 100.0).round() as u32)
}
pub fn load_color(c: &Palette, v: f32) -> Color {
    if v > 0.92 {
        c.bad
    } else if v > 0.8 {
        c.warn
    } else {
        c.accent
    }
}
/// The empty part next to it. That is all there is to see of a limit with nothing left, so it has to say so.
pub fn load_track(c: &Palette, v: f32) -> Color {
    if v > 0.8 {
        load_color(c, v).alpha(0.3)
    } else {
        c.track
    }
}
/// How far a limit is used, in words.
pub fn limit(ai: &Ai, used: f32) -> String {
    let p = percent(ai.shown(used / 100.0));
    match ai.count {
        Count::Left => tr("{} left").replace("{}", &p),
        Count::Used => p,
    }
}
pub fn speed(v: f64) -> String {
    format!("{}/s", bytes(v as u64))
}

fn gauge(f: &mut Flow, v: f32, glyph: char) {
    let c = f.c;
    f.add(24.0, |ui, r| {
        ui.p.ring(r.cx(), r.cy(), 11.0, 2.4, v, load_color(&c, v), c.track);
        ui.p.icon(glyph, r, 10.0, c.dim);
    });
}

pub fn sky_glyph(s: Sky, day: bool) -> &'static str {
    match s {
        Sky::Clear if day => "☀️",
        Sky::Clear => "🌙",
        Sky::Partly if day => "⛅",
        Sky::Partly | Sky::Cloudy => "☁️",
        Sky::Fog => "🌫️",
        Sky::Rain => "🌧️",
        Sky::Snow => "🌨️",
        Sky::Storm => "⛈️",
    }
}
pub fn degrees(st: &State, t: f32) -> String {
    let t = if st.cfg.weather.units == smooth_core::config::Units::Fahrenheit { t * 1.8 + 32.0 } else { t };
    format!("{}°", t.round() as i32)
}
pub fn net_glyph(st: &State) -> char {
    let n = &st.net;
    if n.name.is_empty() {
        g::OFFLINE
    } else if n.wireless {
        g::WIFI[n.bars.min(4) as usize]
    } else {
        g::ETHERNET
    }
}
pub fn volume_glyph(st: &State) -> char {
    let s = &st.sound;
    match (s.volume * 100.0) as u32 {
        _ if s.muted => g::MUTE,
        0 => g::VOLUME[0],
        1..=33 => g::VOLUME[1],
        34..=66 => g::VOLUME[2],
        _ => g::VOLUME[3],
    }
}
pub fn battery_glyph(b: &smooth_platform::power::Battery) -> char {
    let i = (b.percent as usize + 5) / 10;
    if b.plugged {
        g::CHARGING[i.min(10)]
    } else {
        g::BATTERY[i.min(10)]
    }
}

fn pinned_tray(st: &State) -> impl Iterator<Item = usize> + '_ {
    st.cfg.bar.tray_pins.iter().filter_map(|key| st.tray.iter().position(|t| t.available() && t.pin_key == *key))
}

fn tray(f: &mut Flow, st: &State, ctx: Ctx) {
    let pins: Vec<_> = pinned_tray(st).collect();
    if pins.is_empty() {
        return;
    }
    let slots = ((ctx.w * 0.18 / 32.0) as usize).max(2);
    let visible = if pins.len() > slots { slots - 1 } else { pins.len() };
    f.gap(5.0);
    for &i in &pins[..visible] {
        f.add(32.0, |ui, r| super::quick::tray_icon(ui, i, r.center(32.0, 32.0)));
    }
    if visible < pins.len() {
        f.add(36.0, |ui, r| {
            let q = r.center(36.0, 32.0);
            ui.center(&format!("+{}", pins.len() - visible), q, 12.0, 600, ui.c.dim);
            ui.spot(q, tr("In the background"), 11.0, Act::Open(What::Quick(Quick::Main)));
        });
    }
    f.gap(5.0);
}

fn island(f: &mut Flow, st: &State, ctx: Ctx, i: Island) {
    let c = f.c;
    let day = Date::of(st.now);
    match i {
        Island::Pill => return pill(f, st),
        Island::Apps => return apps(f, st, ctx),
        Island::Tray => return tray(f, st, ctx),
        Island::Status => {
            f.gap(6.0);
            let chunk = |f: &mut Flow, label: &str, detail: String, act: Act, draw: &mut dyn FnMut(&mut Flow)| {
                let from = f.x;
                // The clickable area goes under what is drawn, so reserve it first.
                f.gap(9.0);
                draw(f);
                f.gap(9.0);
                let r = rect(from, 4.0, f.x - from, f.h - 8.0);
                if let Some(ui) = &mut f.ui {
                    let s = ui.spot(r, label, 16.0, act);
                    s.alt = Act::Open(What::Menu(Menu::Bar));
                    s.detail = detail;
                }
            };
            if let Some(w) = &st.weather {
                chunk(f, tr("Weather"), degrees(st, w.temp), Act::Toggle(What::Weather), &mut |f| {
                    f.text(sky_glyph(w.sky, w.day), 14.0, 400, c.text);
                    f.gap(5.0);
                    f.text(&degrees(st, w.temp), 13.0, 600, c.text);
                });
            }
            let now = format!("{}, {}", if st.net.name.is_empty() { tr("Not connected") } else { &st.net.name }, percent(st.sound.volume));
            chunk(f, tr("Quick settings"), now, Act::Toggle(What::Quick(Quick::Main)), &mut |f| {
                if !st.in_use.microphone.is_empty() {
                    f.icon(g::MIC, 13.0, c.warn);
                    f.gap(7.0);
                }
                if !st.in_use.camera.is_empty() {
                    f.icon(g::CAMERA, 13.0, c.good);
                    f.gap(7.0);
                }
                if !st.lang.0.is_empty() {
                    f.sized(&st.lang.0, "RU", 12.0, 600, c.accent);
                    f.gap(8.0);
                }
                f.icon(net_glyph(st), 15.0, if st.net.online { c.text } else { c.dim });
                f.gap(8.0);
                f.icon(volume_glyph(st), 15.0, if st.sound.muted { c.dim } else { c.text });
                if let Some(b) = &st.battery {
                    f.gap(8.0);
                    f.icon(battery_glyph(b), 17.0, if b.percent <= 10 && !b.plugged { c.bad } else { c.text });
                    f.gap(3.0);
                    f.sized(&format!("{}%", b.percent), "88%", 12.5, 400, c.dim);
                }
            });
            let now = smooth_core::i18n::long_date(day) + ", " + &st.clock(minutes(st.now));
            chunk(f, tr("Home"), now, Act::Toggle(What::Home), &mut |f| {
                f.text(&format!("{} {}", weekday_short(day.weekday()), day.d), 13.0, 400, c.dim);
                f.gap(7.0);
                f.sized(&st.clock(minutes(st.now)), &st.clock(20 * 60), 13.5, 600, c.text);
            });
            f.gap(6.0);
            return;
        }
        _ => {}
    }
    f.gap(10.0);
    match i {
        Island::Memory => {
            let s = &st.stats;
            let v = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 } else { 0.0 };
            gauge(f, v, g::MEMORY);
            f.gap(8.0);
            f.sized(&percent(v), "88%", 13.0, 600, c.text);
            f.gap(6.0);
            f.sized(&bytes(s.mem_used), &bytes(s.mem_total), 12.5, 400, c.dim);
        }
        Island::Cpu => {
            let v = st.stats.cpu;
            f.icon(g::CPU, 15.0, c.dim);
            f.gap(7.0);
            f.sized(&percent(v), "88%", 13.0, 600, c.text);
            f.gap(8.0);
            f.add(52.0, |ui, r| {
                let mut h: Vec<f32> = st.cpu.iter().copied().collect();
                while h.len() < 30 {
                    h.insert(0, 0.0);
                }
                ui.p.chart(rect(r.x, 11.0, r.w, r.h - 22.0), &h[h.len() - 30..], 1.6, load_color(&c, v), true);
            });
        }
        Island::Disk => {
            let d = st.stats.disks.first().cloned().unwrap_or_default();
            match st.cfg.bar.disk {
                DiskShows::Free => {
                    let v = if d.total > 0 { 1.0 - d.free as f32 / d.total as f32 } else { 0.0 };
                    gauge(f, v, g::DISK);
                    f.gap(8.0);
                    f.text(&bytes(d.free), 13.0, 600, c.text);
                    f.gap(5.0);
                    f.text(tr("free"), 12.5, 400, c.dim);
                }
                DiskShows::Activity => {
                    gauge(f, d.busy, g::DISK);
                    f.gap(8.0);
                    f.sized(&percent(d.busy), "88%", 13.0, 600, c.text);
                }
            }
        }
        Island::Network => {
            for (glyph, v) in [('↓', st.stats.down), ('↑', st.stats.up)] {
                f.text(&glyph.to_string(), 13.0, 600, c.accent);
                f.gap(4.0);
                f.sized(&speed(v), "88.8 MB/s", 12.5, 400, c.text);
                f.gap(if glyph == '↓' { 8.0 } else { 0.0 });
            }
        }
        Island::Ai => {
            let mut any = false;
            let cfg = &st.cfg.ai;
            if cfg.detail == Detail::Rings && on_bar(st).next().is_some() {
                // One small thing, quiet until a limit is nearly used up. The rest is a click away.
                f.x = (f.h - 24.0) / 2.0;
                f.add(24.0, |ui, r| {
                    for (i, (_, w)) in on_bar(st).take(3).enumerate() {
                        let v = w.used / 100.0;
                        ui.p.ring(r.cx(), r.cy(), 10.6 - 3.7 * i as f32, 2.3, cfg.shown(v), if v > 0.8 { load_color(&c, v) } else { c.dim }, load_track(&c, v));
                    }
                });
                f.x += (f.h - 24.0) / 2.0;
                return;
            }
            for (p, w) in on_bar(st) {
                let v = w.used / 100.0;
                let shown = cfg.shown(v);
                f.gap(if any { 12.0 } else { 0.0 });
                any = true;
                f.add(20.0, |ui, r| ui.p.ring(r.cx(), r.cy(), 8.5, 3.0, shown, load_color(&c, v), load_track(&c, v)));
                f.gap(7.0);
                if cfg.detail == Detail::Names {
                    f.text(&p.name, 12.5, 400, c.dim);
                    f.gap(5.0);
                }
                f.sized(&percent(shown), "88%", 13.0, 600, c.text);
            }
            if !any {
                f.icon(g::BOLT, 14.0, c.dim);
                f.gap(7.0);
                f.text(tr("AI limits"), 12.5, 400, c.dim);
            }
        }
        Island::Github => {
            let today = st.github.iter().find(|d| d.0 == day).map_or(0, |d| d.2);
            f.icon(g::CODE, 14.0, c.dim);
            f.gap(8.0);
            f.text(&today.to_string(), 13.0, 600, c.text);
            f.gap(5.0);
            f.text(tr("today"), 12.5, 400, c.dim);
            f.gap(9.0);
            for i in (0..7).rev() {
                let level = st.github.iter().find(|d| d.0 == day.add(-i)).map_or(0, |d| d.1);
                f.add(10.0, |ui, r| ui.p.fill(r.center(10.0, 10.0), 3.0, level_color(&c, level)));
                f.gap(if i > 0 { 3.0 } else { 0.0 });
            }
        }
        Island::ScreenTime => {
            for (id, _) in st.screen.top(day, 3) {
                f.add(20.0, |ui, r| ui.picture(&IconRef::App(id), r.center(20.0, 20.0)));
                f.gap(3.0);
            }
            f.gap(5.0);
            f.text(&span(st.screen.total(day)), 13.0, 600, c.text);
        }
        Island::Wallpaper => {
            f.x = 5.0;
            f.add(74.0, |ui, r| {
                let r = r.inset(0.0, 5.0);
                match &st.wallpaper {
                    Some(b) => ui.p.image(b, r, r.h / 2.0, 1.0),
                    None => ui.p.fill(r, r.h / 2.0, c.track),
                }
            });
            f.gap(5.0);
            return;
        }
        _ => {}
    }
    f.gap(14.0);
}

/// Seconds since 1970 in UTC; the state keeps local time.
pub fn utc(_: &State) -> i64 {
    smooth_platform::util::now()
}
pub fn level_color(c: &Palette, level: u8) -> Color {
    match level {
        0 => c.track,
        n => c.accent.alpha([0.35, 0.55, 0.78, 1.0][(n as usize - 1).min(3)]),
    }
}

fn apps(f: &mut Flow, st: &State, ctx: Ctx) {
    let c = f.c;
    let icon = st.cfg.bar.icon_size;
    f.gap(5.0);
    f.add(SLOT, |ui, r| {
        let a = r.center(36.0, 32.0);
        let mark = if st.cfg.look.ascii { Drawn::AsciiMark } else { Drawn::Mark };
        ui.out.sprites.push(Sprite { key: START.into(), r: a.center(icon, icon), draw: mark, magnify: true });
        let s = ui.spot(a, tr("Start"), if st.cfg.look.ascii { 8.0 } else { 11.0 }, Act::Toggle(What::Start));
        s.alt = Act::Open(What::Menu(Menu::Power));
        s.pic = Some(START.into());
    });
    let tasks = st.tasks_on(ctx.monitor);
    let n = tasks.len().min(ctx.apps);
    for t in &tasks[..n] {
        f.add(SLOT, |ui, r| {
            let name = st.app_name(&t.id);
            let on = t.windows.contains(&st.active);
            let alert = st.alert(t);
            let open = if t.windows.is_empty() { String::new() } else { format!(", {}", plural(t.windows.len() as u64, "window", "windows", ["okno", "okna", "okien"])) };
            let s = ui.spot(r.center(38.0, 34.0), &format!("{name}{open}"), 11.0, Act::App(t.id.clone()));
            s.alt = Act::Open(What::Menu(Menu::App(t.id.clone())));
            s.tip = Some(name.clone());
            s.drag = Some(t.id.clone());
            s.pic = s.drag.clone();
            let icon = rect(r.cx() - icon / 2.0, r.cy() - icon / 2.0 - 1.0, icon, icon);
            let key = st.cfg.bar.icons.get(&t.id).unwrap_or(&t.id);
            let draw = match ui.st.icon(key) {
                Some(b) => Drawn::Icon(b, 1.0),
                None => Drawn::Letter(name),
            };
            ui.out.sprites.push(Sprite { key: t.id.clone(), r: icon, draw, magnify: true });
            if !t.windows.is_empty() {
                let w = if on {
                    16.0
                } else if t.windows.len() > 1 {
                    9.0
                } else {
                    4.0
                };
                let col = if alert {
                    c.warn
                } else if on {
                    c.accent
                } else {
                    c.faint
                };
                ui.out.sprites.push(Sprite { key: format!("dot:{}", t.id), r: rect(r.cx() - w / 2.0, r.bottom() - 6.0, w, 3.4), draw: Drawn::Dot(col), magnify: false });
            }
        });
    }
    if n < tasks.len() {
        f.add(SLOT, |ui, r| {
            let alert = tasks[n..].iter().any(|t| st.alert(t));
            ui.p.icon(g::MORE, r, 16.0, if alert { c.warn } else { c.dim });
            ui.spot(r.center(36.0, 32.0), tr("More apps"), 11.0, Act::Toggle(What::Widget(Island::Apps)));
        });
    }
    f.gap(5.0);
}

/// What an agent is up to.
pub fn doing(p: Phase) -> &'static str {
    match p {
        Phase::Question => tr("Waiting for your answer"),
        Phase::Approval => tr("Waiting for your permission"),
        Phase::Failed => tr("Stopped by an error"),
        Phase::Done => tr("Finished"),
        Phase::Working | Phase::Idle => tr("At work"),
    }
}
pub fn greeting(st: &State) -> String {
    let hello = match minutes(st.now) / 60 {
        5..=11 => tr("Good morning"),
        12..=17 => tr("Good afternoon"),
        18..=22 => tr("Good evening"),
        _ => tr("Good night"),
    };
    let name = if st.cfg.general.name.is_empty() { st.user.split(' ').next().unwrap_or("") } else { &st.cfg.general.name };
    if name.is_empty() {
        hello.into()
    } else {
        format!("{hello}, {name}")
    }
}
/// The colour of the album cover, if that is wanted and there is one.
pub fn music_color(st: &State) -> Color {
    st.cover.as_ref().and_then(|c| c.2).filter(|_| st.cfg.look.album_colour).unwrap_or(st.pal.accent)
}

/// Where the picture of a screenshot sits in the pill.
pub fn shot_place(st: &State) -> Option<Rect> {
    let p = st.stash.get(st.shot?.id)?.picture?;
    let w = (SHOT_H * p.w as f32 / p.h.max(1) as f32).clamp(SHOT_H, 64.0).round();
    Some(rect(SHOT_GAP, (PILL_H - SHOT_H) / 2.0, w, SHOT_H))
}

fn pill(f: &mut Flow, st: &State) {
    let c = f.c;
    match st.pill() {
        Pill::Idle => {
            f.gap(18.0);
            f.add(8.0, |ui, r| ui.p.circle(r.cx(), r.cy(), 3.5, c.accent));
            f.gap(9.0);
            f.text(&greeting(st), 13.5, 600, c.text);
            f.gap(20.0);
        }
        Pill::Agents => {
            let list = st.busy_agents();
            let Some(a) = list.first() else { return };
            let waits = a.phase.waits();
            f.gap(11.0);
            f.add(26.0, |ui, r| match st.t3() {
                Some(a) => ui.picture(&IconRef::App(a.id.clone()), r.center(26.0, 26.0)),
                None => ui.p.icon(g::CODE, r, 16.0, c.dim),
            });
            f.gap(10.0);
            let n = list.len() as u64;
            let title = match n {
                1 => a.title.clone(),
                _ if waits => plural(n, "agent waits for you", "agents wait for you", ["agent czeka na Ciebie", "agenci czekają na Ciebie", "agentów czeka na Ciebie"]),
                _ => plural(n, "agent at work", "agents at work", ["agent pracuje", "agenci pracują", "agentów pracuje"]),
            };
            let w = f.sh.measure(&title, 13.0, 600, None).0.ceil() + 2.0;
            f.add(w.clamp(60.0, 230.0), |ui, r| {
                if n > 1 {
                    return ui.text(&title, r, 13.0, 600, if waits { c.warn } else { c.text });
                }
                ui.text(&title, rect(r.x, 6.0, r.w, 18.0), 13.0, 600, c.text);
                ui.text(doing(a.phase), rect(r.x, 23.0, r.w, 16.0), 11.5, 400, if waits { c.warn } else { c.dim });
            });
            f.gap(18.0);
        }
        Pill::Media => {
            let Some(t) = &st.track else { return };
            f.gap(8.0);
            f.add(30.0, |ui, r| {
                let r = r.center(30.0, 30.0);
                match &st.cover {
                    Some(k) => ui.p.image(&k.1, r, 9.0, 1.0),
                    None => ui.picture(&IconRef::App(t.app.clone()), r),
                }
            });
            f.gap(10.0);
            let w = f.sh.measure(&t.title, 13.0, 600, None).0.max(f.sh.measure(&t.artist, 11.5, 400, None).0).ceil() + 2.0;
            let shown = w.clamp(60.0, 210.0);
            f.add(shown, |ui, r| {
                let full = ui.p.measure(&t.title, 13.0, 600);
                let (title, artist) = if t.artist.is_empty() { (r, None) } else { (rect(r.x, 6.0, r.w, 18.0), Some(rect(r.x, 23.0, r.w, 16.0))) };
                let style = Ui::style(13.0, 600, c.text, Align::Left);
                if full > r.w && st.cfg.look.marquee && st.look.animations {
                    ui.out.marquee = Some((title, t.title.clone(), style));
                } else {
                    ui.p.text(&t.title, title, style);
                }
                if let Some(a) = artist {
                    ui.text(&t.artist, a, 11.5, 400, c.dim);
                }
            });
            f.gap(14.0);
            f.add(26.0, |ui, r| ui.out.wave = Some((r.center(26.0, 20.0), music_color(st))));
            f.gap(16.0);
        }
        Pill::Timer => {
            let Some(t) = &st.timer else { return };
            let left = t.left().as_secs_f32();
            f.gap(10.0);
            f.add(28.0, |ui, r| {
                ui.p.ring(r.cx(), r.cy(), 12.0, 3.0, left / t.total.max(1) as f32, c.accent, c.track);
                ui.p.icon(if t.focus { g::FOCUS } else { g::TIMER }, r, 11.0, c.dim);
            });
            f.gap(10.0);
            f.sized(&countdown(left.ceil() as i64), &countdown(t.total), 15.0, 600, c.text);
            f.gap(8.0);
            f.text(
                if t.paused.is_some() {
                    tr("Paused")
                } else if t.focus {
                    tr("Focus")
                } else {
                    tr("Timer")
                },
                12.5,
                400,
                c.dim,
            );
            f.gap(10.0);
            f.add(30.0, |ui, r| {
                let r = r.center(30.0, 30.0);
                let (gl, l) = if t.paused.is_some() { (g::PLAY, tr("Resume")) } else { (g::PAUSE, tr("Pause")) };
                ui.icon_button(r, gl, l, Act::TimerPause);
            });
            f.gap(8.0);
        }
        Pill::Toast => {
            let Some(Toast { note: n, .. }) = &st.toast else { return };
            f.gap(16.0);
            f.add(32.0, |ui, r| match smooth_core::color::Color::parse(&n.body) {
                _ if !n.aumid.is_empty() || n.face.is_some() => ui.sender(n, r.center(34.0, 34.0)),
                Some(picked) => ui.p.fill(r.center(30.0, 30.0), 9.0, picked),
                None if n.app == smooth_core::APP => super::welcome::mark(ui, r.center(26.0, 26.0)),
                None => ui.p.icon(g::BELL, r, 20.0, c.dim),
            });
            f.gap(13.0);
            let body = n.body.replace('\n', " · ");
            let w = f.sh.measure(&n.title, 13.5, 600, None).0.max(f.sh.measure(&body, 12.5, 400, None).0).clamp(150.0, 330.0).ceil() + 2.0;
            f.add(w, |ui, r| {
                ui.text(if n.title.is_empty() { &n.app } else { &n.title }, rect(r.x, 11.0, r.w, 20.0), 13.5, 600, c.text);
                ui.text(if body.is_empty() { &n.app } else { &body }, rect(r.x, 31.0, r.w, 18.0), 12.5, 400, c.dim);
            });
            f.gap(8.0);
            f.add(30.0, |ui, r| {
                ui.icon_button(r.center(28.0, 28.0), g::CLOSE, tr("Dismiss"), Act::NoteDismiss(n.id));
            });
            f.gap(12.0);
        }
        Pill::Shot => {
            let Some((shot, item, place)) = st.shot.and_then(|s| Some((s, st.stash.get(s.id)?, shot_place(st)?))) else { return };
            f.gap(SHOT_GAP);
            f.add(place.w, |ui, r| {
                let r = r.center(place.w, place.h);
                match item.face().and_then(|p| st.icon(&format!("{}{p}", crate::icons::BIG))) {
                    Some(b) if !shot.away => {
                        ui.p.image(&b, r, SHOT_ROUND, 1.0);
                        ui.p.stroke(r, SHOT_ROUND, 1.0, c.line);
                    }
                    // Its place, until it is there.
                    _ => ui.p.fill(r, SHOT_ROUND, c.track),
                }
            });
            f.gap(11.0);
            let (title, sub) = (tr("Screenshot"), tr("Drag it anywhere"));
            let w = f.sh.measure(title, 13.0, 600, None).0.max(f.sh.measure(sub, 11.5, 400, None).0).ceil() + 2.0;
            f.add(w, |ui, r| {
                ui.text(title, rect(r.x, 6.0, r.w, 18.0), 13.0, 600, c.text);
                ui.text(sub, rect(r.x, 23.0, r.w, 16.0), 11.5, 400, c.dim);
            });
            f.gap(20.0);
        }
        Pill::Code => {
            let Some(k) = &st.code else { return };
            f.gap(18.0);
            f.icon(g::KEY, 14.0, c.dim);
            f.gap(9.0);
            f.text(&spaced(&k.digits), 16.0, 600, c.text);
            f.gap(10.0);
            f.icon(if k.copied { g::CHECK } else { g::COPY }, 14.0, if k.copied { c.good } else { c.dim });
            f.gap(18.0);
        }
        Pill::Volume => {
            let v = if st.sound.muted { 0.0 } else { st.sound.volume };
            f.gap(16.0);
            f.icon(volume_glyph(st), 16.0, c.text);
            f.gap(12.0);
            if st.cfg.look.ascii {
                let n = 12usize;
                let filled = ((v * n as f32).round() as usize).min(n);
                let on: String = "═".repeat(filled);
                let off: String = "─".repeat(n - filled);
                f.add(118.0, |ui, r| {
                    let w_on = if filled == 0 { 0.0 } else { (r.w * filled as f32 / n as f32).round() };
                    if filled > 0 {
                        ui.text(&on, rect(r.x, r.y, w_on + 2.0, r.h), 13.0, 600, c.accent);
                    }
                    if filled < n {
                        ui.text(&off, rect(r.x + w_on, r.y, r.w - w_on + 2.0, r.h), 13.0, 400, c.faint);
                    }
                });
            } else {
                f.add(130.0, |ui, r| {
                    let b = rect(r.x, r.cy() - 3.0, r.w, 6.0);
                    ui.p.fill(b, 3.0, c.track);
                    ui.p.fill(rect(b.x, b.y, (b.w * v).max(if v > 0.0 { 6.0 } else { 0.0 }), b.h), 3.0, c.accent);
                });
            }
            f.gap(12.0);
            f.sized(&percent(v), "100%", 13.0, 600, c.text);
            f.gap(16.0);
        }
        Pill::Next(i) => {
            let e = &st.events[i];
            let min = (e.start - st.now + 59) / 60;
            f.gap(16.0);
            f.icon(g::CALENDAR, 15.0, c.accent);
            f.gap(10.0);
            let w = f.sh.measure(&e.title, 13.0, 600, None).0.min(210.0).ceil() + 1.0;
            f.add(w, |ui, r| ui.text(&e.title, r, 13.0, 600, c.text));
            f.gap(8.0);
            f.text(&if min > 0 { format!("{} {min} min", tr("in")) } else { tr("now").to_string() }, 12.5, 400, c.dim);
            f.gap(18.0);
        }
    }
}

/// `482913` → `482 913`.
pub fn spaced(d: &str) -> String {
    let n = d.chars().count();
    if n < 5 || d.contains(['-', ' ']) {
        return d.into();
    }
    d.chars().take(n / 2).chain([' ']).chain(d.chars().skip(n / 2)).collect()
}

/// A one-time code from a notification.
pub fn code(ui: &mut Ui) {
    let Some(k) = &ui.st.code else { return };
    let c = ui.c;
    let mut a = ui.p.area().inset(22.0, 20.0);
    let mut head = a.cut_top(22.0);
    ui.icon_button(head.cut_right(24.0), g::CLOSE, tr("Close"), Act::Close);
    ui.p.icon(g::KEY, head.cut_left(18.0), 14.0, c.dim);
    head.cut_left(8.0);
    ui.text(&format!("{} {}", tr("Code from"), k.from), head, 13.0, 400, c.dim);
    a.cut_top(16.0);
    let row = a.cut_top(60.0);
    let n = k.digits.chars().count();
    let half = if n >= 5 { n / 2 } else { n };
    let (w, gap, mid) = (((row.w - 16.0) / n as f32 - 6.0).min(48.0), 6.0, 14.0);
    let total = n as f32 * w + (n as f32 - 1.0) * gap + if half < n { mid - gap } else { 0.0 };
    let mut x = row.cx() - total / 2.0;
    for (i, ch) in k.digits.chars().enumerate() {
        let r = rect(x, row.y, w, row.h);
        ui.p.fill(r, 13.0, if k.copied { c.good.alpha(0.22) } else { c.card });
        ui.center(&ch.to_string(), r, 28.0, 600, if k.copied { c.good } else { c.text });
        x += w + if i + 1 == half { mid } else { gap };
    }
    let b = a.cut_bottom(38.0);
    let (gl, l) = if k.copied { (g::CHECK, tr("Copied")) } else { (g::COPY, tr("Copy")) };
    ui.button(b, Some(gl), l, if k.copied { Kind::Normal } else { Kind::Primary }, Act::CopyCode);
}

fn gauge_v(f: &mut VFlow, v: f32, glyph: char) {
    let c = f.c;
    f.add(26.0, |ui, r| {
        ui.p.ring(r.cx(), r.cy(), 11.0, 2.4, v, load_color(&c, v), c.track);
        ui.p.icon(glyph, r, 10.0, c.dim);
    });
}

fn tray_v(f: &mut VFlow, st: &State, ctx: Ctx) {
    let pins: Vec<_> = pinned_tray(st).collect();
    if pins.is_empty() {
        return;
    }
    let slots = ((ctx.h * 0.18 / 32.0) as usize).max(2);
    let visible = if pins.len() > slots { slots - 1 } else { pins.len() };
    f.gap(5.0);
    for &i in &pins[..visible] {
        f.add(32.0, |ui, r| super::quick::tray_icon(ui, i, r.center(32.0, 32.0)));
    }
    if visible < pins.len() {
        f.add(32.0, |ui, r| {
            let q = r.center(36.0, 30.0);
            ui.center(&format!("+{}", pins.len() - visible), q, 11.5, 600, ui.c.dim);
            ui.spot(q, tr("In the background"), 11.0, Act::Open(What::Quick(Quick::Main)));
        });
    }
    f.gap(5.0);
}

fn braille_meter(levels: &[f32; 5]) -> String {
    const DOTS: [char; 5] = ['⠀', '⣀', '⣤', '⣶', '⣿'];
    levels.iter().take(4).map(|&v| DOTS[((v.clamp(0.0, 1.0) * 4.0).round() as usize).min(4)]).collect()
}

fn apps_v(f: &mut VFlow, st: &State, ctx: Ctx) {
    let c = f.c;
    let ascii = st.cfg.look.ascii;
    let rad = if ascii { 8.0 } else { 11.0 };
    let icon = st.cfg.bar.icon_size;
    f.gap(5.0);
    f.add(SLOT, |ui, r| {
        let a = r.center(36.0, 34.0);
        let mark = if ascii { Drawn::AsciiMark } else { Drawn::Mark };
        ui.out.sprites.push(Sprite { key: START.into(), r: a.center(icon, icon), draw: mark, magnify: true });
        let s = ui.spot(a, tr("Start"), rad, Act::Toggle(What::Start));
        s.alt = Act::Open(What::Menu(Menu::Power));
        s.pic = Some(START.into());
    });
    if ascii {
        f.add(7.0, |ui, r| {
            ui.p.fill(rect(r.cx() - 12.0, r.cy() - 0.5, 24.0, 1.0), 0.5, c.line);
        });
    }
    let tasks = st.tasks_on(ctx.monitor);
    let n = tasks.len().min(ctx.apps);
    for t in &tasks[..n] {
        f.add(SLOT, |ui, r| {
            let name = st.app_name(&t.id);
            let on = t.windows.contains(&st.active);
            let alert = st.alert(t);
            let open = if t.windows.is_empty() { String::new() } else { format!(", {}", plural(t.windows.len() as u64, "window", "windows", ["okno", "okna", "okien"])) };
            let s = ui.spot(r.center(38.0, 34.0), &format!("{name}{open}"), rad, Act::App(t.id.clone()));
            s.alt = Act::Open(What::Menu(Menu::App(t.id.clone())));
            s.tip = Some(name.clone());
            s.drag = Some(t.id.clone());
            s.pic = s.drag.clone();
            let icon_r = rect(r.cx() - icon / 2.0 + 1.0, r.cy() - icon / 2.0, icon, icon);
            let key = st.cfg.bar.icons.get(&t.id).unwrap_or(&t.id);
            let draw = match ui.st.icon(key) {
                Some(b) => Drawn::Icon(b, 1.0),
                None => Drawn::Letter(name),
            };
            ui.out.sprites.push(Sprite { key: t.id.clone(), r: icon_r, draw, magnify: true });
            if !t.windows.is_empty() {
                let h = if on {
                    16.0
                } else if t.windows.len() > 1 {
                    9.0
                } else {
                    4.0
                };
                let col = if alert {
                    c.warn
                } else if on {
                    c.accent
                } else {
                    c.faint
                };
                let w = if ascii { 3.0 } else { 3.4 };
                ui.out.sprites.push(Sprite { key: format!("dot:{}", t.id), r: rect(r.x + 3.0, r.cy() - h / 2.0, w, h), draw: Drawn::Dot(col), magnify: false });
            }
        });
    }
    if n < tasks.len() {
        f.add(SLOT, |ui, r| {
            let alert = tasks[n..].iter().any(|t| st.alert(t));
            ui.p.icon(g::MORE, r, 16.0, if alert { c.warn } else { c.dim });
            ui.spot(r.center(36.0, 32.0), tr("More apps"), rad, Act::Toggle(What::Widget(Island::Apps)));
        });
    }
    f.gap(5.0);
}

fn pill_v(f: &mut VFlow, st: &State) {
    let c = f.c;
    let ascii = st.cfg.look.ascii;
    match st.pill() {
        Pill::Idle => {
            f.add(44.0, |ui, r| {
                if ascii {
                    ui.p.ring(r.cx(), r.cy(), 10.0, 1.2, 1.0, c.line, c.line);
                    ui.p.circle(r.cx(), r.cy(), 3.2, c.accent);
                } else {
                    ui.p.ring(r.cx(), r.cy(), 10.5, 2.0, 1.0, c.track, c.track);
                    ui.p.circle(r.cx(), r.cy(), 4.0, c.accent);
                }
            });
        }
        Pill::Agents => {
            let list = st.busy_agents();
            let Some(a) = list.first() else { return };
            let waits = a.phase.waits();
            f.add(46.0, |ui, r| {
                match st.t3() {
                    Some(app) => ui.picture(&IconRef::App(app.id.clone()), r.center(26.0, 26.0)),
                    None => ui.p.icon(g::CODE, r, 16.0, c.dim),
                }
                if waits {
                    ui.p.circle(r.right() - 10.0, r.y + 10.0, 3.5, c.warn);
                }
            });
        }
        Pill::Media => {
            let Some(t) = &st.track else { return };
            if ascii {
                f.gap(6.0);
                f.add(30.0, |ui, r| {
                    let pic = r.center(30.0, 30.0);
                    match &st.cover {
                        Some(k) => ui.p.image(&k.1, pic, 7.0, 1.0),
                        None => ui.picture(&IconRef::App(t.app.clone()), pic),
                    }
                });
                let wave = if st.levels.iter().any(|&l| l > 0.02) { braille_meter(&st.levels) } else { "⣀⣤⣶⣤".into() };
                f.center(&wave, 14.0, 10.0, 500, music_color(st));
                f.gap(4.0);
            } else {
                f.add(48.0, |ui, r| {
                    let pic = r.center(32.0, 32.0);
                    match &st.cover {
                        Some(k) => ui.p.image(&k.1, pic, 9.0, 1.0),
                        None => ui.picture(&IconRef::App(t.app.clone()), pic),
                    }
                    ui.p.circle(r.cx(), r.bottom() - 4.5, 2.2, music_color(st));
                });
            }
        }
        Pill::Timer => {
            let Some(t) = &st.timer else { return };
            let left = t.left().as_secs_f32();
            f.gap(6.0);
            f.add(28.0, |ui, r| {
                ui.p.ring(r.cx(), r.cy(), 12.0, if ascii { 2.0 } else { 2.8 }, left / t.total.max(1) as f32, c.accent, c.track);
                ui.p.icon(if t.focus { g::FOCUS } else { g::TIMER }, r, 11.0, c.dim);
            });
            f.center(&countdown(left.ceil() as i64), 16.0, 11.0, 600, c.text);
            f.gap(5.0);
        }
        _ => {}
    }
}

fn island_v(f: &mut VFlow, st: &State, ctx: Ctx, i: Island) {
    let c = f.c;
    let ascii = st.cfg.look.ascii;
    let day = Date::of(st.now);
    match i {
        Island::Pill => return pill_v(f, st),
        Island::Apps => return apps_v(f, st, ctx),
        Island::Tray => return tray_v(f, st, ctx),
        Island::Status => {
            f.gap(6.0);
            let chunk_rad = if ascii { 8.0 } else { 14.0 };
            let chunk = |f: &mut VFlow, label: &str, detail: String, act: Act, draw: &mut dyn FnMut(&mut VFlow)| {
                let from = f.y;
                f.gap(5.0);
                draw(f);
                f.gap(5.0);
                let r = rect(4.0, from, f.w - 8.0, f.y - from);
                if let Some(ui) = &mut f.ui {
                    let s = ui.spot(r, label, chunk_rad, act);
                    s.alt = Act::Open(What::Menu(Menu::Bar));
                    s.detail = detail;
                }
            };
            if let Some(w) = &st.weather {
                chunk(f, tr("Weather"), degrees(st, w.temp), Act::Toggle(What::Weather), &mut |f| {
                    if !ascii {
                        f.center(sky_glyph(w.sky, w.day), 18.0, 14.0, 400, c.text);
                    }
                    f.center(&degrees(st, w.temp), 15.0, 11.5, 600, c.text);
                });
            }
            let now = format!("{}, {}", if st.net.name.is_empty() { tr("Not connected") } else { &st.net.name }, percent(st.sound.volume));
            chunk(f, tr("Quick settings"), now, Act::Toggle(What::Quick(Quick::Main)), &mut |f| {
                if st.sound.mic_muted == Some(true) {
                    f.center("mic×", 14.0, 10.0, 600, c.bad);
                } else if !st.in_use.microphone.is_empty() {
                    f.icon(g::MIC, 18.0, 13.0, c.warn);
                }
                if !st.in_use.camera.is_empty() {
                    f.icon(g::CAMERA, 18.0, 13.0, c.good);
                }
                if !st.lang.0.is_empty() {
                    f.center(&st.lang.0, 15.0, 11.0, 600, c.accent);
                }
                if ascii {
                    let net_tag = if st.net.name.is_empty() {
                        "off"
                    } else if st.net.wireless {
                        "wifi"
                    } else {
                        "lan"
                    };
                    f.center(net_tag, 14.0, 10.5, 500, if st.net.online { c.dim } else { c.faint });
                    let vol_tag = if st.sound.muted { "mute".into() } else { format!("{}", (st.sound.volume.clamp(0.0, 1.0) * 100.0).round() as u32) };
                    f.center(&vol_tag, 14.0, 10.5, 500, if st.sound.muted { c.faint } else { c.dim });
                } else {
                    f.icon(net_glyph(st), 20.0, 14.5, if st.net.online { c.text } else { c.dim });
                    f.icon(volume_glyph(st), 20.0, 14.5, if st.sound.muted { c.dim } else { c.text });
                }
                if let Some(b) = &st.battery {
                    if !ascii {
                        f.icon(battery_glyph(b), 18.0, 16.0, if b.percent <= 10 && !b.plugged { c.bad } else { c.text });
                    }
                    f.center(&format!("{}%", b.percent), 14.0, 10.5, 400, if b.percent <= 10 && !b.plugged { c.bad } else { c.dim });
                }
            });
            if ascii {
                f.add(5.0, |ui, r| {
                    ui.p.fill(rect(r.cx() - 12.0, r.cy() - 0.5, 24.0, 1.0), 0.5, c.line);
                });
            }
            let clock = st.clock(minutes(st.now));
            let now = smooth_core::i18n::long_date(day) + ", " + &clock;
            chunk(f, tr("Home"), now, Act::Toggle(What::Home), &mut |f| {
                let mut parts = clock.split(':');
                let hh = parts.next().unwrap_or("");
                let mm = parts.next().unwrap_or("").split_whitespace().next().unwrap_or("");
                f.center(hh, 17.0, 15.0, 600, c.text);
                if ascii {
                    f.center("··", 8.0, 9.5, 400, c.faint);
                }
                f.center(mm, 17.0, 15.0, 600, c.text);
                f.gap(2.0);
                f.center(&format!("{} {}", weekday_short(day.weekday()), day.d), 14.0, 10.5, 400, c.dim);
            });
            f.gap(6.0);
            return;
        }
        _ => {}
    }
    f.gap(8.0);
    match i {
        Island::Memory => {
            let s = &st.stats;
            let v = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 } else { 0.0 };
            gauge_v(f, v, g::MEMORY);
            f.center(&percent(v), 15.0, 11.0, 600, c.text);
        }
        Island::Cpu => {
            let v = st.stats.cpu;
            gauge_v(f, v, g::CPU);
            f.center(&percent(v), 15.0, 11.0, 600, c.text);
        }
        Island::Disk => {
            let d = st.stats.disks.first().cloned().unwrap_or_default();
            let v = match st.cfg.bar.disk {
                DiskShows::Free => if d.total > 0 { 1.0 - d.free as f32 / d.total as f32 } else { 0.0 },
                DiskShows::Activity => d.busy,
            };
            gauge_v(f, v, g::DISK);
            let label = match st.cfg.bar.disk {
                DiskShows::Free => bytes(d.free),
                DiskShows::Activity => percent(d.busy),
            };
            f.center(&label, 15.0, 10.5, 600, c.text);
        }
        Island::Network => {
            f.center(&format!("↓{}", bytes(st.stats.down as u64)), 15.0, 10.0, 600, c.accent);
            f.center(&format!("↑{}", bytes(st.stats.up as u64)), 15.0, 10.0, 600, c.dim);
        }
        Island::Ai => {
            let cfg = &st.cfg.ai;
            if on_bar(st).next().is_some() {
                f.add(26.0, |ui, r| {
                    for (i, (_, w)) in on_bar(st).take(3).enumerate() {
                        let v = w.used / 100.0;
                        ui.p.ring(r.cx(), r.cy(), 10.6 - 3.7 * i as f32, 2.3, cfg.shown(v), if v > 0.8 { load_color(&c, v) } else { c.dim }, load_track(&c, v));
                    }
                });
            } else {
                f.icon(g::BOLT, 24.0, 14.0, c.dim);
            }
        }
        Island::Github => {
            let today = st.github.iter().find(|d| d.0 == day).map_or(0, |d| d.2);
            f.icon(g::CODE, 18.0, 14.0, c.dim);
            f.center(&today.to_string(), 15.0, 11.5, 600, c.text);
        }
        Island::ScreenTime => {
            f.center(&span(st.screen.total(day)), 18.0, 10.5, 600, c.text);
        }
        Island::Wallpaper => {
            f.add(34.0, |ui, r| {
                let r = r.inset(7.0, 2.0);
                match &st.wallpaper {
                    Some(b) => ui.p.image(b, r, 8.0, 1.0),
                    None => ui.p.fill(r, 8.0, c.track),
                }
            });
        }
        _ => {}
    }
    f.gap(8.0);
}

/// Size of the macOS-style floating HUD capsule (keyboard layout, Caps Lock, mic mute).
pub fn hud_size(st: &State, sh: &Shared) -> (f32, f32) {
    let (badge, label) = hud_text(st);
    let bw = (sh.measure(&badge, 12.5, 600, None).0.ceil() + 16.0).max(38.0);
    let tw = sh.measure(&label, 14.0, 500, None).0.ceil();
    ((10.0 + bw + 12.0 + tw + 18.0).clamp(124.0, 260.0), 48.0)
}
fn hud_text(st: &State) -> (String, String) {
    match st.hud.as_ref().map(|h| h.0) {
        Some(HudKind::Caps(on)) => ("CAPS".into(), if on { "ON".into() } else { "OFF".into() }),
        Some(HudKind::Mic(muted)) => ("MIC".into(), if muted { "Muted".into() } else { "Live".into() }),
        _ => (st.lang.0.clone(), if st.lang.1.is_empty() { st.lang.0.clone() } else { st.lang.1.clone() }),
    }
}
/// Draw the click-through macOS-style HUD capsule.
pub fn hud_draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let (badge_text, label) = hud_text(st);
    let mut a = ui.p.area().inset(10.0, 10.0);
    let bw = (ui.p.measure(&badge_text, 12.5, 600).ceil() + 16.0).max(38.0);
    let badge = a.cut_left(bw);
    let rad = if st.cfg.look.ascii { 8.0 } else { 10.0 };
    let (bg, fg) = match st.hud.as_ref().map(|h| h.0) {
        Some(HudKind::Caps(false)) => (c.track, c.dim),
        Some(HudKind::Mic(true)) => (c.bad, c.on_accent),
        Some(HudKind::Mic(false)) => (c.good, c.on_accent),
        _ => (c.accent, c.on_accent),
    };
    ui.p.fill(badge, rad, bg);
    ui.center(&badge_text, badge, 12.5, 600, fg);
    a.cut_left(12.0);
    ui.text(&label, a, 14.0, 500, c.text);
}

fn braille_spark(samples: &std::collections::VecDeque<f32>, fallback: f32) -> String {
    const DOTS: [char; 5] = ['⠀', '⣀', '⣤', '⣶', '⣿'];
    let mut vals = [fallback; 4];
    let n = samples.len();
    for i in 0..4 {
        if n > i {
            vals[3 - i] = samples[n - 1 - i];
        }
    }
    vals.iter().map(|&v| DOTS[((v.clamp(0.0, 1.0) * 4.0).round() as usize).min(4)]).collect()
}

/// 3×5 crisp mechanical dot-matrix bitmaps for digits 0..=9 (row-major, bit 14 = top-left, bit 0 = bottom-right).
const DIGIT_3X5: [u16; 10] = [
    0b111_101_101_101_111, // 0
    0b010_110_010_010_111, // 1
    0b111_001_111_100_111, // 2
    0b111_001_111_001_111, // 3
    0b101_101_111_001_001, // 4
    0b111_100_111_001_111, // 5
    0b111_100_111_101_111, // 6
    0b111_001_001_010_010, // 7
    0b111_101_111_101_111, // 8
    0b111_101_111_001_111, // 9
];

fn bit_on(digit: u8, col: usize, row: usize) -> bool {
    let mask = DIGIT_3X5[(digit % 10) as usize];
    let shift = 14 - (row * 3 + col);
    (mask >> shift) & 1 != 0
}

fn draw_flip_digit(ui: &mut Ui, card: Rect, prev: u8, curr: u8, prog: Option<f32>, base: Color, accent: Color) {
    let c = ui.c;
    let rad = if ui.st.cfg.look.ascii { 5.5 } else { 7.0 };
    ui.p.fill(card, rad, c.well);
    ui.p.stroke(card, rad, 0.8, c.line);

    // Subtle mechanical split-flap sweep highlight while flipping.
    if let Some(t) = prog {
        let ease = 1.0 - (1.0 - t).powi(3);
        let band_y = card.y + card.h * ease;
        let band_a = (1.0 - (2.0 * t - 1.0).abs()).max(0.0) * 0.14;
        ui.p.fill(rect(card.x + 1.0, (band_y - 3.0).max(card.y + 1.0), card.w - 2.0, 6.0_f32.min(card.bottom() - band_y + 3.0).max(0.0)), 2.0, accent.alpha(band_a));
    }

    let inner = card.inset(4.0, 4.0);
    let cw = inner.w / 3.0;
    let ch = inner.h / 5.0;
    let dot_w = (cw - 1.4).max(2.2);
    let dot_h = (ch - 1.4).max(2.2);

    for row in 0..5 {
        for col in 0..3 {
            let cx = inner.x + (col as f32 + 0.5) * cw;
            let cy = inner.y + (row as f32 + 0.5) * ch;
            let old_on = bit_on(prev, col, row);
            let new_on = bit_on(curr, col, row);

            // Recessed pin of the mechanical dot-matrix grid.
            ui.p.fill(rect(cx - 0.8, cy - 0.8, 1.6, 1.6), 0.8, c.line.alpha(c.line.a * 0.55));

            let (sx, sy, col_out) = match prog {
                None => {
                    if !new_on {
                        continue;
                    }
                    (1.0, 1.0, base)
                }
                Some(t) => {
                    // Top-to-bottom + left-to-right staggered mechanical cascade.
                    let delay = row as f32 * 0.085 + col as f32 * 0.03;
                    let u = ((t - delay) / 0.56).clamp(0.0, 1.0);
                    let ease = 1.0 - (1.0 - u).powi(3);
                    // Mechanical split-flap vertical fold passing through u = 0.5.
                    let flap = 0.28 + 0.72 * (2.0 * u - 1.0).abs();
                    let shimmer = (1.0 - (2.0 * u - 1.0).abs()).max(0.0);
                    match (old_on, new_on) {
                        (false, false) => continue,
                        (true, false) => {
                            let s = 1.0 - ease;
                            if s <= 0.04 {
                                continue;
                            }
                            (s, s * flap, base.alpha(base.a * s))
                        }
                        (false, true) => {
                            if ease <= 0.04 {
                                continue;
                            }
                            // Slight crisp pop as the new element lands in place, shimmering from accent -> base.
                            let pop = ease + 0.14 * shimmer * ease;
                            let tint = base.mix(accent, (shimmer * 0.95).clamp(0.0, 1.0));
                            (pop.min(1.14), (pop * flap).min(1.14), tint.alpha((base.a * (0.3 + 0.7 * ease)).min(1.0)))
                        }
                        (true, true) => {
                            // Subtle mechanical wave ripple across persistent cells.
                            let ripple = 0.65 + 0.35 * flap;
                            let tint = base.mix(accent, shimmer * 0.38);
                            (1.0, ripple, tint)
                        }
                    }
                }
            };
            let w = (dot_w * sx).max(1.2);
            let h = (dot_h * sy).max(1.2);
            ui.p.fill(rect(cx - w / 2.0, cy - h / 2.0, w, h), (w.min(h) * 0.34).min(1.8), col_out);
        }
    }

    // Horizontal split-flap center seam across the digit card.
    ui.p.fill(rect(card.x + 1.0, card.cy() - 0.5, card.w - 2.0, 1.0), 0.0, c.line.alpha((c.line.a * 1.15).min(0.32)));
}

/// Always-visible bottom-right animated ASCII mechanical flip-matrix clock + quiet Braille CPU/RAM bar.
pub fn corner_stats_size(_st: &State, _sh: &Shared) -> (f32, f32) {
    (204.0, 72.0)
}
pub fn corner_stats(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let now = st.clock_frame;
    let anim = &st.clock_anim;
    let mut a = ui.p.area().inset(10.0, 8.0);

    // Top row: mechanical 3×5 flip-matrix clock HH : MM  ss
    let top = a.cut_top(36.0);
    let big_w = 26.0;
    let big_h = 34.0;
    let small_w = 20.0;
    let small_h = 26.0;
    let total_w = big_w * 4.0 + 4.0 * 2.0 + 10.0 + 6.0 + small_w * 2.0 + 3.0;
    let mut x = top.cx() - total_w / 2.0;
    let y_big = top.cy() - big_h / 2.0;
    let y_small = y_big + big_h - small_h;

    for (slot, (w, h, y, col)) in [
        (0, (big_w, big_h, y_big, c.text)),
        (1, (big_w, big_h, y_big, c.text)),
        (2, (big_w, big_h, y_big, c.text)),
        (3, (big_w, big_h, y_big, c.text)),
        (4, (small_w, small_h, y_small, c.dim)),
        (5, (small_w, small_h, y_small, c.dim)),
    ] {
        let card = rect(x, y, w, h);
        draw_flip_digit(ui, card, anim.prev[slot], anim.curr[slot], anim.progress(slot, now), col, c.accent);
        x += w;
        match slot {
            0 | 2 => x += 4.0,
            1 => {
                // Breathing colon between HH and MM synced to the seconds flip.
                let pulse = anim.progress(5, now).map_or(0.55, |t| 0.55 + 0.45 * (1.0 - t));
                let cc = c.accent.alpha(pulse);
                let cx = x + 5.0;
                ui.p.fill(rect(cx - 1.5, top.cy() - 6.5, 3.0, 3.0), 1.0, cc);
                ui.p.fill(rect(cx - 1.5, top.cy() + 3.5, 3.0, 3.0), 1.0, cc);
                x += 10.0;
            }
            3 => x += 6.0,
            4 => x += 3.0,
            _ => {}
        }
    }

    // Hairline divider
    a.cut_top(4.0);
    ui.p.fill(rect(a.x, a.y, a.w, 1.0), 0.5, c.line);
    a.cut_top(3.0);

    // Bottom row: quiet Braille CPU/RAM + compact date
    let cpu = st.stats.cpu;
    let mem = if st.stats.mem_total > 0 { st.stats.mem_used as f32 / st.stats.mem_total as f32 } else { 0.0 };
    let hot_cpu = cpu >= 0.80;
    let hot_mem = mem >= 0.80;
    let spark_col = if hot_cpu { load_color(&c, cpu) } else if cpu >= 0.50 { c.accent } else { c.faint };
    let cpu_col = if hot_cpu { load_color(&c, cpu) } else { c.dim };
    let mem_col = if hot_mem { load_color(&c, mem) } else { c.dim };

    let spark = braille_spark(&st.cpu, cpu);
    ui.text(&spark, a.cut_left(34.0), 10.5, 500, spark_col);
    a.cut_left(3.0);
    ui.text(&percent(cpu), a.cut_left(26.0), 10.5, if hot_cpu { 600 } else { 500 }, cpu_col);
    ui.center("·", a.cut_left(8.0), 10.0, 400, c.faint);
    ui.text(&percent(mem), a.cut_left(28.0), 10.5, if hot_mem { 600 } else { 500 }, mem_col);
    let day = Date::of(st.now);
    ui.right(&format!("{} {}", weekday_short(day.weekday()), day.d), a, 10.5, 400, c.faint);
}

#[cfg(test)]
mod tests {
    #[test]
    fn codes_are_split_in_half() {
        assert_eq!(super::spaced("482913"), "482 913");
        assert_eq!(super::spaced("1234"), "1234");
        assert_eq!(super::spaced("AB-12-CD"), "AB-12-CD");
    }
    #[test]
    fn vertical_bar_sizes_fit_column_except_wide_pill_alerts() {
        let sh = smooth_compose::Gfx::fonts().unwrap();
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None };
        let mut st = crate::state::State::new(Default::default(), look);
        st.cfg.bar.edge = smooth_core::config::Edge::Left;
        let ctx = crate::ui::Ctx { apps: 4, monitor: 0, w: 1920.0, h: 1080.0 };
        for i in [smooth_core::config::Island::Apps, smooth_core::config::Island::Status, smooth_core::config::Island::Pill] {
            let (w, h) = super::size(&st, &sh, ctx, i);
            assert_eq!(w, super::BAR_W, "{i:?}");
            assert!(h > 0.0, "{i:?}");
        }
        st.volume_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
        let (w, _) = super::size(&st, &sh, ctx, smooth_core::config::Island::Pill);
        assert!(w > super::BAR_W, "volume pill stays horizontal for readability");
    }
}
