//! Whose settings a panel shows. By id, so a panel or a window keeps to what it was opened for.
use super::*;
use crate::rules::anim::{Animated, COMP};
use crate::rules::types::{Anims, AudioEffect, Dial, Effect, Group, Layer};

#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    Comp,
    Group(String),
    Layer(String),
    Clip(String),
}

/// A part of the show that is found by its id.
pub trait Part: Sized + 'static {
    fn find<'a>(comp: &'a mut Comp, id: &str) -> Option<&'a mut Self>;
}
impl Part for Comp {
    fn find<'a>(comp: &'a mut Comp, _: &str) -> Option<&'a mut Self> {
        Some(comp)
    }
}
impl Part for Group {
    fn find<'a>(comp: &'a mut Comp, id: &str) -> Option<&'a mut Self> {
        comp.groups.iter_mut().find(|g| g.id == id)
    }
}
impl Part for Layer {
    fn find<'a>(comp: &'a mut Comp, id: &str) -> Option<&'a mut Self> {
        comp.layers.iter_mut().find(|l| l.id == id)
    }
}
impl Part for Clip {
    fn find<'a>(comp: &'a mut Comp, id: &str) -> Option<&'a mut Self> {
        comp.persistent.iter_mut().map(|p| &mut p.clip).chain(comp.decks.iter_mut().flat_map(|d| d.clips.iter_mut().flatten().flatten())).find(|c| c.id == id)
    }
}

fn clip<'a>(comp: &'a Comp, id: &str) -> Option<&'a Clip> {
    comp.persistent.iter().map(|p| &p.clip).chain(comp.decks.iter().flat_map(|d| d.clips.iter().flatten().flatten())).find(|c| c.id == id)
}

impl Of {
    pub fn id(&self) -> &str {
        match self {
            Of::Comp => COMP,
            Of::Group(id) | Of::Layer(id) | Of::Clip(id) => id,
        }
    }

    pub fn effects<'a>(&self, comp: &'a Comp) -> &'a [Effect] {
        match self {
            Of::Comp => Some(&comp.effects),
            Of::Group(id) => comp.groups.iter().find(|g| g.id == *id).map(|g| &g.effects),
            Of::Layer(id) => comp.layers.iter().find(|l| l.id == *id).map(|l| &l.effects),
            Of::Clip(id) => clip(comp, id).map(|c| &c.effects),
        }
        .map_or(&[], |v| v)
    }

    pub fn effects_mut<'a>(&self, comp: &'a mut Comp) -> Option<&'a mut Vec<Effect>> {
        match self {
            Of::Comp => Some(&mut comp.effects),
            Of::Group(id) => Group::find(comp, id).map(|g| &mut g.effects),
            Of::Layer(id) => Layer::find(comp, id).map(|l| &mut l.effects),
            Of::Clip(id) => Clip::find(comp, id).map(|c| &mut c.effects),
        }
    }

    pub fn audio_effects_mut<'a>(&self, comp: &'a mut Comp) -> Option<&'a mut Vec<AudioEffect>> {
        match self {
            Of::Comp => Some(&mut comp.audio_effects),
            Of::Clip(id) => Clip::find(comp, id).map(|c| &mut c.audio_effects),
            _ => None,
        }
    }

    /// Its dashboard, when it has one of its own.
    pub fn dials<'a>(&self, comp: &'a Comp) -> Option<&'a Vec<Dial>> {
        match self {
            Of::Comp => Some(&comp.dashboard),
            Of::Group(id) => comp.groups.iter().find(|g| g.id == *id)?.dashboard.as_ref(),
            Of::Layer(id) => comp.layers.iter().find(|l| l.id == *id)?.dashboard.as_ref(),
            Of::Clip(id) => clip(comp, id)?.dashboard.as_ref(),
        }
    }

    pub fn dial_mut<'a>(&self, comp: &'a mut Comp, i: usize) -> Option<&'a mut Dial> {
        match self {
            Of::Comp => Some(&mut comp.dashboard),
            _ => self.own_dials(comp)?.as_mut(),
        }?
        .get_mut(i)
    }

    pub fn own_dials<'a>(&self, comp: &'a mut Comp) -> Option<&'a mut Option<Vec<Dial>>> {
        match self {
            Of::Comp => None,
            Of::Group(id) => Group::find(comp, id).map(|g| &mut g.dashboard),
            Of::Layer(id) => Layer::find(comp, id).map(|l| &mut l.dashboard),
            Of::Clip(id) => Clip::find(comp, id).map(|c| &mut c.dashboard),
        }
    }

    pub fn anims<'a>(&self, comp: &'a Comp, fx: Option<&str>) -> Option<&'a Anims> {
        if let Some(fx) = fx {
            return self.effects(comp).iter().find(|e| e.id == fx)?.anims.as_ref();
        }
        match self {
            Of::Comp => comp.anims.as_ref(),
            Of::Group(id) => comp.groups.iter().find(|g| g.id == *id)?.anims.as_ref(),
            Of::Layer(id) => comp.layers.iter().find(|l| l.id == *id)?.anims.as_ref(),
            Of::Clip(id) => clip(comp, id)?.anims.as_ref(),
        }
    }

    /// Itself or one of its effects, as something with parameters.
    pub fn target<'a>(&self, comp: &'a mut Comp, fx: Option<&str>) -> Option<&'a mut dyn Animated> {
        if let Some(fx) = fx {
            return self.effects_mut(comp)?.iter_mut().find(|e| e.id == fx).map(|e| e as _);
        }
        match self {
            Of::Comp => Some(comp),
            Of::Group(id) => Group::find(comp, id).map(|g| g as _),
            Of::Layer(id) => Layer::find(comp, id).map(|l| l as _),
            Of::Clip(id) => Clip::find(comp, id).map(|c| c as _),
        }
    }

    /// Set a parameter by its key (see `Animated`).
    pub fn set(&self, comp: &mut Comp, fx: Option<&str>, key: &str, v: f64) {
        // a file can leave these out, so they may not be there yet
        if let (Some(k), None) = (key.strip_prefix("transform.a"), fx) {
            let extra = match self {
                Of::Comp => None,
                Of::Group(id) => Group::find(comp, id).map(|g| &mut g.transform.extra),
                Of::Layer(id) => Layer::find(comp, id).map(|l| &mut l.transform.extra),
                Of::Clip(id) => Clip::find(comp, id).map(|c| &mut c.transform.extra),
            };
            if let Some(extra) = extra {
                extra.insert(format!("a{k}"), v.into());
            }
            return;
        }
        if let (Of::Clip(id), Some(k), None) = (self, key.strip_prefix("source."), fx) {
            if let Some(c) = Clip::find(comp, id) {
                c.source.set(k, v);
            }
            return;
        }
        if let (Some(fx), Some(i)) = (fx, key.strip_prefix('v').and_then(|i| i.parse::<usize>().ok())) {
            if let Some(e) = self.effects_mut(comp).and_then(|l| l.iter_mut().find(|e| e.id == fx)) {
                let all: Vec<f64> = (0..e.values.len().max(i + 1)).map(|i| e.value(i)).collect();
                e.values = all;
                e.values[i] = v;
            }
            return;
        }
        if let Some(mut n) = self.target(comp, fx).and_then(|t| t.number(key)) {
            n.set(v);
        }
    }
}
