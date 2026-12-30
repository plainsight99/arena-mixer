//! Resolume Arena's OSC addresses and the shortcut targets they stand for (see `perform` in shortcuts.rs).
//! Arena counts layers, columns, clips, links and decks from 1; targets count from 0.
use super::fits;
use super::shortcuts::Event;

/// One row per address; `#` stands for a number, counted from 1 in the address and from 0 in the target.
const ROWS: &[(&str, &str)] = &[
    ("/composition/layers/#/clips/#/connect", "clip:#:#"),
    ("/composition/columns/#/connect", "column:#"),
    ("/composition/connectnextcolumn", "column:next"),
    ("/composition/connectprevcolumn", "column:prev"),
    ("/composition/layers/#/video/opacity", "layer:#:opacity"),
    ("/composition/layers/#/master", "layer:#:master"),
    ("/composition/layers/#/audio/volume", "layer:#:volume"),
    ("/composition/layers/#/bypassed", "layer:#:bypass"),
    ("/composition/layers/#/solo", "layer:#:solo"),
    ("/composition/layers/#/clear", "layer:#:clear"),
    ("/composition/layers/#/connectnextclip", "layer:#:next"),
    ("/composition/layers/#/connectprevclip", "layer:#:prev"),
    ("/composition/master", "comp:master"),
    ("/composition/speed", "comp:speed"),
    ("/composition/bypassed", "comp:bypass"),
    ("/composition/disconnectall", "comp:clear"),
    ("/composition/crossfader/phase", "xf:phase"),
    ("/composition/tempocontroller/tempotap", "tempo:tap"),
    ("/composition/tempocontroller/resync", "tempo:resync"),
    ("/composition/tempocontroller/tempo", "tempo:bpm"),
    ("/composition/tempocontroller/pause", "tempo:pause"),
    ("/composition/tempocontroller/tempopull", "tempo:pull"),
    ("/composition/tempocontroller/tempopush", "tempo:push"),
    ("/composition/dashboard/link#", "dash:#"),
    ("/composition/decks/#/select", "deck:#"),
];

/// The first argument of an OSC message.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arg {
    Number(f64),
    Bool(bool),
    Other,
}

fn fill(pattern: &str, numbers: &[usize]) -> String {
    numbers.iter().fold(pattern.to_string(), |s, n| s.replacen('#', &n.to_string(), 1))
}

/// An incoming Arena message as a shortcut target and an event, or None if the address isn't known. The value is
/// the first argument (0..1, a bare message counts as 1); a value above zero presses a button. `tempo:bpm` carries
/// the BPM spread over its whole range.
pub fn to_target(address: &str, first: Option<Arg>) -> Option<(String, Event)> {
    let (target, numbers) = ROWS.iter().find_map(|(a, t)| {
        let numbers: Option<Vec<usize>> = fits(a, address, '/')?.into_iter().map(|n| n.checked_sub(1)).collect();
        // Arena writes numbers without leading zeros, and counts from 1
        let numbers = numbers.filter(|_| !address.contains("/0") && !address.contains("link0"))?;
        Some((*t, numbers))
    })?;
    let value = match first {
        None | Some(Arg::Bool(true)) => 1.0,
        Some(Arg::Number(v)) if v.is_finite() => v.clamp(0.0, 1.0),
        _ => 0.0,
    };
    Some((fill(target, &numbers), Event::button(value, value > 0.0)))
}

/// The Arena address for a shortcut target, or None if Arena has no such address.
pub fn from_target(target: &str) -> Option<String> {
    ROWS.iter().find_map(|(a, t)| {
        let numbers: Vec<usize> = fits(t, target, ':')?.iter().map(|n| n + 1).collect();
        Some(fill(a, &numbers))
    })
}

#[cfg(test)]
mod tests {
    use super::super::shortcuts::is_fader;
    use super::*;

    /// Every Arena address the app understands, with the target it stands for.
    const PAIRS: &[(&str, &str)] = &[
        ("/composition/layers/3/clips/5/connect", "clip:2:4"),
        ("/composition/columns/4/connect", "column:3"),
        ("/composition/layers/2/video/opacity", "layer:1:opacity"),
        ("/composition/layers/2/master", "layer:1:master"),
        ("/composition/layers/2/audio/volume", "layer:1:volume"),
        ("/composition/layers/1/bypassed", "layer:0:bypass"),
        ("/composition/layers/1/solo", "layer:0:solo"),
        ("/composition/layers/12/clear", "layer:11:clear"),
        ("/composition/layers/1/connectnextclip", "layer:0:next"),
        ("/composition/layers/1/connectprevclip", "layer:0:prev"),
        ("/composition/master", "comp:master"),
        ("/composition/speed", "comp:speed"),
        ("/composition/bypassed", "comp:bypass"),
        ("/composition/disconnectall", "comp:clear"),
        ("/composition/crossfader/phase", "xf:phase"),
        ("/composition/tempocontroller/tempotap", "tempo:tap"),
        ("/composition/tempocontroller/resync", "tempo:resync"),
        ("/composition/tempocontroller/tempo", "tempo:bpm"),
        ("/composition/dashboard/link1", "dash:0"),
        ("/composition/dashboard/link8", "dash:7"),
        ("/composition/connectnextcolumn", "column:next"),
        ("/composition/connectprevcolumn", "column:prev"),
        ("/composition/decks/2/select", "deck:1"),
        ("/composition/tempocontroller/pause", "tempo:pause"),
        ("/composition/tempocontroller/tempopull", "tempo:pull"),
        ("/composition/tempocontroller/tempopush", "tempo:push"),
    ];

    fn event(address: &str, first: Option<Arg>) -> (f64, bool) {
        let e = to_target(address, first).unwrap().1;
        (e.value, e.pressed)
    }

    #[test]
    fn every_address_and_target_translate_both_ways() {
        assert_eq!(PAIRS.len(), 26);
        for (address, target) in PAIRS {
            let (t, e) = to_target(address, Some(Arg::Number(1.0))).unwrap_or_else(|| panic!("{address}"));
            assert_eq!((&*t, e.value, e.pressed), (*target, 1.0, true));
            assert_eq!(from_target(target).as_deref(), Some(*address));
        }
    }

    #[test]
    fn the_first_argument_is_the_value_clamped_to_0_to_1() {
        let at = |v| event("/composition/layers/1/video/opacity", Some(v));
        assert_eq!(at(Arg::Number(0.25)), (0.25, true));
        assert_eq!(at(Arg::Number(2.0)).0, 1.0);
        assert_eq!(at(Arg::Number(-1.0)).0, 0.0);
        assert_eq!(at(Arg::Other).0, 0.0);
    }

    #[test]
    fn buttons_are_pressed_when_the_value_is_above_zero() {
        let at = |v| event("/composition/layers/1/clips/1/connect", v).1;
        assert!(at(Some(Arg::Number(1.0))) && at(Some(Arg::Bool(true))) && at(Some(Arg::Number(0.5))));
        assert!(!at(Some(Arg::Number(0.0))) && !at(Some(Arg::Bool(false))));
        assert_eq!(event("/composition/layers/1/clips/1/connect", None), (1.0, true)); // bare trigger
    }

    #[test]
    fn tempo_carries_the_bpm_spread_over_20_to_500() {
        assert_eq!(event("/composition/tempocontroller/tempo", Some(Arg::Number(0.25))), (0.25, true));
    }

    #[test]
    fn unknown_or_malformed_addresses_give_nothing() {
        for a in [
            "/composition/layers/0/clear", // Arena counts from 1
            "/composition/layers/x/clear",
            "/composition/layers/01/clear",
            "/composition/layers/1/clips/0/connect",
            "/composition/layers/1/clear/extra",
            "/composition/dashboard/link0",
            "/composition/decks/0/select",
            "/composition/nothing",
            "/other/master",
            "composition/master",
            "",
        ] {
            assert!(to_target(a, Some(Arg::Number(1.0))).is_none(), "{a}");
        }
    }

    #[test]
    fn targets_arena_has_no_address_for_give_nothing() {
        for t in ["xf:a", "xf:b", "deck:next", "deck:prev", "layer:0:nope", "clip:0", "column:", "bogus", ""] {
            assert!(from_target(t).is_none(), "{t}");
        }
    }

    #[test]
    fn fader_targets_are_told_apart_from_buttons() {
        for t in ["layer:3:opacity", "layer:0:master", "layer:0:volume", "comp:master", "comp:speed", "xf:phase", "dash:2", "tempo:bpm"] {
            assert!(is_fader(t), "{t}");
        }
        for t in ["clip:0:0", "column:1", "layer:0:bypass", "comp:clear", "tempo:tap", "deck:0"] {
            assert!(!is_fader(t), "{t}");
        }
    }
}
