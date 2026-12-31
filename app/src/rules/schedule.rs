//! Clips that start by themselves at a set moment (`Clip::start_at`, the local time of this computer).
use super::model::{self as M, How, Media, Runtime};
use super::types::{Clip, Comp};
use chrono::{NaiveDateTime, NaiveTime, TimeDelta};

const FORMAT: &str = "%Y-%m-%d %H:%M:%S";
/// Files are opened this long before they are needed.
pub const AHEAD: TimeDelta = TimeDelta::seconds(30);

/// The clock of this computer.
pub fn now() -> NaiveDateTime {
    chrono::Local::now().naive_local()
}

/// A time of day on the 24-hour clock: "23:59:00" or "23:59".
pub fn time(text: &str) -> Option<NaiveTime> {
    ["%H:%M:%S", "%H:%M"].iter().find_map(|f| NaiveTime::parse_from_str(text.trim(), f).ok())
}

pub fn write(at: NaiveDateTime) -> String {
    at.format(FORMAT).to_string()
}

pub fn of(clip: &Clip) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(clip.start_at.as_deref()?, FORMAT).ok()
}

/// "Thu 31 Dec 2026, 23:59:00"
pub fn say(at: NaiveDateTime) -> String {
    at.format("%a %-d %b %Y, %H:%M:%S").to_string()
}

/// "1 d 02:03:04"
pub fn wait(at: NaiveDateTime, now: NaiveDateTime) -> String {
    // rounded up: it says 00:00:01 until the moment is there
    let s = ((at - now).num_milliseconds().max(0) + 999) / 1000;
    let days = if s >= 86400 { format!("{} d ", s / 86400) } else { String::new() };
    format!("{days}{:02}:{:02}:{:02}", s / 3600 % 24, s / 60 % 60, s % 60)
}

/// Where a clip is: deck, layer, column.
pub type Place = (usize, usize, usize);

/// The starts after `from`, the first one first.
pub fn coming(comp: &Comp, from: NaiveDateTime) -> Vec<(NaiveDateTime, Place, &Clip)> {
    let decks = comp.decks.iter().enumerate().flat_map(|(d, deck)| deck.clips.iter().enumerate().flat_map(move |(l, row)| row.iter().enumerate().filter_map(move |(c, clip)| Some(((d, l, c), clip.as_ref()?)))));
    let everywhere = comp.persistent.iter().map(|p| ((comp.deck, p.layer, p.col), &p.clip));
    let mut list: Vec<_> = decks.chain(everywhere).filter_map(|(at, clip)| Some((of(clip).filter(|t| *t > from)?, at, clip))).collect();
    list.sort_by_key(|s| (s.0, s.1));
    list
}

/// Start what is due since the last time this was asked. A clip that is late (the computer was busy or asleep) starts
/// as far in as it would be by now. Returns what couldn't be started.
pub fn start(comp: &Comp, rt: &mut Runtime, now: NaiveDateTime, media: Media) -> Vec<String> {
    let Some(last) = rt.wall else {
        rt.wall = Some(now);
        return vec![];
    };
    // a clock that is put right by a moment doesn't start anything twice
    if now < last && last - now < TimeDelta::minutes(1) {
        return vec![];
    }
    rt.wall = Some(now);
    if now < last {
        return vec![];
    }
    let mut failed = vec![];
    for (at, (deck, l, c), clip) in coming(comp, last).into_iter().take_while(|s| s.0 <= now) {
        let late = (now - at).as_seconds_f64();
        let part = late * comp.speed * clip.speed / M::clip_duration(clip, comp, media(clip));
        let span = clip.out_point - clip.in_point;
        if part >= span && clip.play_mode.starts_with("Play Once") {
            failed.push(format!("\"{}\" was to start at {} and would be over by now", clip.name, at.format("%H:%M:%S")));
            continue;
        }
        let Some(layer) = M::trigger_how(comp, rt, l, c, How { deck: Some(deck), now: true, to_layer: None }) else {
            failed.push(format!("\"{}\" didn't start at {}: its layer is locked", clip.name, at.format("%H:%M:%S")));
            continue;
        };
        if let Some(p) = rt.layers[layer].playing.as_mut().filter(|_| clip.direction != 0) {
            p.pos += part % span.max(0.01) * f64::from(p.dir);
            p.t += late;
        }
    }
    failed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, FORMAT).unwrap()
    }

    #[test]
    fn times_are_on_the_24_hour_clock() {
        for (typed, want) in [("23:59:00", Some("23:59:00")), (" 23:59 ", Some("23:59:00")), ("11:59:00", Some("11:59:00")), ("0:00:00", Some("00:00:00")), ("11:59 pm", None), ("24:00", None), ("later", None), ("", None)] {
            assert_eq!(time(typed).map(|t| t.to_string()).as_deref(), want, "{typed}");
        }
        let now = t("2026-12-30 21:00:00");
        assert_eq!(say(t("2026-12-31 23:59:00")), "Thu 31 Dec 2026, 23:59:00");
        assert_eq!((wait(t("2026-12-31 23:59:00"), now), wait(t("2026-12-30 21:00:05"), now)), ("1 d 02:59:00".into(), "00:00:05".into()));
    }

    fn show(at: &str) -> (Comp, Runtime) {
        let mut comp = Comp::default();
        comp.decks[0].clips[1][2].as_mut().unwrap().start_at = Some(at.into());
        comp.deck = 1; // another deck is on the screen
        comp.beat_snap = "8 Bars".into();
        let rt = Runtime::new(&comp);
        (comp, rt)
    }
    const NYE: &str = "2026-12-31 23:59:00";

    #[test]
    fn a_clip_starts_once_at_its_moment() {
        let (comp, mut rt) = show(NYE);
        let mut run = |s: &str, ms: i64| {
            assert!(start(&comp, &mut rt, t(s) + TimeDelta::milliseconds(ms), &|_| None).is_empty());
            let p = rt.layers[1].playing.take();
            p.map(|p| (p.deck, p.col, p.pos))
        };
        assert_eq!(run("2026-12-31 23:58:59", 0), None);
        assert_eq!(run("2026-12-31 23:58:59", 990), None);
        let (deck, col, pos) = run(NYE, 6).expect("it starts, whatever deck is shown and without waiting for the beat");
        assert!((deck, col) == (0, 2) && (pos - 0.0006).abs() < 1e-9, "{pos}");
        assert_eq!(run(NYE, 22), None);
        // the clock is put back a little, and passes the moment again
        assert_eq!(run("2026-12-31 23:58:59", 900), None);
        assert_eq!(run(NYE, 50), None);
        assert_eq!(run("2027-01-01 23:59:00", 0), None, "the next day it stays quiet");
    }

    #[test]
    fn opened_too_late_or_asleep() {
        let (mut comp, mut rt) = show(NYE);
        start(&comp, &mut rt, t("2026-12-31 23:59:01"), &|_| None);
        start(&comp, &mut rt, t("2026-12-31 23:59:02"), &|_| None);
        assert!(rt.layers[1].playing.is_none(), "a show that is opened afterwards doesn't start it");
        // asleep over the moment: it comes in where it would be (a pass takes 10 s)
        rt.wall = Some(t("2026-12-31 23:50:00"));
        start(&comp, &mut rt, t("2026-12-31 23:59:04"), &|_| None);
        assert!((rt.layers[1].playing.take().unwrap().pos - 0.4).abs() < 1e-9);
        comp.decks[0].clips[1][2].as_mut().unwrap().play_mode = "Play Once & Clear".into();
        rt.wall = Some(t("2026-12-31 23:50:00"));
        assert_eq!(start(&comp, &mut rt, t("2026-12-31 23:59:30"), &|_| None).len(), 1);
        assert!(rt.layers[1].playing.is_none());
        comp.layers[1].locked = true;
        rt.wall = Some(t("2026-12-31 23:50:00"));
        assert!(start(&comp, &mut rt, t(NYE), &|_| None)[0].contains("locked"));
    }

    #[test]
    fn it_is_kept_with_the_show() {
        let (comp, _) = show(NYE);
        let v = serde_json::to_value(&comp).unwrap();
        let back: Comp = serde_json::from_value(v).unwrap();
        let list = coming(&back, t("2026-12-30 00:00:00"));
        assert_eq!(list.iter().map(|s| (write(s.0), s.1)).collect::<Vec<_>>(), [(NYE.to_string(), (0, 1, 2))]);
        assert!(coming(&back, t(NYE)).is_empty());
    }
}
