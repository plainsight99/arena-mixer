//! Clips that start by themselves at a set moment: asking for it, and what comes next.
use super::*;
use crate::rules::schedule;
use chrono::{Days, NaiveDate, NaiveDateTime};

/// The day and time being chosen for some clips.
pub struct Choice {
    ids: Vec<String>,
    pub day: NaiveDate,
    pub time: String,
    fresh: bool,
}

/// Ask when these clips are to start.
pub fn ask(cx: &Cx, ids: Vec<String>, now: Option<NaiveDateTime>) {
    let at = now.filter(|t| *t > schedule::now());
    let day = at.map_or(schedule::now().date(), |t| t.date());
    let time = at.map_or("23:59:00".into(), |t| t.format("%H:%M:%S").to_string());
    cx.state(move |_, st| st.start = Some(Choice { ids, day, time, fresh: true }));
}

/// The window that asks for it.
pub fn window(ui: &Ui, st: &mut State, s: &mut Session) {
    let Some(c) = &mut st.start else { return };
    let now = schedule::now();
    let mut done = None;
    let mut places = vec![];
    let shown = egui::Modal::new(egui::Id::unique("start at")).frame(egui::Frame::popup(&ui.ctx().global_style()).inner_margin(14.0)).show(ui.ctx(), |ui| {
        ui.set_width(300.0);
        let mut button = |ui: &mut Ui, name: &str, b: egui::Button| {
            let res = ui.add(b);
            places.push((format!("start:{name}"), res.rect));
            res.clicked()
        };
        ui.label(if c.ids.len() > 1 { format!("Start {} clips by themselves", c.ids.len()) } else { "Start this clip by itself".into() });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for (i, name) in ["Today", "Tomorrow"].into_iter().enumerate() {
                let day = now.date() + Days::new(i as u64);
                if button(ui, name, egui::Button::selectable(c.day == day, name)) {
                    c.day = day;
                }
            }
        });
        ui.horizontal(|ui| {
            if button(ui, "day before", egui::Button::new("−")) && c.day > now.date() {
                c.day = c.day - Days::new(1);
            }
            ui.add_sized([190.0, 24.0], egui::Label::new(egui::RichText::new(c.day.format("%A %-d %b %Y").to_string()).font(medium(14.0))));
            if button(ui, "day after", egui::Button::new("+")) {
                c.day = c.day + Days::new(1);
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let field = ui.add(egui::TextEdit::singleline(&mut c.time).id(egui::Id::unique("start time")).font(medium(20.0)).desired_width(110.0));
            if std::mem::take(&mut c.fresh) {
                select_all(ui, field.id, &c.time);
            }
            ui.label("24-hour clock");
        });
        ui.add_space(6.0);
        let at = schedule::time(&c.time).map(|t| c.day.and_time(t));
        let good = at.filter(|t| *t > now);
        let (text, col) = match at {
            None => ("Type the time as 23:59:00".into(), YELLOW),
            Some(t) if good.is_none() => (format!("{} has passed", schedule::say(t)), YELLOW),
            Some(t) => (format!("{}\nin {}", schedule::say(t), schedule::wait(t, now)), TEXT),
        };
        ui.colored_label(col, text);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let set = ui.add_enabled_ui(good.is_some(), |ui| button(ui, "Set", egui::Button::new("Set"))).inner;
            if (set || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))) && good.is_some() {
                done = Some(good);
            }
            if button(ui, "Cancel", egui::Button::new("Cancel")) {
                done = Some(None);
            }
        });
    });
    if done.is_none() && shown.should_close() {
        done = Some(None);
    }
    st.targets.extend(places);
    if let Some(at) = done {
        let c = st.start.take().expect("it is open");
        if let Some(at) = at {
            st.remember(s);
            set(s, &c.ids, Some(schedule::write(at)));
            s.status = format!("Starts {}, in {}", schedule::say(at), schedule::wait(at, now));
        }
    }
}

pub fn set(s: &mut Session, ids: &[String], at: Option<String>) {
    for id in ids {
        if let Some(c) = Clip::find(&mut s.comp, id) {
            c.start_at.clone_from(&at);
        }
    }
}

/// The entries of a menu, for these clips.
pub fn menu(ui: &mut Ui, cx: &Cx, name: &str, clips: &[&Clip]) {
    let ids: Vec<String> = clips.iter().map(|c| c.id.clone()).collect();
    let now = clips.iter().find_map(|c| schedule::of(c));
    if cx.item_as(ui, name, "", now.is_some(), !ids.is_empty()) {
        ask(cx, ids.clone(), now);
    }
    if now.is_some() && cx.item(ui, "Don't start by itself") {
        cx.edit(move |s| set(s, &ids, None));
    }
}

/// The next start, at the top of the window. A click shows its clip. Returns the room it took.
pub fn next(ui: &mut Ui, cx: &Cx, right: f32, r: Rect) -> f32 {
    let now = schedule::now();
    let list = schedule::coming(&cx.s.comp, now);
    let Some((at, (d, l, c), clip)) = list.first() else { return 0.0 };
    let together = list.iter().filter(|s| s.0 == *at).count();
    let text = format!("{} in {}", at.format("%H:%M:%S"), schedule::wait(*at, now));
    let w = rows::text_width(ui, &text, 12.0) + 16.0;
    let what = if together > 1 { format!("{together} clips") } else { format!("\"{}\"", clip.name) };
    let tip = format!("Next start: {what}, {}. Click to go there.", schedule::say(*at));
    let soon = (*at - now).num_seconds() < 60;
    if cx.button(ui, "next start", rect(right - w, r.top() + 4.0, w, 20.0), Face::Text(&text), Look::new(5.0).on(soon, YELLOW), &tip) {
        let (d, l, c) = (*d, *l, *c);
        cx.act(move |s| {
            s.comp.deck = d;
            s.select(Selection::Clip(l, c));
        });
    }
    w + 8.0
}

/// The time on a clip in the grid, while it is still to come.
pub fn badge(clip: &Clip) -> Option<String> {
    let at = schedule::of(clip)?;
    (at > schedule::now()).then(|| at.format("%H:%M:%S").to_string())
}

/// The line in the properties of a clip.
pub fn line(p: &mut rows::Rows, clip: &Clip) {
    let Some(mut r) = p.line("Start at", rows::LINE) else { return };
    let (cx, id, at) = (p.cx, clip.id.clone(), schedule::of(clip));
    if at.is_some() && p.end_button(&mut r, "Off", "Don't start by itself") {
        p.edit(|c: &mut Clip| c.start_at = None);
    }
    if let Some(day) = at.and_then(|t| t.checked_add_days(Days::new(1))) {
        if p.end_button(&mut r, "+1 day", "The same time a day later") {
            p.edit(move |c: &mut Clip| c.start_at = Some(schedule::write(day)));
        }
    }
    let text = at.map_or("Set a time…".into(), |t| t.format("%-d %b  %H:%M:%S").to_string());
    if cx.button(p.ui, &p.name("Start at"), r, Face::Text(&text), Look::new(4.8), "Start this clip by itself at a set moment, by the clock of this computer") {
        ask(cx, vec![id], at);
    }
    let now = schedule::now();
    match at {
        Some(t) if t > now => p.hint(&format!("Starts {}, in {}. Arena Mixer has to be running with this show open.", schedule::say(t), schedule::wait(t, now)), DIM),
        Some(t) => p.hint(&format!("{} has passed.", schedule::say(t)), YELLOW),
        None => {}
    }
}
