//! The effects there are, or the instruments, to choose one: written, by its group,
//! or by the arrows. It opens where it was asked for, with the keys in its field.

use std::path::{Path, PathBuf};

use auriscope::effects::{Effect, Kind, TABLE};
use auriscope::instrument;
use auriscope::project::Track;
use auriscope::scan::{self, Found};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Pixels, Point, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, anchored, deferred, div,
    point, px,
};

use crate::control::{Command, Part};
use crate::window::Shell;
use crate::{prefs, press, text, theme};

const WIDE: f32 = 500.0;
const HIGH: f32 = 400.0;

/// What is chosen here.
#[derive(Clone, PartialEq)]
enum Whose {
    /// Those that need the whole sound can't go on the master.
    Effect { master: bool },
    /// Of the track with this name.
    Instrument(String),
}

#[derive(Clone)]
enum Pick {
    Effect(&'static Kind),
    /// None: the track has no instrument.
    Instrument(Option<PathBuf>, Option<String>),
}

/// One that can be chosen.
#[derive(Clone)]
struct Row {
    /// It is under this.
    group: SharedString,
    label: SharedString,
    about: SharedString,
    /// Other names it is found by, as well as by its own.
    also: String,
    /// Of those that are as near to what is written, the lowest is first.
    place: usize,
    /// It can be taken.
    fits: bool,
    /// It is what there is already.
    is: bool,
    pick: Pick,
}

pub struct Adding {
    whose: Whose,
    /// Where it was asked for.
    at: Point<Pixels>,
    input: Entity<InputState>,
    all: Vec<Row>,
    /// The track has an instrument, that can be taken away.
    has: bool,
    group: Option<SharedString>,
    /// Which of those that are shown Enter takes.
    now: usize,
    list: ScrollHandle,
    _heard: [Subscription; 2],
}

impl Row {
    /// How well what is written says it: 0 is best. Every word of it is to be
    /// somewhere in what is known of it.
    fn says(&self, written: &str) -> Option<usize> {
        let label = self.label.to_lowercase();
        let all = format!("{label} {} {} {}", self.also, self.about, self.group);
        let all = all.to_lowercase();
        let words: Vec<_> = written.split_whitespace().map(str::to_lowercase).collect();
        if !words.iter().all(|w| all.contains(w)) {
            return None;
        }
        let first = words.first().map_or("", String::as_str);
        Some(match () {
            () if label.starts_with(first) || self.also.starts_with(first) => 0,
            () if label.contains(first) => 1,
            () => 2,
        })
    }
}

/// The effects, group after group.
fn effects(master: bool) -> Vec<Row> {
    let mut all: Vec<(usize, &'static Kind)> = TABLE.iter().enumerate().collect();
    all.sort_by_key(|(_, k)| k.group);
    let row = |(place, kind): (usize, &'static Kind)| {
        let fits = !master || !Effect::new(kind).whole();
        Row {
            group: kind.group.label().into(),
            label: kind.label.into(),
            about: if fits {
                kind.about
            } else {
                text::NOT_ON_MASTER
            }
            .into(),
            also: format!("{} {}", kind.key, kind.about),
            place,
            fits,
            is: false,
            pick: Pick::Effect(kind),
        }
    };
    all.into_iter().map(row).collect()
}

/// The plugins that play notes, and then their presets, each under its folder.
fn instruments(found: &[Found], folder: &Path, now: Option<&instrument::Instrument>) -> Vec<Row> {
    let all = found
        .iter()
        .filter(|f| f.plays || f.problem.is_some() || !f.scanned());
    let now = |f: &Found| now.filter(|n| n.plugin == f.plugin);
    let plugin = |f: &Found| {
        let about = match &f.problem {
            Some(why) => text::cannot_open(why),
            None if !f.scanned() => text::SCANNING.into(),
            None => {
                let known = [f.kinds.join(", "), f.maker.clone(), f.version.clone()];
                let known = known.into_iter().filter(|k| !k.is_empty());
                known.collect::<Vec<_>>().join(" · ")
            }
        };
        Row {
            group: text::INSTRUMENTS.into(),
            label: f.name.clone().into(),
            about: about.into(),
            also: instrument::Instrument::new(f.plugin.clone())
                .to_string()
                .to_lowercase(),
            place: 0,
            fits: f.scanned() && f.problem.is_none(),
            is: now(f).is_some(),
            pick: Pick::Instrument(Some(f.plugin.clone()), None),
        }
    };
    let mut rows: Vec<_> = all.clone().map(plugin).collect();
    // Those that can't be used are after the others.
    rows.sort_by_key(|r| !r.fits);
    for f in all.filter(|f| f.problem.is_none()) {
        for (name, _) in instrument::presets(folder, &f.plugin) {
            let (group, label) = instrument::parts(&name);
            rows.push(Row {
                group: match group {
                    "" => text::presets_of(&f.name).into(),
                    group => group.to_owned().into(),
                },
                label: label.to_owned().into(),
                about: text::preset_of(&f.name).into(),
                also: String::new(),
                place: 1,
                fits: true,
                is: now(f).is_some_and(|n| n.preset.as_ref() == Some(&name)),
                pick: Pick::Instrument(Some(f.plugin.clone()), Some(name.clone())),
            });
        }
    }
    rows
}

/// The groups there are, in their order, and how many are in each.
fn groups(all: &[Row]) -> Vec<(SharedString, usize)> {
    let mut groups: Vec<(SharedString, usize)> = Vec::new();
    for row in all {
        match groups.iter_mut().find(|g| g.0 == row.group) {
            Some(g) => g.1 += 1,
            None => groups.push((row.group.clone(), 1)),
        }
    }
    groups
}

/// Those to show, in their order: group after group, or the nearest to what is
/// written first.
fn found(all: &[Row], written: &str, group: Option<&SharedString>) -> Vec<Row> {
    let here = all.iter().filter(|r| group.is_none_or(|g| *g == r.group));
    let mut all: Vec<_> = here.filter_map(|r| Some((r.says(written)?, r))).collect();
    if !written.trim().is_empty() {
        all.sort_by_key(|(near, r)| (*near, r.place));
    }
    all.into_iter().map(|(_, r)| r.clone()).collect()
}

impl Whose {
    /// What is shown when nothing is written: all the effects, or the instruments
    /// without their presets.
    fn group(&self) -> Option<SharedString> {
        match self {
            Self::Effect { .. } => None,
            Self::Instrument(_) => Some(text::INSTRUMENTS.into()),
        }
    }
}

impl Adding {
    fn found(&self, cx: &gpui_kit::App) -> Vec<Row> {
        found(&self.all, &self.input.read(cx).value(), self.group.as_ref())
    }

    /// The next one that can be taken, or the one before.
    fn go(&mut self, down: bool, all: &[Row]) {
        let next = match down {
            true => (self.now + 1..all.len()).find(|i| all[*i].fits),
            false => (0..self.now.min(all.len())).rev().find(|i| all[*i].fits),
        };
        self.now = next.unwrap_or(self.now);
        self.list.scroll_to_item(self.now);
    }

    /// What there is already, or the first that can be taken: of what is written,
    /// that is the nearest.
    fn first(&mut self, all: &[Row], written: bool) {
        let is = all.iter().position(|r| r.is && !written);
        let first = is.or_else(|| all.iter().position(|r| r.fits));
        self.now = first.unwrap_or(0);
        self.list.scroll_to_item(is.unwrap_or(0));
    }
}

impl Shell {
    pub fn ask_effect(
        &mut self,
        at: Point<Pixels>,
        master: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask(Whose::Effect { master }, effects(master), at, window, cx);
    }

    pub fn ask_instrument(
        &mut self,
        at: Point<Pixels>,
        track: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let all = self.instruments(&track, cx);
        let project = self.studio.read(cx).project();
        let of = project.and_then(|p| Some(&p.tracks[p.track(&track)?]));
        let has = of.is_some_and(|t| t.instrument.is_some());
        self.ask(Whose::Instrument(track), all, at, window, cx);
        if let Some(a) = &mut self.adding {
            a.has = has;
        }
        self.scan(false, cx);
    }

    fn instruments(&self, track: &str, cx: &Context<Self>) -> Vec<Row> {
        let s = self.studio.read(cx);
        let track: Option<&Track> = s
            .project()
            .and_then(|p| p.track(track).map(|i| &p.tracks[i]));
        let now = track.and_then(|t| t.instrument.as_ref());
        instruments(&self.plugins, &s.prefs.instruments(), now)
    }

    /// The plugins there are; `again`: those that are known are asked too.
    fn scan(&mut self, again: bool, cx: &mut Context<Self>) {
        let Some(kept) = prefs::plugins().filter(|_| !self.scanning) else {
            return;
        };
        self.scanning = true;
        let folder = self.studio.read(cx).prefs.instruments();
        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || {
            scan::scan(&folder, &kept, again, |all| {
                tx.send_blocking(all.to_vec()).ok();
            });
        });
        cx.spawn(async move |this, cx| {
            while let Ok(all) = rx.recv().await {
                this.update(cx, |this, cx| this.scanned(all, cx)).ok();
            }
            this.update(cx, |this, cx| {
                this.scanning = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn scanned(&mut self, all: Vec<Found>, cx: &mut Context<Self>) {
        self.plugins = all;
        let track = self.adding.as_ref().and_then(|a| match &a.whose {
            Whose::Instrument(track) => Some(track.clone()),
            Whose::Effect { .. } => None,
        });
        let rows = track.map(|t| self.instruments(&t, cx));
        if let (Some(rows), Some(a)) = (rows, &mut self.adding) {
            let none = a.all.is_empty();
            a.all = rows;
            let all = a.found(cx);
            if none || a.now >= all.len() {
                let written = !a.input.read(cx).value().is_empty();
                a.first(&all, written);
            }
        }
        cx.notify();
    }

    fn ask(
        &mut self,
        whose: Whose,
        all: Vec<Row>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let find = match whose {
            Whose::Effect { .. } => text::FIND_EFFECT,
            Whose::Instrument(_) => text::FIND_INSTRUMENT,
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(find));
        input.update(cx, |i, cx| i.focus(window, cx));
        let written = cx.subscribe(&input, |this, input, e: &InputEvent, cx| {
            if let (InputEvent::Change, Some(a)) = (e, &mut this.adding) {
                // What is written is looked for in all of them.
                let written = !input.read(cx).value().is_empty();
                match written {
                    true => a.group = None,
                    false if a.group.is_none() => a.group = a.whose.group(),
                    false => {}
                }
                let all = a.found(cx);
                a.first(&all, written);
                cx.notify();
            }
        });
        // Before the field has them: there they would move in the text.
        let (shell, here) = (cx.entity().downgrade(), window.window_handle());
        let keys = cx.intercept_keystrokes(move |e, window, cx| {
            if window.window_handle() != here {
                return;
            }
            let ours = shell.update(cx, |this, cx| this.adding_key(&e.keystroke.key, window, cx));
            if ours.unwrap_or(false) {
                cx.stop_propagation();
            }
        });
        let mut new = Adding {
            group: whose.group(),
            whose,
            at,
            input,
            all,
            has: false,
            now: 0,
            list: ScrollHandle::new(),
            _heard: [written, keys],
        };
        new.first(&found(&new.all, "", new.group.as_ref()), false);
        self.adding = Some(new);
        cx.notify();
    }

    /// Whether the key was for the list.
    fn adding_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(a) = &mut self.adding else {
            return false;
        };
        let all = a.found(cx);
        match key {
            "up" | "down" => a.go(key == "down", &all),
            "enter" => {
                if let Some(row) = all.get(a.now).filter(|r| r.fits) {
                    self.take(row.pick.clone(), window, cx);
                }
            }
            "escape" => self.not_adding(window, cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    fn not_adding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn take(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        let whose = self.adding.as_ref().map(|a| a.whose.clone());
        self.not_adding(window, cx);
        match (pick, whose) {
            (Pick::Effect(kind), _) => self.add_effect(kind, cx),
            (Pick::Instrument(plugin, preset), Some(Whose::Instrument(track))) => {
                self.set_instrument(track, plugin, preset, cx);
            }
            _ => {}
        }
    }

    fn set_instrument(
        &mut self,
        track: String,
        plugin: Option<PathBuf>,
        preset: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let s = self.studio.read(cx);
        let now = s
            .project()
            .and_then(|p| p.tracks[p.track(&track)?].instrument.as_ref());
        // It is there: as it is set it stays.
        let there = preset.is_none() && now.map(|i| &i.plugin) == plugin.as_ref();
        // One with no preset is to be set at once.
        let show = plugin.is_some() && preset.is_none();
        let track = Some(track);
        let suite = self.suite.clone();
        // The commands may change this window too.
        cx.defer(move |cx| {
            if !there {
                let set = Command::Instrument {
                    name: plugin.map(|p| p.to_string_lossy().into_owned()),
                    track: track.clone(),
                    preset,
                };
                if let Err(e) = suite.run(set, cx) {
                    return suite.complain(&e, cx);
                }
            }
            if show {
                suite.press(Command::ShowInstrument { on: true, track }, cx);
            }
        });
    }

    fn add_effect(&mut self, kind: &'static Kind, cx: &mut Context<Self>) {
        let suite = self.suite.clone();
        // The commands may change this window too.
        cx.defer(move |cx| {
            let kind = kind.key.to_owned();
            match suite.run(Command::AddEffect { kind }, cx) {
                Err(e) => suite.complain(&e, cx),
                // By hand it is to be turned at once.
                Ok(()) if suite.part(cx) == Part::Studio => {
                    let last = suite.studio.read(cx).racked().map(|r| r.1.len());
                    suite.press(Command::ShowEffect { number: last }, cx);
                }
                Ok(()) => {}
            }
        });
    }
}

fn heading(label: impl Into<SharedString>, first: bool) -> gpui_kit::Div {
    div()
        .px_2()
        .pt(px(if first { 2. } else { 10. }))
        .pb_1()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::dim())
        .child(label.into())
}

pub fn panel(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let a = shell.adding.as_ref()?;
    let written = !a.input.read(cx).value().trim().is_empty();
    let all = a.found(cx);
    let group = |i: usize, group: Option<SharedString>, many: usize| {
        let on = a.group == group;
        h_flex()
            .id(("group", i))
            .h(px(28.))
            .flex_none()
            .px_2()
            .gap_2()
            .justify_between()
            .rounded(px(5.))
            .text_size(px(13.))
            .cursor_pointer()
            .map(|d| match on {
                true => d.bg(theme::accent().opacity(0.20)),
                false => d.hover(|d| d.bg(theme::card())),
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(group.clone().unwrap_or(text::ALL.into())),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(theme::dim())
                    .child(many.to_string()),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(a) = &mut this.adding {
                    a.group.clone_from(&group);
                    a.input.update(cx, |i, cx| {
                        i.set_value("", window, cx);
                        i.focus(window, cx);
                    });
                    a.first(&found(&a.all, "", group.as_ref()), false);
                    cx.notify();
                }
            }))
    };
    let named = groups(&a.all).into_iter().map(|(g, many)| (Some(g), many));
    let own = a.whose.group();
    let everything = own.is_none().then_some((None, a.all.len()));
    let mut groups: Vec<_> = everything
        .into_iter()
        .chain(named)
        .enumerate()
        .map(|(i, (g, many))| group(i, g, many).into_any_element())
        .collect();
    // After the instruments, those are of presets.
    if own.is_some() && groups.len() > 1 {
        groups.insert(1, heading(text::PRESETS, false).into_any_element());
    }
    let rows = all.iter().enumerate().map(|(i, row)| {
        let fits = row.fits;
        // Its group is over the first of it, when they are group after group.
        let new = i == 0 || all[i - 1].group != row.group;
        let title =
            (a.group.is_none() && !written && new).then(|| heading(row.group.clone(), i == 0));
        let pick = row.pick.clone();
        let label = h_flex()
            .justify_between()
            .text_size(px(13.5))
            .child(row.label.clone())
            .when(row.is, |h| {
                h.child(
                    Icon::new(IconName::Check)
                        .small()
                        .text_color(theme::accent()),
                )
            });
        let row = v_flex()
            .id(("row", i))
            .px_2()
            .py_1()
            .rounded(px(5.))
            .when(i == a.now && fits, |d| d.bg(theme::accent().opacity(0.20)))
            .child(label)
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme::dim())
                    .truncate()
                    .child(row.about.clone()),
            )
            // Why it can't be is longer than a line.
            .when(!fits, |d| {
                let why = row.about.clone();
                d.tooltip(move |window, cx| Tooltip::new(why.clone()).build(window, cx))
            })
            .map(|d| match fits {
                false => d.opacity(0.45),
                true => d
                    .cursor_pointer()
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Some(a) = this.adding.as_mut().filter(|a| a.now != i) {
                            a.now = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.take(pick.clone(), window, cx);
                    })),
            });
        v_flex().flex_none().children(title).child(row)
    });
    let none = all.is_empty().then(|| {
        div()
            .p_3()
            .text_size(px(13.))
            .text_color(theme::dim())
            .child(match &a.whose {
                Whose::Effect { .. } => text::NO_SUCH_EFFECT.into(),
                Whose::Instrument(_) if !a.all.is_empty() => text::NO_SUCH_INSTRUMENT.into(),
                Whose::Instrument(_) if shell.scanning => text::SCANNING.into(),
                Whose::Instrument(_) => {
                    let folder = shell.studio.read(cx).prefs.instruments();
                    text::no_plugins(&folder.join("plugins"))
                }
            })
    });
    let foot = matches!(a.whose, Whose::Instrument(_)).then(|| {
        let none = press::button("no-instrument")
            .ghost()
            .small()
            .label(text::REMOVE_INSTRUMENT)
            .on_click(cx.listener(|this, _, window, cx| {
                this.take(Pick::Instrument(None, None), window, cx);
            }));
        let scanning = shell.scanning;
        let again = press::button("scan-again")
            .ghost()
            .small()
            .icon(IconName::RefreshCw)
            .label(if scanning { text::SCANNING } else { text::SCAN })
            .disabled(scanning)
            .on_click(cx.listener(|this, _, _, cx| this.scan(true, cx)));
        h_flex()
            .flex_none()
            .p_1()
            .border_t_1()
            .border_color(theme::line())
            .child(again)
            .child(div().flex_1())
            .when(a.has, |h| h.child(none))
    });
    let card = v_flex()
        .id("adding")
        .occlude()
        .w(px(WIDE))
        .h(px(HIGH))
        .rounded(px(10.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::panel())
        .shadow_lg()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div().p_2().border_b_1().border_color(theme::line()).child(
                Input::new(&a.input)
                    .appearance(false)
                    .small()
                    .prefix(Icon::new(IconName::Search).small()),
            ),
        )
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .items_stretch()
                .child(
                    v_flex()
                        .w(px(164.))
                        .flex_none()
                        .p_2()
                        .gap_0p5()
                        .id("adding-groups")
                        .overflow_y_scroll()
                        .border_r_1()
                        .border_color(theme::line())
                        .children(groups),
                )
                .child(
                    v_flex()
                        .id("adding-list")
                        .flex_1()
                        .min_w_0()
                        .p_2()
                        .overflow_y_scroll()
                        .track_scroll(&a.list)
                        .children(rows)
                        .children(none),
                ),
        )
        .children(foot);
    let near = anchored()
        .position(a.at + point(px(0.), px(4.)))
        .snap_to_window_with_margin(px(8.))
        .child(card);
    // Pressing beside it only closes it.
    let over = div()
        .id("adding-over")
        .absolute()
        .inset_0()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                // Or the press takes the keys again.
                window.prevent_default();
                this.not_adding(window, cx);
            }),
        )
        .child(near);
    Some(deferred(over).with_priority(1).into_any_element())
}

#[cfg(test)]
mod tests {
    use auriscope::effects::Group;

    use super::*;

    fn keys(written: &str, group: Option<Group>) -> Vec<&'static str> {
        let group = group.map(|g| g.label().into());
        let all = found(&effects(false), written, group.as_ref());
        let key = |r: Row| match r.pick {
            Pick::Effect(kind) => kind.key,
            Pick::Instrument(..) => panic!("no effect"),
        };
        all.into_iter().map(key).collect()
    }

    #[test]
    fn an_effect_is_found_by_name_by_group_and_by_what_it_does() {
        assert_eq!(keys("", None).len(), TABLE.len());
        assert_eq!(keys("REV", None)[..2], ["reverb", "reverse"]);
        assert_eq!(keys("eq", None)[0], "eq");
        assert_eq!(keys("cave", None), ["reverb"]);
        assert_eq!(keys("echo", None)[0], "delay");
        assert!(keys("pitch", None).starts_with(&["pitch"]));
        assert!(keys("nothing like it", None).is_empty());
        assert_eq!(keys("", Some(Group::Space)), ["delay", "reverb"]);
        // Each group has some, and all of them are in one.
        let all: usize = Group::ALL.map(|g| keys("", Some(g)).len()).iter().sum();
        assert_eq!(all, TABLE.len());
        assert!(Group::ALL.iter().all(|g| !keys("", Some(*g)).is_empty()));
    }

    #[test]
    fn an_instrument_is_found_with_its_presets() {
        let dir = std::env::temp_dir().join(format!("auriscope-find-{}", std::process::id()));
        for f in ["Kits/Rock", "Kits/Jazz", "Init"] {
            let f = dir.join(format!("presets/Drums/{f}.vstpreset"));
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "").unwrap();
        }
        let one = |name: &str, more: &str| -> Found {
            let base = r#""maker":"M","version":"1","kinds":["Drum"],"changed":1"#;
            let text = format!(r#"{{"plugin":"/p/{name}.vst3","name":"{name}",{base},{more}}}"#);
            serde_json::from_str(&text).unwrap()
        };
        let all = [
            one("Broken", r#""plays":false,"problem":"it broke""#),
            one("Drums", r#""plays":true"#),
            one("Echo", r#""plays":false"#),
        ];
        let mut now = instrument::Instrument::new("/p/Drums.vst3".into());
        now.preset = Some("Kits/Jazz".into());
        let rows = instruments(&all, &dir, Some(&now));
        let names =
            |rows: &[Row]| -> Vec<String> { rows.iter().map(|r| r.label.to_string()).collect() };
        assert_eq!(names(&rows), ["Drums", "Broken", "Init", "Jazz", "Rock"]);
        assert_eq!(rows[0].about, "Drum · M · 1");
        assert!(
            !rows[1].fits && rows[0].is && rows[3].is && rows.iter().filter(|r| r.is).count() == 2
        );
        let many: Vec<_> = groups(&rows).into_iter().map(|g| g.1).collect();
        assert_eq!(many, [2, 1, 2]);
        assert_eq!(names(&found(&rows, "rock", None)), ["Rock"]);
        assert_eq!(names(&found(&rows, "drums", None))[0], "Drums");
        assert_eq!(names(&found(&rows, "kits drums", None)), ["Jazz", "Rock"]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
