//! Right-edge live window strip (macOS Stage Manager style): hover the right edge to switch, close, or end tasks.
use crate::state::*;
use crate::ui::*;
use smooth_core::i18n::tr;
use smooth_core::rect;

const W: f32 = 244.0;
const PAD: f32 = 12.0;
const HEAD: f32 = 28.0;
const FOOT: f32 = 30.0;
const GAP: f32 = 8.0;
const MAX_CARDS: usize = 8;

/// How many cards fit comfortably on this screen and each card's height.
fn cards(n: usize, ctx: Ctx) -> (usize, f32) {
    if n == 0 {
        return (0, 0.0);
    }
    let avail = (ctx.h - 2.0 * crate::layout::MARGIN - 2.0 * PAD - HEAD - 6.0).max(96.0);
    let max_n = n.min(MAX_CARDS);
    let fit_in = |room: f32, lim: usize| -> (usize, f32) {
        let fit = (((room + GAP) / (84.0 + GAP)).floor() as usize).clamp(1, lim);
        let each = ((room - GAP * fit.saturating_sub(1) as f32) / fit as f32).clamp(84.0, 142.0).floor();
        (fit, each)
    };
    let (fit, each) = fit_in(avail, max_n);
    if fit < n {
        fit_in((avail - FOOT - GAP).max(84.0), max_n)
    } else {
        (fit, each)
    }
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let n = st.wins.len();
    if n == 0 {
        return (W, 132.0);
    }
    let (fit, each) = cards(n, ctx);
    let foot = if n > fit { FOOT + GAP } else { 0.0 };
    let h = 2.0 * PAD + HEAD + 6.0 + fit as f32 * each + GAP * fit.saturating_sub(1) as f32 + foot;
    (W, h.min(ctx.h - 2.0 * crate::layout::MARGIN).max(120.0))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let ascii = st.cfg.look.ascii;
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(HEAD);
    ui.text(tr("Windows"), head.cut_left(140.0), 12.5, 600, c.dim);
    ui.right(&st.wins.len().to_string(), head, 11.5, 500, c.faint);
    if ascii {
        ui.p.fill(rect(a.x, a.y + 1.0, a.w, 1.0), 0.5, c.line);
    }
    a.cut_top(6.0);

    if st.wins.is_empty() {
        return ui.empty(a, g::WINDOW, tr("No windows"), "");
    }
    let (fit, each) = cards(st.wins.len(), ui.ctx);
    let card_rad = if ascii { 10.0 } else { 14.0 };
    let shot_rad = if ascii { 7.0 } else { 9.0 };
    for w in st.wins.iter().take(fit) {
        let r = a.cut_top(each);
        a.cut_top(GAP);
        let id = st.owner.get(&w.hwnd).cloned().unwrap_or_default();
        let on = w.hwnd == st.active;
        ui.p.fill(r, card_rad, if on { c.accent.alpha(0.14) } else { c.card });
        if on {
            ui.p.fill(rect(r.x + 2.0, r.y + 10.0, 3.0, (r.h - 20.0).max(8.0)), 1.5, c.accent);
        }
        let s = ui.spot(r, &w.title, card_rad, Act::Window(w.hwnd));
        s.alt = Act::Open(What::Menu(Menu::Window(w.hwnd, w.pid)));
        s.role = Role::Radio(on);

        let mut t = rect(r.x + 10.0, r.y + 5.0, r.w - 14.0, 22.0);
        ui.picture(&IconRef::App(id.clone()), t.cut_left(16.0).center(15.0, 15.0));
        t.cut_left(6.0);
        let close = t.cut_right(22.0).center(20.0, 20.0);
        ui.text(&w.title, t, 12.0, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
        ui.p.icon(g::CLOSE, close, 10.5, if on { c.dim } else { c.faint });
        let cs = ui.spot(close, tr("Close"), if ascii { 6.0 } else { 10.0 }, Act::CloseWindow(w.hwnd));
        cs.alt = Act::Open(What::Menu(Menu::Window(w.hwnd, w.pid)));

        let shot = rect(r.x + 8.0, r.y + 29.0, r.w - 16.0, r.h - 36.0);
        if shot.h > 14.0 {
            ui.p.fill(shot, shot_rad, c.well);
            let icon_s = (shot.h * 0.5).clamp(24.0, 40.0);
            ui.picture(&IconRef::App(id), shot.center(icon_s, icon_s));
            if !w.minimized {
                ui.out.thumbs.push((w.hwnd, shot));
            }
        }
    }
    if st.wins.len() > fit {
        let more = a.cut_top(FOOT);
        let label = format!("+{} {}", st.wins.len() - fit, tr("more"));
        ui.button(more, None, &label, Kind::Normal, Act::Open(What::Switcher));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stage_cards_always_fit_inside_screen() {
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (2560.0, 1440.0), (1080.0, 1920.0)] {
            let ctx = Ctx { apps: 0, monitor: 0, w, h };
            for n in 1..15 {
                let (fit, each) = cards(n, ctx);
                assert!(fit >= 1 && fit <= n.min(MAX_CARDS));
                assert!(each >= 84.0 && each <= 142.0);
                let total = 2.0 * PAD + HEAD + 6.0 + fit as f32 * each + GAP * fit.saturating_sub(1) as f32 + if n > fit { FOOT + GAP } else { 0.0 };
                assert!(total <= h - 2.0 * crate::layout::MARGIN + 2.0, "n={n} fit={fit} each={each} total={total} on {w}x{h}");
            }
        }
    }
}
