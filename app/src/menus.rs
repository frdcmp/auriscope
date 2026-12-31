//! What the right button of the mouse opens in the Studio: on a track, a clip, a
//! marker, an effect, or where there is nothing. What is under it is chosen first.

use auriscope::project::{MASTER, Project, Rack, bare};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Side, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, DismissEvent, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, MouseDownEvent, ParentElement as _, Pixels, Point, SharedString, Styled as _,
    Subscription, WeakEntity, Window, anchored, deferred, div, px,
};

use crate::control::Command;
use crate::stage::{What, near_stop};
use crate::suite::Suite;
use crate::track::{
    self, flag_at, hold, lane_at, on_master, reference_at, ruler, section_at, time_at,
};
use crate::window::Shell;
use crate::{keys, press, text, theme};

/// The one that is open.
pub struct Open {
    at: Point<Pixels>,
    menu: Entity<PopupMenu>,
    _closed: Subscription,
}

/// The rows of a menu, and what each does.
#[derive(Clone)]
struct Rows {
    suite: Suite,
    shell: WeakEntity<Shell>,
}

impl Rows {
    /// With the first of the keys of `key`, if it has any.
    fn shown(label: impl Into<SharedString>, key: &'static str, yes: bool) -> PopupMenuItem {
        let label = label.into();
        let name = label.clone();
        let row = PopupMenuItem::element(move |_, _| {
            h_flex()
                .flex_1()
                .justify_between()
                .gap_6()
                .child(label.clone())
                .children(keys::first(key).map(|k| {
                    let ink = theme::dim().opacity(if yes { 1.0 } else { 0.5 });
                    div().text_size(px(11.5)).text_color(ink).child(k)
                }))
        });
        let row = row.accessibility_label(name);
        row.disabled(!yes).icon(press::over(yes))
    }

    fn run(
        &self,
        label: impl Into<SharedString>,
        key: &'static str,
        yes: bool,
        command: Command,
    ) -> PopupMenuItem {
        self.all(label, key, yes, vec![command])
    }

    /// One after the other.
    fn all(
        &self,
        label: impl Into<SharedString>,
        key: &'static str,
        yes: bool,
        commands: Vec<Command>,
    ) -> PopupMenuItem {
        let suite = self.suite.clone();
        Self::shown(label, key, yes).on_click(move |_, _, cx| {
            for c in &commands {
                suite.press(c.clone(), cx);
            }
        })
    }

    fn ask(
        &self,
        label: impl Into<SharedString>,
        yes: bool,
        what: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> PopupMenuItem {
        let shell = self.shell.clone();
        Self::shown(label, "", yes).on_click(move |_, window, cx| {
            shell.update(cx, |this, cx| what(this, window, cx)).ok();
        })
    }

    /// Everything that can be added under the tracks.
    fn add(&self, menu: PopupMenu) -> PopupMenu {
        // Mono; the rings by its name make it stereo.
        let track = Command::AddTrack {
            name: None,
            stereo: false,
        };
        let group = Command::AddGroup {
            name: None,
            of: None,
        };
        let folder = Command::AddFolder {
            name: None,
            of: None,
        };
        menu.item(self.run(text::ADD_AUDIO, "add_track", true, track))
            .item(self.run(text::ADD_GROUP, "", true, group))
            .item(self.run(text::ADD_FOLDER, "add_folder", true, folder))
            .separator()
            .item(self.ask(text::ADD_SCRIPT, true, |this, _, cx| {
                this.ask_sounds(None, cx)
            }))
    }
}

/// What is under the **+** of the tracks.
pub fn add(suite: &Suite, shell: WeakEntity<Shell>, menu: PopupMenu) -> PopupMenu {
    let suite = suite.clone();
    Rows { suite, shell }.add(menu)
}

/// Where a track can go, the one it goes to ticked, and a new group.
pub struct Outputs {
    track: String,
    to: Vec<(String, bool)>,
}

impl Outputs {
    pub fn of(p: &Project, track: usize) -> Option<Self> {
        let now = p.output(track);
        // Not into itself, by any way.
        let below = p.below(track);
        let mut to = vec![(MASTER.to_owned(), now.is_none())];
        for (i, g) in p.tracks.iter().enumerate() {
            if g.group && i != track && !below.contains(&i) {
                to.push((g.name.clone(), Some(i) == now));
            }
        }
        let track = p.tracks.get(track)?.name.clone();
        Some(Self { track, to })
    }

    pub fn menu(&self, suite: &Suite, menu: PopupMenu) -> PopupMenu {
        let press = |item: PopupMenuItem, command: Command| {
            let suite = suite.clone();
            item.on_click(move |_, _, cx| suite.press(command.clone(), cx))
        };
        let track = Some(self.track.clone());
        let menu = self.to.iter().fold(menu, |menu, (to, is)| {
            let (to, track) = (to.clone(), track.clone());
            let item = press::item(to.clone(), true).checked(*is);
            menu.item(press(item, Command::Output { to, track }))
        });
        let new = Command::AddGroup {
            name: None,
            of: track,
        };
        menu.separator()
            .item(press(press::item(text::NEW_GROUP, true), new))
    }
}

/// The folders a track can be in, the one it is in ticked, and a new one.
struct Folders {
    track: String,
    to: Vec<(Option<String>, bool)>,
}

impl Folders {
    fn of(p: &Project, track: usize) -> Self {
        let (now, within) = (p.folder_of(track), p.within(track));
        let mut to = vec![(None, now.is_none())];
        for (i, f) in p.tracks.iter().enumerate() {
            if f.folder && i != track && !within.contains(&i) {
                to.push((Some(f.name.clone()), Some(i) == now));
            }
        }
        let track = p.tracks[track].name.clone();
        Self { track, to }
    }

    fn menu(&self, rows: &Rows, menu: PopupMenu) -> PopupMenu {
        let track = Some(self.track.clone());
        let menu = self.to.iter().fold(menu, |menu, (folder, is)| {
            let label = folder.clone().unwrap_or_else(|| text::NO_FOLDER.into());
            let (folder, track) = (folder.clone(), track.clone());
            let item = rows.run(label, "", true, Command::ToFolder { folder, track });
            menu.item(item.checked(*is))
        });
        let new = Command::AddFolder {
            name: None,
            of: track,
        };
        menu.separator()
            .item(rows.run(text::NEW_FOLDER, "", true, new))
    }
}

/// Where a track is in the list, from 1, and how many there are, with the master.
fn places(p: &Project, track: usize) -> (usize, usize) {
    let all = p.listed();
    let at = all.iter().position(|i| *i == track);
    (at.unwrap_or(0) + 1, all.len())
}

impl Shell {
    fn rows(&self, cx: &Context<Self>) -> Rows {
        Rows {
            suite: self.suite.clone(),
            shell: cx.entity().downgrade(),
        }
    }

    fn open_menu(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
        with: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu,
    ) {
        let back = self.focus.clone();
        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
            let menu = menu.action_context(back).check_side(Side::Right);
            with(menu, window, cx)
        });
        let closed = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.menu = None;
            cx.notify();
        });
        // Or the press that opened it gives the keys to what was pressed.
        window.prevent_default();
        menu.focus_handle(cx).focus(window, cx);
        self.menu = Some(Open {
            at,
            menu,
            _closed: closed,
        });
        cx.notify();
    }

    /// Nothing is changed while somebody is speaking.
    fn no_menu(&self, cx: &App) -> bool {
        self.studio.read(cx).recording()
    }

    /// Under the tracks, where there is nothing.
    pub fn add_menu(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if self.no_menu(cx) {
            return;
        }
        let rows = self.rows(cx);
        self.open_menu(e.position, window, cx, |menu, _, _| rows.add(menu));
    }

    pub fn track_menu(
        &mut self,
        i: usize,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if self.no_menu(cx) {
            return;
        }
        self.typing = None;
        let which = (i + 1).to_string();
        self.run(Command::Track { which }, cx);
        let s = self.studio.read(cx);
        let Some(p) = s.project() else { return };
        let Some(t) = p.tracks.get(i).cloned() else {
            return;
        };
        let has = s.references.iter().any(|r| r.1.lane == i);
        let only = p.only_track(i);
        let (at, many) = places(p, i);
        let outputs = Outputs::of(p, i);
        let folders = Folders::of(p, i);
        let rows = self.rows(cx);
        self.open_menu(e.position, window, cx, move |menu, window, cx| {
            let name = t.name.clone();
            let menu = menu.item(rows.ask(text::RENAME, true, move |this, window, cx| {
                this.start_typing(What::Track, name.clone(), window, cx);
            }));
            let hand = || Some(press::over(true));
            let suite = rows.suite.clone();
            let menu = match t.folder {
                true => menu,
                false => {
                    menu.submenu_with_icon(hand(), text::OUTPUT, window, cx, move |m, _, _| {
                        match &outputs {
                            Some(o) => o.menu(&suite, m),
                            None => m,
                        }
                    })
                }
            };
            let own = rows.clone();
            let menu = menu.submenu_with_icon(hand(), text::FOLDER, window, cx, move |m, _, _| {
                folders.menu(&own, m)
            });
            let channels = match t.stereo {
                true => text::MAKE_MONO,
                false => text::MAKE_STEREO,
            };
            let stereo = Command::TrackStereo {
                on: !t.stereo,
                track: None,
            };
            let shown = Command::ShowReferences {
                on: t.references_folded,
                track: None,
            };
            let adds = rows.clone();
            let place = |to| Command::MoveTrack { to };
            let menu = match t.folder {
                true => menu,
                false => menu.item(rows.run(channels, "", true, stereo)),
            };
            menu.when(has, |m| {
                let item = rows.run(text::REFERENCES, "", true, shown);
                m.item(item.checked(!t.references_folded))
            })
            .separator()
            .submenu_with_icon(hand(), text::ADD_TRACK, window, cx, move |m, _, _| {
                adds.add(m)
            })
            .item(rows.run(text::MOVE_UP, "", at > 1, place(at - 1)))
            .item(rows.run(text::MOVE_DOWN, "", at < many, place(at + 1)))
            .separator()
            .item(rows.ask(text::REMOVE_ASKS, !only, move |this, _, cx| {
                this.removing = Some(t.name.clone());
                cx.notify();
            }))
        });
    }

    /// The master can't be removed, go to another group or have another name.
    pub fn master_menu(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if self.no_menu(cx) {
            return;
        }
        self.typing = None;
        let of = Rack::Master;
        self.run(Command::Rack { of }, cx);
        let Some(p) = self.studio.read(cx).project() else {
            return;
        };
        let (label, on) = match p.master.stereo {
            true => (text::MAKE_MONO, false),
            false => (text::MAKE_STEREO, true),
        };
        let track = Some(MASTER.to_owned());
        let (at, many) = places(p, p.tracks.len());
        let rows = self.rows(cx);
        self.open_menu(e.position, window, cx, move |menu, window, cx| {
            let adds = rows.clone();
            let icon = Some(press::over(true));
            menu.item(rows.run(label, "", true, Command::TrackStereo { on, track }))
                .separator()
                .submenu_with_icon(icon, text::ADD_TRACK, window, cx, move |m, _, _| {
                    adds.add(m)
                })
                .item(rows.run(text::MOVE_UP, "", at > 1, Command::MoveTrack { to: at - 1 }))
                .item(rows.run(
                    text::MOVE_DOWN,
                    "",
                    at < many,
                    Command::MoveTrack { to: at + 1 },
                ))
        });
    }

    /// Of an effect among the inserts.
    pub fn insert_menu(
        &mut self,
        number: usize,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let s = self.studio.read(cx);
        let Some((_, all)) = s.racked() else { return };
        let (many, on) = (all.len(), all.get(number - 1).is_some_and(|e| e.on));
        let rows = self.rows(cx);
        self.open_menu(e.position, window, cx, |menu, _, _| {
            let place = |to| Command::MoveEffect { number, to };
            let show = Command::ShowEffect {
                number: Some(number),
            };
            let switch = Command::SwitchEffect { number, on: !on };
            menu.item(rows.run(text::OPEN, "", true, show))
                .item(rows.run(text::SWITCHED_ON, "", true, switch).checked(on))
                .separator()
                .item(rows.run(text::MOVE_UP, "", number > 1, place(number - 1)))
                .item(rows.run(text::MOVE_DOWN, "", number < many, place(number + 1)))
                .separator()
                .item(rows.run(text::REMOVE, "", true, Command::RemoveEffect { number }))
        });
    }

    /// On the timeline: of what is under the pointer.
    pub fn timeline_menu(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.no_menu(cx) {
            return;
        }
        self.typing = None;
        let b = self.track.get();
        let s = self.studio.read(cx);
        let t = time_at(s.view, b, e.position.x).max(0.0);
        if e.position.y < b.origin.y + px(ruler(s)) {
            let of = section_at(s, b, e.position).map(|s| s.0);
            return self.ruler_menu(of, s.on_line(t), e.position, window, cx);
        }
        if on_master(s, b, e.position.y) {
            return self.master_menu(e, window, cx);
        }
        let Some(lane) = lane_at(s, b, e.position.y) else {
            return self.add_menu(e, window, cx);
        };
        if s.project().is_some_and(|p| !p.tracks[lane].holds()) {
            return self.track_menu(lane, e, window, cx);
        }
        let marker = flag_at(s, b, e.position, false).map(|m| m.0);
        if let Some(of) = marker.or_else(|| reference_at(s, b, e.position)) {
            return self.marker_menu(of, e.position, window, cx);
        }
        let held = hold(s, b, e.position).map(|(i, h)| (s.clips[i].of, h));
        let near = near_stop(s, b, t).max(0.0);
        self.studio.update(cx, |s, cx| {
            // What is chosen elsewhere is not what is meant.
            if s.selection.is_some_and(|(a, z)| t < a || t > z) {
                s.selection = None;
            }
            s.choose_lane(lane);
            s.off_master();
            if let Some((of, h)) = held {
                let piece = match h {
                    track::Hold::Piece(p, _) => p,
                    track::Hold::Clip => 0,
                };
                s.choose(of, piece);
            }
            cx.notify();
        });
        match held {
            Some((of, _)) => self.clip_menu(of, t, e.position, window, cx),
            None => self.empty_menu(lane, near, e.position, window, cx),
        }
    }

    /// On the times: the parts of the song.
    fn ruler_menu(
        &mut self,
        of: Option<usize>,
        t: f64,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let there = of.and_then(|i| {
            let p = self.studio.read(cx).project()?;
            Some((p.sections[i].name.clone(), p.section(i)?))
        });
        if there.is_some() {
            self.studio.update(cx, |s, cx| {
                s.section = of;
                cx.notify();
            });
        }
        let rows = self.rows(cx);
        self.open_menu(at, window, cx, move |menu, _, _| {
            let add = rows.ask(text::SECTION_HERE, true, move |this, window, cx| {
                let (name, at) = (None, Some(t));
                this.run(Command::AddSection { name, at }, cx);
                let s = this.studio.read(cx);
                let new = s.section.zip(s.project()).map(|(i, p)| &p.sections[i]);
                // Not when there is one already.
                let new = new.filter(|n| (n.start - t).abs() < 1e-3);
                if let Some(name) = new.map(|n| n.name.clone()) {
                    this.start_typing(What::Section, name, window, cx);
                }
            });
            let Some((name, (from, to))) = there else {
                return menu.item(add);
            };
            let run = |label: &'static str, command| rows.run(label, "", true, command);
            menu.item(run(text::SECTION_LOOP, Command::LoopRange { from, to }))
                .item(rows.ask(text::RENAME, true, move |this, window, cx| {
                    this.start_typing(What::Section, name.clone(), window, cx);
                }))
                .item(add)
                .separator()
                .item(run(text::DELETE_SECTION, Command::RemoveSection))
        });
    }

    fn clip_menu(
        &mut self,
        of: usize,
        t: f64,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(c) = self.studio.read(cx).sheet() else {
            return;
        };
        let (name, mute) = (c.name.clone(), c.mute);
        let rows = self.rows(cx);
        self.open_menu(at, window, cx, move |menu, _, _| {
            let run = |label: &'static str, key, command| rows.run(label, key, true, command);
            let marker = Command::AddMarker { name: None };
            menu.item(run(text::CUT, "cut", Command::Copy { cut: true }))
                .item(run(text::COPY, "copy", Command::Copy { cut: false }))
                .item(run(text::DUPLICATE, "duplicate", Command::Duplicate))
                .separator()
                .item(rows.ask(text::SPLIT_HERE, true, move |this, _, cx| {
                    this.studio.update(cx, |s, _| {
                        s.seek(s.on_line(t));
                        // And not another that is there as well.
                        s.choose(of, 0);
                    });
                    this.run(Command::Split, cx);
                }))
                .item(run(text::PAUSES, "pauses", Command::Pauses))
                .item(run(text::MUTED, "mute_clip", Command::MuteClip { on: !mute }).checked(mute))
                .separator()
                .item(rows.ask(text::RENAME, true, move |this, window, cx| {
                    this.start_typing(What::Clip, name.clone(), window, cx);
                }))
                .item(run(text::MARKER_AROUND, "add_marker", marker))
                .separator()
                .item(run(text::DELETE, "delete", Command::Silence))
        });
    }

    fn marker_menu(
        &mut self,
        of: usize,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.studio.update(cx, |s, cx| {
            s.selection = None;
            s.off_master();
            s.choose_marker(of);
            cx.notify();
        });
        let s = self.studio.read(cx);
        let Some(p) = s.project() else { return };
        let m = &p.markers[of];
        let name = bare(&m.track, &m.file).to_owned();
        let has = p.clip_of(of).is_some();
        let reference = p.reference(of);
        let own = p.track(&m.track);
        let tracks = p.tracks.iter().enumerate().filter(|(_, t)| t.holds());
        let tracks: Vec<_> = tracks
            .map(|(i, t)| (t.name.clone(), Some(i) == own))
            .collect();
        let rows = self.rows(cx);
        self.open_menu(at, window, cx, move |menu, window, cx| {
            let (label, key) = match has {
                true => (text::RECORD_AGAIN, "record_again"),
                false => (text::RECORD_HERE, "record"),
            };
            let play = Command::PlayClip {
                which: reference.clone(),
            };
            let to = rows.clone();
            menu.item(rows.ask(text::RENAME, true, move |this, window, cx| {
                this.start_typing(What::Marker, name.clone(), window, cx);
            }))
            .item(rows.run(label, key, true, Command::Record { again: has }))
            .item(rows.run(
                text::PLAY_REFERENCE,
                "play_reference",
                reference.is_some(),
                play,
            ))
            .separator()
            .submenu_with_icon(
                Some(press::over(true)),
                text::TO_TRACK,
                window,
                cx,
                move |m, _, _| {
                    let m = m.check_side(Side::Right);
                    tracks.iter().fold(m, |m, (name, is)| {
                        let track = name.clone();
                        let move_to = Command::MoveMarker { track };
                        m.item(to.run(name.clone(), "", !is, move_to).checked(*is))
                    })
                },
            )
            .separator()
            // The key takes the clip first.
            .item(rows.run(
                text::DELETE_MARKER,
                if has { "" } else { "delete" },
                true,
                Command::RemoveMarker,
            ))
        });
    }

    /// On a track, at a time where there is nothing.
    fn empty_menu(
        &mut self,
        lane: usize,
        t: f64,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let s = self.studio.read(cx);
        let (copied, chosen) = (s.has_copied(), s.selection.is_some());
        let rows = self.rows(cx);
        self.open_menu(at, window, cx, move |menu, _, _| {
            let seek = Command::Seek { at: t };
            let marker = Command::AddMarker { name: None };
            // Around what is selected, if anything is.
            let (label, marker) = match chosen {
                true => (text::MARKER_SELECTION, vec![marker]),
                false => (text::MARKER_HERE, vec![seek.clone(), marker]),
            };
            menu.item(rows.all(text::PASTE_HERE, "", copied, vec![seek, Command::Paste]))
                .item(rows.all(label, "", true, marker))
                .separator()
                .item(rows.ask(text::IMPORT_HERE, true, move |this, _, cx| {
                    this.ask_sounds(Some((lane, t)), cx);
                }))
        });
    }
}

/// Over all the rest; a press beside it only closes it.
pub fn panel(shell: &Shell, window: &Window) -> Option<AnyElement> {
    let open = shell.menu.as_ref()?;
    let size = window.viewport_size();
    let behind = div()
        .w(size.width)
        .h(size.height)
        .occlude()
        .on_scroll(|_, _, cx| cx.stop_propagation());
    let menu = anchored()
        .position(open.at)
        .snap_to_window_with_margin(px(8.))
        .child(open.menu.clone());
    let all = anchored()
        .position(Point::default())
        .child(behind.child(menu));
    Some(deferred(all).with_priority(1).into_any_element())
}
