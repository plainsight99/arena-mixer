//! Playback rules.
use super::super::anim::{apply, restore, Anim, Levels};
use super::super::types::{Dial, Effect, Source};
use super::*;
use serde_json::json;

const FRAME: f64 = 1.0 / 60.0;

fn fresh() -> (Comp, Runtime) {
    let comp = Comp::default();
    let rt = Runtime::new(&comp);
    (comp, rt)
}
fn step(comp: &mut Comp, rt: &mut Runtime, dt: f64) {
    update(comp, rt, dt, K::NUDGE_RANGE_DEFAULT, &|_| None);
}
fn run(comp: &mut Comp, rt: &mut Runtime, secs: f64) {
    let mut t = 0.0;
    while t < secs {
        step(comp, rt, FRAME);
        t += FRAME;
    }
}
fn clip(comp: &mut Comp, d: usize, l: usize, c: usize) -> &mut Clip {
    comp.decks[d].clips[l][c].as_mut().unwrap()
}
fn id(comp: &Comp, d: usize, l: usize, c: usize) -> String {
    comp.decks[d].clips[l][c].as_ref().unwrap().id.clone()
}
fn row(comp: &mut Comp, l: usize) -> impl Iterator<Item = &mut Clip> {
    comp.decks[0].clips[l].iter_mut().flatten()
}
fn pos(rt: &Runtime, l: usize) -> f64 {
    rt.layers[l].playing.as_ref().unwrap().pos
}
fn cols(rt: &Runtime) -> Vec<Option<usize>> {
    rt.layers.iter().map(|l| l.playing.as_ref().map(|p| p.col)).collect()
}
fn playing_id(rt: &Runtime, l: usize) -> Option<&str> {
    rt.layers[l].playing.as_ref().map(|p| &*p.clip_id)
}
/// Saved and opened again.
fn reopened(comp: &Comp) -> Comp {
    open(serde_json::to_value(comp).unwrap(), &Defaults::default()).unwrap()
}
fn defaults() -> Defaults {
    Defaults::default()
}

#[test]
fn a_looping_clip_keeps_playing_and_counts_loops() {
    let (mut comp, mut rt) = fresh();
    trigger(&comp, &mut rt, 0, 0);
    run(&mut comp, &mut rt, 25.0);
    assert!((0.0..=1.0).contains(&pos(&rt, 0)));
    assert_eq!(rt.layers[0].playing.as_ref().unwrap().loops, 2);
}

#[test]
fn lock_content_stops_every_way_of_ejecting() {
    use super::super::shortcuts::{Event, Session};
    let mut s = Session::new(Comp::default());
    trigger(&s.comp, &mut s.rt, 0, 0);
    s.comp.layers[0].locked = true;
    clear_layer(&s.comp, &mut s.rt, 0);
    s.perform("layer:0:clear", Event::press(true), 0.0);
    s.perform("comp:clear", Event::press(true), 0.0);
    trigger(&s.comp, &mut s.rt, 0, 1);
    assert_eq!(cols(&s.rt)[0], Some(0));
}

fn moves_on_from(mode: &str) {
    let (mut comp, mut rt) = fresh();
    comp.layers[0].autopilot = "Play Next Clip".into();
    for c in row(&mut comp, 0) {
        c.play_mode = mode.into();
        c.duration = 2.0;
    }
    trigger(&comp, &mut rt, 0, 0);
    run(&mut comp, &mut rt, 3.0);
    assert!(cols(&rt)[0].is_some_and(|c| c > 0), "{mode}");
}
#[test]
fn layer_autopilot_moves_on_from_a_loop() {
    moves_on_from("Loop");
}
#[test]
fn layer_autopilot_moves_on_from_a_bounce() {
    moves_on_from("Bounce");
}
#[test]
fn layer_autopilot_moves_on_from_random() {
    moves_on_from("Random");
}
#[test]
fn layer_autopilot_moves_on_from_play_once_and_clear() {
    moves_on_from("Play Once & Clear");
}
#[test]
fn layer_autopilot_moves_on_from_play_once_and_hold() {
    moves_on_from("Play Once & Hold");
}

#[test]
fn autopilot_with_skip_empty_off_does_not_eject_a_locked_layer() {
    let (mut comp, mut rt) = fresh();
    comp.layers[0].autopilot = "Play Next Clip".into();
    comp.layers[0].skip_empty = false;
    row(&mut comp, 0).for_each(|c| c.duration = 1.0);
    trigger(&comp, &mut rt, 0, 4);
    comp.layers[0].locked = true;
    run(&mut comp, &mut rt, 3.0);
    assert!(rt.layers[0].playing.is_some());
}

#[test]
fn beat_snap_waits_for_the_bar() {
    let (mut comp, mut rt) = fresh();
    comp.beat_snap = "1 Bar".into();
    rt.beat = 1.2;
    trigger(&comp, &mut rt, 0, 0);
    run(&mut comp, &mut rt, 0.5);
    assert!(rt.layers[0].playing.is_none());
    run(&mut comp, &mut rt, 2.0);
    assert!(rt.layers[0].playing.is_some());
}

fn waiting() -> (Comp, Runtime) {
    let (mut comp, mut rt) = fresh();
    comp.beat_snap = "8 Bars".into();
    rt.beat = 0.5;
    (comp, rt)
}

#[test]
fn a_queued_trigger_follows_its_clip_when_a_layer_is_removed() {
    let (mut comp, mut rt) = waiting();
    let id = id(&comp, 0, 2, 0);
    trigger(&comp, &mut rt, 2, 0);
    remove_layer(&mut comp, &mut rt, 0);
    run(&mut comp, &mut rt, 20.0);
    assert_eq!(playing_id(&rt, 1), Some(&*id));
}

#[test]
fn a_queued_trigger_follows_its_clip_when_a_column_is_removed() {
    let (mut comp, mut rt) = waiting();
    let id = id(&comp, 0, 0, 3);
    trigger(&comp, &mut rt, 0, 3);
    remove_column(&mut comp, &mut rt, 0);
    run(&mut comp, &mut rt, 20.0);
    assert_eq!(playing_id(&rt, 0), Some(&*id));
}

#[test]
fn a_queued_trigger_is_dropped_when_its_clip_is_removed() {
    let (mut comp, mut rt) = waiting();
    trigger(&comp, &mut rt, 0, 3);
    remove_column(&mut comp, &mut rt, 3);
    run(&mut comp, &mut rt, 20.0);
    assert!(rt.layers[0].playing.is_none());
}

#[test]
fn master_speed_leaves_bpm_synced_clips_alone() {
    let (mut comp, mut rt) = fresh();
    let a = clip(&mut comp, 0, 0, 0);
    a.transport = "BPM Sync".into();
    a.beats = 64.0;
    clip(&mut comp, 0, 1, 0).duration = 60.0;
    comp.speed = 2.0;
    trigger(&comp, &mut rt, 0, 0);
    trigger(&comp, &mut rt, 1, 0);
    run(&mut comp, &mut rt, 3.0);
    let synced = (64.0 * 60.0) / comp.tempo.bpm;
    assert!((pos(&rt, 0) - 3.0 / synced).abs() < 0.005);
    assert!((pos(&rt, 1) - 6.0 / 60.0).abs() < 0.005);
}

#[test]
fn crossfader_curves() {
    assert_eq!(xf_gains("Linear", 0.0), [0.5, 0.5]);
    assert_eq!(xf_gains("Cut", 0.0), [0.0, 1.0]);
    assert_eq!(xf_gains("Fast", -0.5), [1.0, 0.0]);
    assert!((xf_gains("Gentle", -0.5)[0] - 0.854).abs() < 0.001);
}

#[test]
fn crossfader_fade_takes_four_beats() {
    let (mut comp, mut rt) = fresh();
    comp.tempo.bpm = 120.0;
    comp.crossfader.phase = -1.0;
    comp.crossfader.behaviour = "Fade (Legacy)".into();
    xf_press(&mut comp, &mut rt, 1.0);
    run(&mut comp, &mut rt, 1.0);
    assert!(comp.crossfader.phase.abs() < 0.05);
    run(&mut comp, &mut rt, 1.1);
    assert_eq!(comp.crossfader.phase, 1.0);
}

#[test]
fn tap_tempo() {
    let (mut comp, mut rt) = fresh();
    for t in [0.0, 0.5, 1.0, 1.5, 2.0] {
        tap(&mut comp, &mut rt, t);
    }
    assert!((comp.tempo.bpm - 120.0).abs() < 1e-6);
}

#[test]
fn composition_autopilot_by_top_clip() {
    let (mut comp, mut rt) = fresh();
    comp.autopilot.target = "Play Next Column".into();
    comp.autopilot.duration = "Top Clip".into();
    comp.autopilot.amount = 4.0;
    row(&mut comp, 2).for_each(|c| c.duration = 1.0);
    trigger_column(&comp, &mut rt, 0);
    run(&mut comp, &mut rt, 2.5);
    assert_eq!(current_column(&comp, &rt), Some(2));
}

#[test]
fn play_mode_away_continue_resumes_where_the_clip_was_left() {
    let (mut comp, mut rt) = fresh();
    clip(&mut comp, 0, 0, 0).play_mode_away = "Continue".into();
    trigger(&comp, &mut rt, 0, 0);
    run(&mut comp, &mut rt, 3.0);
    let at = pos(&rt, 0);
    trigger(&comp, &mut rt, 0, 1);
    run(&mut comp, &mut rt, 1.0);
    trigger(&comp, &mut rt, 0, 0);
    assert!((pos(&rt, 0) - at).abs() < 0.02);
}

#[test]
fn opens_old_and_ragged_files() {
    let mut j = serde_json::to_value(Comp::default()).unwrap();
    let o = j.as_object_mut().unwrap();
    o.remove("dashboard");
    o.remove("autopilot");
    for l in items(&mut j, "layers") {
        l.as_object_mut().unwrap().remove("transition");
        l.as_object_mut().unwrap().remove("transform");
        l["opacity"] = Value::Null; // a number that couldn't be written
    }
    j["decks"][1]["clips"].as_array_mut().unwrap().pop();
    j["decks"][2]["clips"][0].as_array_mut().unwrap().truncate(4);
    j["somethingNew"] = json!({ "kept": true });
    let mut n = open(j, &defaults()).unwrap();
    assert_eq!(n.layers[0].opacity, 1.0);
    assert_eq!(serde_json::to_value(&n).unwrap()["somethingNew"], json!({ "kept": true }));
    let mut rt = Runtime::new(&n);
    trigger_column(&n, &mut rt, 0);
    n.deck = 1;
    trigger_column(&n, &mut rt, 0);
    let end = n.columns.len();
    add_column(&mut n, &mut rt, end);
    n.deck = 2;
    trigger(&n, &mut rt, 0, 7);
    run(&mut n, &mut rt, 1.0);
    assert!(open(json!([1]), &defaults()).is_err());
}

#[test]
fn between_updates_only_the_playheads_move() {
    let (mut comp, mut rt) = fresh();
    comp.layers[0].autopilot = "Play Next Clip".into();
    clip(&mut comp, 0, 0, 0).duration = 1.0;
    trigger(&comp, &mut rt, 0, 0);
    for _ in 0..200 {
        extrapolate(&comp, &mut rt, FRAME, 10.0, &|_| None);
    }
    assert_eq!(cols(&rt)[0], Some(0));
    assert!((0.0..=1.0).contains(&pos(&rt, 0)));
}

#[test]
fn random_operations_never_fail_or_lose_a_number() {
    let mut r = Rng(7);
    for s in 0..40 {
        let (mut comp, mut rt) = fresh();
        rt.rng = Rng(s);
        comp.beat_snap = K::BEAT_SNAPS[s as usize % 7].0.into();
        for _ in 0..400 {
            let (l, c) = (r.below(comp.layers.len()), r.below(comp.columns.len()));
            let deck = comp.deck;
            match r.below(100) {
                0..25 => _ = trigger(&comp, &mut rt, l, c),
                25..35 => trigger_column(&comp, &mut rt, c),
                35..42 => clear_layer(&comp, &mut rt, l),
                42..47 => add_layer(&mut comp, &mut rt, &defaults(), l),
                47..52 => remove_layer(&mut comp, &mut rt, l),
                52..56 => add_column(&mut comp, &mut rt, c),
                56..60 => remove_column(&mut comp, &mut rt, c),
                60..63 => add_deck(&mut comp),
                63..66 => comp.deck = r.below(comp.decks.len()),
                66..70 => comp.layers[l].autopilot = K::AUTOPILOT[r.below(4)].into(),
                70..74 => {
                    if let Some(x) = slot_at(&comp, deck, l, c).and_then(|s| s.get_mut(&mut comp)) {
                        x.play_mode = K::PLAY_MODES[r.below(5)].into();
                        x.duration = 0.5 + r.next();
                        x.transport = if r.next() < 0.3 { "BPM Sync" } else { "Timeline" }.into();
                        x.direction = r.below(3) as i32 - 1;
                    }
                }
                74..78 => comp.autopilot.target = K::COMP_AUTOPILOT[r.below(4)].into(),
                78..80 => comp.layers[l].transition.duration = r.next() * 2.0,
                _ => {}
            }
            step(&mut comp, &mut rt, r.next() * 0.1);
            assert!(rt.beat.is_finite());
            assert!(rt.layers.iter().filter_map(|l| l.playing.as_ref()).all(|p| p.pos.is_finite()));
        }
    }
}

// ---------- clips ----------
#[test]
fn clip_target_free_layer_and_active_layer() {
    let (mut comp, mut rt) = fresh();
    comp.clip_target = "Free Layer".into();
    assert_eq!(trigger(&comp, &mut rt, 2, 0), Some(0));
    assert_eq!(trigger(&comp, &mut rt, 2, 1), Some(1));
    assert_eq!(trigger(&comp, &mut rt, 2, 0), Some(0), "triggering it again restarts it where it plays");
    assert_eq!(playing_layer(&rt, 0, 2, 1), Some(1));
    run(&mut comp, &mut rt, 1.0);
    assert_eq!(play_clip(&comp, rt.layers[1].playing.as_ref().unwrap()).unwrap().id, id(&comp, 0, 2, 1));
    comp.clip_target = "Active Layer".into();
    rt.active_layer = Some(2);
    assert_eq!(trigger(&comp, &mut rt, 0, 3), Some(2));
    clip(&mut comp, 0, 0, 4).target = "Own Layer".into();
    assert_eq!(trigger(&comp, &mut rt, 0, 4), Some(0));
}

#[test]
fn a_clip_playing_in_another_layer_survives_layer_moves_and_removals() {
    let (mut comp, mut rt) = fresh();
    comp.clip_target = "Free Layer".into();
    trigger(&comp, &mut rt, 2, 1); // row 2 plays in layer 0
    let id = id(&comp, 0, 2, 1);
    let playing = |comp: &Comp, rt: &Runtime, l: usize| play_clip(comp, rt.layers[l].playing.as_ref().unwrap()).unwrap().id.clone();
    move_layer(&mut comp, &mut rt, 2, 1); // its home row is now 1
    assert_eq!(playing(&comp, &rt, 0), id);
    add_layer(&mut comp, &mut rt, &defaults(), 0); // everything shifts up
    assert_eq!(playing(&comp, &rt, 1), id);
    remove_layer(&mut comp, &mut rt, 2); // the home row goes away
    run(&mut comp, &mut rt, 0.1);
    assert!(rt.layers[1].playing.is_none());
}

#[test]
fn persistent_clips_show_in_every_deck_and_can_be_put_back() {
    let (mut comp, mut rt) = fresh();
    let id0 = id(&comp, 0, 1, 0);
    let shown = |comp: &Comp, d, l, c| clip_at(comp, d, l, c).map(|c| c.id.clone());
    set_persistent(&mut comp, 1, 0, true);
    assert!(comp.decks[0].clips[1][0].is_none());
    assert!((0..comp.decks.len()).all(|d| shown(&comp, d, 1, 0).as_ref() == Some(&id0)));
    comp.deck = 1;
    let covered = id(&comp, 1, 1, 0);
    trigger(&comp, &mut rt, 1, 0);
    assert_eq!(playing_id(&rt, 1), Some(&*id0));
    add_column(&mut comp, &mut rt, 0);
    assert_eq!(shown(&comp, 1, 1, 1).as_ref(), Some(&id0));
    set_persistent(&mut comp, 1, 1, false);
    assert_eq!(id(&comp, 1, 1, 1), id0);
    assert!(comp.decks[1].clips[1].iter().flatten().any(|c| c.id == covered), "the covered clip moved to a free slot");
    assert!(reopened(&comp).persistent.is_empty());
}

#[test]
fn autopilot_play_specific_clip() {
    let (mut comp, mut rt) = fresh();
    let to = id(&comp, 0, 0, 3);
    let c = clip(&mut comp, 0, 0, 0);
    c.duration = 1.0;
    c.autopilot_action = "Play Specific Clip".into();
    c.autopilot_clip_id = Some(to);
    trigger(&comp, &mut rt, 0, 0);
    run(&mut comp, &mut rt, 1.2);
    assert_eq!(cols(&rt)[0], Some(3));
}

#[test]
fn beatloopr_repeats_the_chosen_number_of_beats() {
    let (mut comp, mut rt) = fresh();
    comp.tempo.bpm = 120.0;
    trigger(&comp, &mut rt, 0, 0);
    run(&mut comp, &mut rt, 2.0);
    clip(&mut comp, 0, 0, 0).beat_loop.on = true; // one beat: half a second = 0.05 of the clip
    let (mut lo, mut hi) = (1.0f64, 0.0f64);
    for _ in 0..300 {
        step(&mut comp, &mut rt, FRAME);
        lo = lo.min(pos(&rt, 0));
        hi = hi.max(pos(&rt, 0));
    }
    assert!(hi - lo <= 0.0501 && lo >= 0.19, "stayed within one beat ({lo:.3}..{hi:.3})");
    clip(&mut comp, 0, 0, 0).beat_loop.on = false;
    run(&mut comp, &mut rt, 2.0);
    assert!(pos(&rt, 0) > hi);
}

// ---------- groups ----------
#[test]
fn groups_keep_their_layers_together_and_are_never_left_empty() {
    let (mut comp, mut rt) = fresh();
    add_layer(&mut comp, &mut rt, &defaults(), 3);
    let gid = set_layer_group(&mut comp, &mut rt, 0, GroupChoice::New, &defaults()).unwrap();
    let third = comp.layers.iter().position(|l| l.name == "Layer 3").unwrap();
    set_layer_group(&mut comp, &mut rt, third, GroupChoice::Into(&gid), &defaults());
    assert_eq!(comp.layers.iter().map(|l| &*l.name).collect::<Vec<_>>(), ["Layer 1", "Layer 3", "Layer 2", "Layer 4"]);
    assert_eq!(group_members(&comp, &gid), [0, 1]);
    set_layer_group(&mut comp, &mut rt, 1, GroupChoice::None, &defaults());
    set_layer_group(&mut comp, &mut rt, 0, GroupChoice::None, &defaults()); // last one out: an empty layer takes its place
    assert_eq!(group_members(&comp, &gid).len(), 1);
    assert_eq!(comp.groups.len(), 1);
    ungroup(&mut comp, &mut rt, &gid);
    assert!(comp.groups.is_empty());
}

#[test]
fn what_happens_in_the_group_stays_in_the_group() {
    let (mut comp, mut rt) = fresh();
    let gid = set_layer_group(&mut comp, &mut rt, 1, GroupChoice::New, &defaults()).unwrap();
    set_layer_group(&mut comp, &mut rt, 2, GroupChoice::Into(&gid), &defaults());
    let visible = |comp: &Comp, rt: &Runtime| [0, 1, 2].map(|i| layer_visible(comp, rt, i));
    trigger_group_column(&comp, &mut rt, &gid, 1);
    assert_eq!(cols(&rt), [None, Some(1), Some(1)]);
    trigger(&comp, &mut rt, 0, 0);
    comp.layers[2].solo = true; // solo inside the group hides only its group mate
    assert_eq!(visible(&comp, &rt), [true, false, true]);
    comp.layers[2].solo = false;
    comp.groups[0].solo = true;
    assert_eq!(visible(&comp, &rt), [false, true, true]);
    comp.groups[0].solo = false;
    comp.groups[0].bypass = true;
    assert_eq!(visible(&comp, &rt), [true, false, false]);
    comp.groups[0].bypass = false;
    comp.groups[0].ignore_column_trigger = true;
    trigger_column(&comp, &mut rt, 3);
    assert_eq!(cols(&rt), [Some(3), Some(1), Some(1)]);
    comp.groups[0].locked = true;
    clear_group(&comp, &mut rt, &gid);
    assert!(rt.layers[1].playing.is_some() && rt.layers[2].playing.is_some());
    comp.groups[0].locked = false;
    clear_group(&comp, &mut rt, &gid);
    assert_eq!(cols(&rt), [Some(3), None, None]);
}

#[test]
fn group_speed_scales_its_clips_and_dragging_a_layer_onto_a_group_joins_it() {
    let (mut comp, mut rt) = fresh();
    let gid = set_layer_group(&mut comp, &mut rt, 2, GroupChoice::New, &defaults()).unwrap();
    comp.groups[0].speed = 2.0;
    trigger(&comp, &mut rt, 0, 0);
    trigger(&comp, &mut rt, 2, 0);
    run(&mut comp, &mut rt, 1.0);
    assert!((pos(&rt, 2) - 2.0 * pos(&rt, 0)).abs() < 1e-6);
    drop_layer(&mut comp, &mut rt, 0, 2, &defaults());
    assert_eq!(group_members(&comp, &gid).len(), 2);
    assert_eq!(reopened(&comp).groups.len(), 1);
}

// ---------- parameter animation ----------
fn anims(list: Vec<(&str, Anim)>) -> Option<super::super::types::Anims> {
    Some(list.into_iter().map(|(k, a)| (k.to_string(), a)).collect())
}

#[test]
fn animated_values_are_applied_for_the_frame_and_put_back_after() {
    let (mut comp, mut rt) = fresh();
    comp.tempo.bpm = 120.0;
    comp.layers[0].anims = anims(vec![("opacity", Anim::new(0.2, 0.8))]);
    let c = clip(&mut comp, 0, 0, 0);
    c.anims = anims(vec![("transform.x", Anim { mode: "clip".into(), ..Anim::new(-100.0, 100.0) }), ("source.hue", Anim { mode: "dashboard".into(), link: 2, ..Anim::new(0.0, 1.0) })]);
    c.dashboard = Some(vec![Dial { name: "own".into(), value: 0.75 }]);
    let own = c.id.clone();
    let mut fx = Effect::new("Blur");
    fx.anims = anims(vec![
        ("v0", Anim { mode: "dashboard".into(), link: 2, ..Anim::new(0.0, 1.0) }),
        ("v1", Anim { mode: "dashboard".into(), dash_id: Some(own), ..Anim::new(0.0, 1.0) }),
    ]);
    c.effects.push(fx);
    comp.dashboard[2].value = 0.25;
    trigger(&comp, &mut rt, 0, 0);
    run(&mut comp, &mut rt, 1.0); // 2 beats = half of a 4-beat ramp; clip at 10 % of 10 s
    let before = serde_json::to_string(&comp).unwrap();
    apply(&mut comp, &mut rt, Levels::default(), FRAME, None);
    assert!((comp.layers[0].opacity - 0.5).abs() < 0.02);
    let c = clip(&mut comp, 0, 0, 0);
    assert!((c.transform.x + 80.0).abs() < 3.0);
    assert_eq!((c.effects[0].values[0], c.effects[0].values[1], c.source.num("hue")), (0.25, 0.75, Some(0.25)));
    restore(&mut comp, &mut rt);
    assert_eq!(serde_json::to_string(&comp).unwrap(), before, "the saved state is untouched");
}

#[test]
fn audio_driven_animation_follows_the_level_and_falls_back_slowly() {
    let (mut comp, mut rt) = fresh();
    comp.anims = anims(vec![("master", Anim { mode: "audio".into(), band: "low".into(), fall: 1.0, ..Anim::new(0.0, 1.0) })]);
    apply(&mut comp, &mut rt, Levels { low: 0.8, ..Levels::default() }, 0.016, None);
    assert!((comp.master - 0.8).abs() < 1e-6);
    restore(&mut comp, &mut rt);
    apply(&mut comp, &mut rt, Levels::default(), 0.1, None);
    assert!((comp.master - 0.7).abs() < 1e-6, "fell to {}", comp.master);
    restore(&mut comp, &mut rt);
    assert_eq!(comp.master, 1.0);
}

#[test]
fn old_effect_animation_is_migrated() {
    let mut e = json!({ "kind": "Blur", "values": [0.3], "anim": [{ "type": "Sine", "beats": 2, "min": 0.1, "max": 0.9 }] });
    anim::migrate_effect(&mut e);
    assert!(e.get("anim").is_none());
    let e: Effect = serde_json::from_value(e).unwrap();
    let a = &e.anims.unwrap()["v0"];
    assert_eq!((a.beats, a.min), (2.0, 0.1));
}

// ---------- transport and size ----------
#[test]
fn smpte_transport_follows_the_timecode_minus_the_clip_offset() {
    let (mut comp, mut rt) = fresh();
    let c = clip(&mut comp, 0, 0, 0);
    c.transport = "SMPTE".into();
    c.smpte_offset = Some(3600.0);
    c.duration = 20.0;
    trigger(&comp, &mut rt, 0, 0);
    rt.timecode = Some(Timecode { running: true, time: 3605.0 });
    step(&mut comp, &mut rt, FRAME);
    assert!((pos(&rt, 0) - 0.25).abs() < 1e-9);
    rt.timecode = Some(Timecode { running: false, time: 3605.0 });
    run(&mut comp, &mut rt, 2.0);
    assert!((pos(&rt, 0) - 0.25).abs() < 1e-9, "holds while there is no signal");
    rt.timecode = Some(Timecode { running: true, time: 100.0 });
    step(&mut comp, &mut rt, FRAME);
    assert_eq!(pos(&rt, 0), 0.0, "before the offset the clip sits at its start");
}

#[test]
fn a_newly_added_clip_shows_at_its_own_pixel_size() {
    let new = |kind: &str| Clip::new(Source::new(json!({ "type": kind, "path": "/x" })), None);
    for kind in ["video", "image", "sequence"] {
        assert_eq!(new(kind).transform.fit, "Original");
    }
    // a clip saved with another choice keeps it
    let mut comp = Comp::default();
    let mut c = new("video");
    c.transform.fit = "Fit".into();
    comp.decks[0].clips[0][7] = Some(c);
    assert_eq!(clip(&mut reopened(&comp), 0, 0, 7).transform.fit, "Fit");
}
