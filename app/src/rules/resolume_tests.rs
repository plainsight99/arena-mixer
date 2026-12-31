use super::super::model::{trigger, update};
use super::*;

#[test]
fn homography_maps_the_four_corners() {
    let src = [[0.0, 0.0], [100.0, 0.0], [100.0, 50.0], [0.0, 50.0]];
    let dst = [[10.0, 5.0], [90.0, 0.0], [110.0, 60.0], [0.0, 40.0]];
    let h = homography(&src, &dst).unwrap();
    for (p, want) in src.iter().zip(dst) {
        assert!(dist(apply_h(&h, *p), want) < 1e-6);
    }
}

#[test]
fn mixer_names() {
    for (arena, ours) in [("Add", Some("Add")), ("HardLight", Some("Hard Light")), ("Add50", Some("50 Add")), ("MixToWhite", Some("to White")), ("LumaKeyI", Some("Luma Key I")), ("Nonsense", None)] {
        assert_eq!(blend_name(Some(arena)).as_deref(), ours);
    }
}

fn rounded(p: Pt) -> Pt {
    p.map(round)
}
fn mentions(notes: &[String], what: &str) -> bool {
    notes.iter().any(|n| n.contains(what))
}

#[test]
fn an_advanced_output_preset_becomes_screens_and_slices() {
    let comp = Comp::default(); // 1280 × 720: a third of the preset's composition
    let Screens { screens, notes } = import_advanced_output(include_str!("testdata/advanced.xml"), &comp).unwrap();
    let s = &screens[0];
    assert_eq!((&*s.name, s.width, s.height, s.opacity, s.contrast), ("Wall", 1920.0, 1200.0, 0.8, 1.5));
    assert_eq!(s.extra["resolumeDisplay"], "Display 2");
    let [flat, bent] = &s.slices[..] else { panic!("two slices") };
    assert_eq!(flat.input.map(round), [640.0, 0.0, 640.0, 360.0]);
    assert_eq!(flat.corners.map(rounded), [[120.0, 90.0], [480.0, 110.0], [520.0, 320.0], [80.0, 300.0]]);
    assert!(flat.warp.is_none() && flat.flip_h);
    let warp = bent.warp.as_ref().unwrap();
    assert_eq!((&*warp.mode, warp.cols, warp.rows, warp.points.len()), ("Linear", 2, 2, 9));
    assert_eq!(rounded(warp.points[4]), [340.0, 230.0]);
    assert!(mentions(&notes, "Polygon") && mentions(&notes, "scaled"));
    assert!(import_advanced_output("<Composition/>", &comp).is_err_and(|e| e.contains("Advanced Output")));
}

#[test]
fn a_composition_file_becomes_layers_decks_and_clips() {
    let Composition { mut comp, notes, files } = import_composition(include_str!("testdata/show.avc"), &Defaults::default()).unwrap();
    assert_eq!((&*comp.name, comp.width, comp.height, comp.tempo.bpm, comp.deck, comp.master), ("show", 3840.0, 2160.0, 117.5, 1, 1.0));
    assert!(mentions(&notes, "master fader set to 100 % (the file had it at 34 %)"));
    assert_eq!(comp.decks.iter().map(|d| &*d.name).collect::<Vec<_>>(), ["First", "Second"]);
    assert_eq!((comp.layers.len(), comp.columns.len()), (2, 3));
    let top = &comp.layers[1];
    assert_eq!((&*top.blend, top.opacity, top.master, top.transform.x, top.transform.y), ("Lighten", 1.0, 1.0, 960.0, -540.0));
    let [e] = &comp.effects[..] else { panic!("one effect") };
    assert_eq!((&*e.kind, e.mix, e.values[1]), ("Brightness & Contrast", 0.5, 1.2));
    let c = comp.decks[1].clips[1][2].as_ref().unwrap();
    assert_eq!((&*c.name, c.source.str("type"), c.source.str("path"), c.audio.path.as_deref()), ("Loop", "video", "/v/loop.mov", Some("/a/song.wav")));
    assert_eq!((c.speed, c.direction, &*c.play_mode, &*c.play_mode_away, c.in_point, c.out_point), (2.0, -1, "Bounce", "Relative", 0.25, 0.75));
    assert_eq!((c.transform.scale, c.video.g, c.video.width, c.video.height, &*c.video.blend), (0.5, false, 1728.0, 1080.0, "Add"));
    assert_eq!(c.effects.iter().map(|e| &*e.kind).collect::<Vec<_>>(), ["Flip"]);
    assert!(comp.decks[1].clips[0][0].is_none(), "a Syphon clip leaves its slot empty");
    assert_eq!(comp.decks[1].clips[0][1].as_ref().unwrap().source.str("text"), "Hello");
    assert_eq!(comp.decks[0].clips[0][0].as_ref().unwrap().source.str("type"), "image");
    assert_eq!(files, 3);
    assert!(mentions(&notes, "Syphon") && mentions(&notes, "Weird"));
    let mut rt = Runtime::new(&comp);
    trigger(&comp, &mut rt, 1, 2);
    update(&mut comp, &mut rt, 0.1, 10.0, &|_| None);
    assert!(rt.layers[1].playing.is_some());
}

#[test]
fn a_bypassed_effect_stays_bypassed_and_levels_values_are_carried_over() {
    let comp = import_composition(include_str!("testdata/effects.avc"), &Defaults::default()).unwrap().comp;
    assert_eq!(comp.effects.iter().map(|e| (&*e.kind, e.bypass)).collect::<Vec<_>>(), [("Levels", false), ("Brightness & Contrast", true)]);
    for (v, want) in comp.effects[0].values.iter().zip([-0.2, 1.0, 1.5]) {
        assert!((v - want).abs() < 1e-9);
    }
}

#[test]
fn a_preference_file_names_its_preset() {
    let dir = crate::files::tests::Folder::new();
    let pointer = r#"<?xml version="1.0"?><ScreenSetup name="ScreenSetup" presetFile="Club"><versionInfo name="Resolume Arena"/></ScreenSetup>"#;
    dir.file("Preferences/AdvancedOutput.xml", pointer);
    let at = |name: &str| crate::files::advanced_output(&dir.0.join(name));
    assert!(at("Preferences/AdvancedOutput.xml").is_err_and(|e| e.contains("\"Club\"")));
    dir.file("Presets/Advanced Output/Club.xml", include_str!("testdata/advanced.xml"));
    let text = at("Preferences/AdvancedOutput.xml").unwrap();
    assert_eq!(import_advanced_output(&text, &Comp::default()).unwrap().screens[0].name, "Wall");
    assert_eq!(at("Presets/Advanced Output/Club.xml").unwrap(), text, "a preset itself is read as it is");
}

/// A show and its map as this app sees them: what the import says, and both as files of this app.
#[test]
#[ignore = "needs files of Resolume: set ARENA_AVC, ARENA_MAP and ARENA_OUT (a folder)"]
fn a_show_of_your_own() {
    let var = |k| std::path::PathBuf::from(std::env::var_os(k).unwrap());
    let show = import_composition(&std::fs::read_to_string(var("ARENA_AVC")).unwrap(), &Defaults::default()).unwrap();
    let map = import_advanced_output(&crate::files::advanced_output(&var("ARENA_MAP")).unwrap(), &show.comp).unwrap();
    println!("show: {} files\n  {}\nmap:\n  {}", show.files, show.notes.join("\n  "), map.notes.join("\n  "));
    for s in &map.screens {
        println!("{} {}x{}", s.name, s.width, s.height);
        s.slices.iter().for_each(|x| println!("  {} in {:?} corners {:?} warp {:?}", x.name, x.input, x.corners, x.warp.as_ref().map(|w| (&w.mode, w.cols, w.rows))));
    }
    let save = |name: &str, v: serde_json::Value| std::fs::write(var("ARENA_OUT").join(name), v.to_string()).unwrap();
    save("show.json", serde_json::to_value(&show.comp).unwrap());
    save("advanced_output.json", serde_json::to_value(&map.screens).unwrap());
}
