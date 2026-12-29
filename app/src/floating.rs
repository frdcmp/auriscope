//! The windows beside the main one, over it or out of it, on another screen:
//! those of the effects, each for its own whatever is chosen in the Studio, and
//! the script's. The Studio says which are open; here they are made so.

use std::collections::HashMap;

use auriscope::effects::Effect;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, TitleBar, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, FocusHandle,
    FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
    SharedString, Size, Styled as _, Subscription, Window, WindowBounds, WindowKind, WindowOptions,
    div, px, size,
};

use crate::control::{Command, Part, Whose};
use crate::keys::{self, Press};
use crate::rack::knobs;
use crate::side::{DIAL, TROUBLE_ROW, chooser, editor};
use crate::studio::{Beside, Floating};
use crate::suite::Suite;
use crate::window::{At, CONTEXT, Shell, clicked, follower};
use crate::{gear, press, script, text, theme, track};

/// The equaliser, and the others by how many knobs they have.
const EQ: (f32, f32) = (700.0, 310.0);
const ONE: f32 = 290.0;
const TWO: f32 = 500.0;
/// One that works with a file: five knobs in a row.
const FILED: f32 = 340.0;
/// The script's, and the least it can be.
const SCRIPT: (f32, f32) = (580.0, 440.0);
const SCRIPT_LEAST: (f32, f32) = (440.0, 340.0);
/// What is around the knobs, and a row of them.
const AROUND: f32 = 86.0;
const ROW: f32 = 48.0;

/// Those that are open. None: about to be.
pub type Floats = HashMap<Beside, Option<AnyWindowHandle>>;

/// Opens and shuts windows until they are those the Studio says.
pub fn follow(cx: &mut Context<Shell>) {
    let shell = cx.entity();
    // Later: a window draws the shell, and that is busy now.
    cx.defer(move |cx| settle(&shell, cx));
}

fn settle(shell: &Entity<Shell>, cx: &mut App) {
    let suite = shell.read(cx).suite.clone();
    let wanted = match suite.part(cx) {
        Part::Studio => suite.studio.read(cx).beside(),
        Part::Player => Vec::new(),
    };

    let gone: Vec<_> = shell.update(cx, |s, _| {
        s.floats.extract_if(|w, _| !wanted.contains(w)).collect()
    });
    if !gone.is_empty() {
        shell.update(cx, |s, _| s.choosing = None);
    }
    for (which, window) in gone {
        if let Some(window) = window {
            shut(which, window, &suite, cx);
        }
    }
    for which in wanted {
        if !shell.read(cx).floats.contains_key(&which) {
            open(shell.clone(), which, cx);
        }
    }
    let raise = suite.studio.update(cx, |s, _| s.raise.take());
    let raise = raise.and_then(|id| shell.read(cx).floats.get(&id).copied().flatten());
    if let Some(window) = raise {
        window.update(cx, |_, w, _| w.activate_window()).ok();
    }
}

fn shut(which: Beside, window: AnyWindowHandle, suite: &Suite, cx: &mut App) {
    let bounds = window.update(cx, |_, window, _| {
        let bounds = window.bounds();
        window.remove_window();
        bounds
    });
    if let Ok(bounds) = bounds {
        let studio = suite.studio.clone();
        studio.update(cx, |s, _| s.window_was(which, bounds));
    }
}

/// How large the window of an effect is.
fn size_of(e: &Effect, trouble: bool) -> Size<Pixels> {
    let knobs = knobs(e).len();
    let (wide, high) = match (e.kind.key, two(e)) {
        ("eq", _) => EQ,
        (_, true) => (TWO, AROUND + ROW * knobs.div_ceil(2) as f32),
        _ => (ONE, AROUND + ROW * knobs as f32),
    };
    let trouble = if trouble { TROUBLE_ROW } else { 0.0 };
    // An amp or a cabinet: its picture, or its name as large, and its knobs
    // in a row under it.
    if !e.kind.files.is_empty() {
        return size(px(FILED), px(AROUND + gear::PICTURE + DIAL.1 + trouble));
    }
    size(px(wide), px(high + trouble))
}

fn open(shell: Entity<Shell>, which: Beside, cx: &mut App) {
    let s = shell.read(cx);
    let studio = s.studio.read(cx);
    let (now, least, was, step) = match which {
        Beside::Script => {
            let size = |(w, h): (f32, f32)| size(px(w), px(h));
            (size(SCRIPT), size(SCRIPT_LEAST), studio.script_bounds, 0)
        }
        Beside::Effect(id) => {
            let Some(f) = studio.floating().find(|f| f.id == id) else {
                return;
            };
            let at = at(f);
            let Some(e) = s.effect(&at, cx) else {
                return;
            };
            let size = size_of(&e, s.trouble(&at, &e, cx).is_some());
            (size, size, f.bounds, (id - 1) % 8)
        }
    };
    let resizable = now != least;
    // Where it was; else in the middle of the screen, each a little further.
    let bounds = match was {
        Some(b) if resizable => b,
        Some(b) => Bounds { size: now, ..b },
        None => {
            let mut b = Bounds::centered(None, now, cx);
            b.origin.x += px(30.0 * step as f32);
            b.origin.y += px(30.0 * step as f32);
            b
        }
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(least),
        kind: WindowKind::Floating,
        is_resizable: resizable,
        is_minimizable: false,
        app_id: Some("io.github.frdcmp.Auriscope".into()),
        ..TitleBar::window_options()
    };
    shell.update(cx, |s, _| s.floats.insert(which, None));
    let main = shell.read(cx).main;
    let main = main
        .update(cx, |_, window, _| owner::of(window))
        .ok()
        .flatten();
    let of = shell.clone();
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        owner::set(window, main);
        cx.new(|cx| Float::new(of, which, window, cx))
    });
    cx.spawn(async move |cx| {
        let window = match opened.await {
            Ok((window, _)) => window,
            Err(e) => return log::error!("a window beside the main one: {e:#}"),
        };
        cx.update(|cx| {
            // Not wanted any more while it opened?
            let suite = shell.read(cx).suite.clone();
            let kept = shell.update(cx, |s, _| {
                let place = s.floats.get_mut(&which);
                place.map(|p| *p = Some(window)).is_some()
            });
            if !kept {
                shut(which, window, &suite, cx);
            }
        });
    })
    .detach();
}

/// Windows keeps a window over another only when that one owns it; elsewhere
/// its kind is enough.
#[cfg(windows)]
mod owner {
    use super::*;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GWLP_HWNDPARENT, SetWindowLongPtrW};

    pub fn of(window: &Window) -> Option<isize> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        }
    }

    pub fn set(window: &Window, main: Option<isize>) {
        if let (Some(own), Some(main)) = (of(window), main) {
            // SAFETY: both are windows of this program, on this thread.
            unsafe { SetWindowLongPtrW(own as _, GWLP_HWNDPARENT, main) };
        }
    }
}

#[cfg(not(windows))]
mod owner {
    use super::*;

    pub fn of(_: &Window) -> Option<isize> {
        None
    }

    pub fn set(_: &Window, _: Option<isize>) {}
}

/// Whether its knobs are in two columns: one with an amp or a cabinet is a
/// strip, as those are.
fn two(e: &Effect) -> bool {
    e.kind.files.is_empty() && knobs(e).len() > 3
}

fn at(f: &Floating) -> At {
    At {
        whose: Some(f.whose.clone()),
        number: f.number,
    }
}

/// What is in one of them.
struct Float {
    shell: Entity<Shell>,
    which: Beside,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl Float {
    fn new(
        shell: Entity<Shell>,
        which: Beside,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        if which == Beside::Script {
            let focus = focus.clone();
            shell.update(cx, |s, _| s.lines.focus = Some(focus));
        }
        let studio = shell.read(cx).studio.clone();
        // Shut by the system, the Studio is told.
        let told = studio.clone();
        window.on_window_should_close(cx, move |window, cx| {
            let bounds = window.bounds();
            told.update(cx, |s, cx| {
                s.window_was(which, bounds);
                s.shut_window(which);
                cx.notify();
            });
            true
        });
        Self {
            _subscriptions: [
                cx.observe(&studio, |_, _, cx| cx.notify()),
                cx.observe(&shell, |_, _, cx| cx.notify()),
            ],
            shell,
            which,
            focus,
        }
    }
}

impl Render for Float {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let suite = self.shell.read(cx).suite.clone();
        let f = match self.which {
            Beside::Script => None,
            Beside::Effect(id) => suite.studio.read(cx).floating().find(|f| f.id == id),
        };
        let f = f.cloned();
        let inside = self.shell.update(cx, |shell, cx| match (&f, self.which) {
            (Some(f), _) => inside(shell, f, window, cx),
            (None, Beside::Script) => script::inside(shell, window, cx),
            _ => None,
        });
        let root = v_flex()
            .id("float")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .bg(theme::panel())
            .text_color(theme::ink());
        let shut = match &f {
            Some(f) => at(f).command(Command::HideEffect { number: f.number }),
            None => Command::ScriptPanel { on: false },
        };
        let shell = self.shell.clone();
        let script = self.which == Beside::Script;
        let root = root.on_action(move |p: &Press, _, cx| match p.id {
            "play" | "record" if script => shell.update(cx, |s, cx| s.record_script(cx)),
            "escape" if script && shell.read(cx).lines.settings => shell.update(cx, |s, cx| {
                s.lines.settings = false;
                cx.notify();
            }),
            "escape" if script && suite.studio.read(cx).run.is_some() => {
                suite.press(Command::ScriptRecord { on: false }, cx);
            }
            "escape" => suite.press(shut.clone(), cx),
            id if keys::beside(id) => shell.update(cx, |s, cx| s.pressed(id, cx)),
            _ => {}
        });
        root.children(inside).child(follower(self.shell.clone()))
    }
}

fn inside(
    shell: &Shell,
    f: &Floating,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let (at, number) = (at(f), f.number);
    let e = shell.effect(&at, cx)?;
    let project = shell.studio.read(cx).project()?;
    let rate = f64::from(project.sample_rate);
    let (name, colour) = match &f.whose {
        Whose::Track(name) => {
            let t = project.track(name)?;
            (name.as_str(), track::colour(project.tracks.get(t)))
        }
        Whose::Clip(name) => {
            let of = project.track_of(project.clip(name)?);
            (name.as_str(), track::colour(of))
        }
        Whose::Master => (auriscope::project::MASTER, theme::ink()),
    };
    window.set_window_title(&format!("{} — {name}", e.kind.label));
    let name = SharedString::from(name.to_owned());
    let eq = e.kind.key == "eq";
    let two = two(&e);
    let suite = &shell.suite;
    let shut = shutter(suite, at.command(Command::HideEffect { number }));
    let on = at.command(Command::SwitchEffect { number, on: !e.on });
    let bar = bar(
        colour,
        e.kind.label.into(),
        name,
        power(suite, "float-on", e.on, on),
        shut,
    );
    // The list to choose from has the window to itself.
    let choosing = shell.choosing.as_ref().filter(|c| c.at == at);
    let about = div()
        .flex_none()
        .text_size(px(12.))
        .text_color(theme::dim())
        .child(if eq { text::EQ_HINT } else { e.kind.about });
    let body = v_flex()
        .flex_1()
        .min_h_0()
        .p_3()
        .gap_2p5()
        .children(choosing.is_none().then_some(about))
        .child(div().flex_1().min_h_0().child(match choosing {
            Some(c) => chooser(c, &e, cx),
            None => editor(shell, &at, &e, rate, eq || two, cx),
        }));
    Some(
        v_flex()
            .size_full()
            .child(bar)
            .child(body)
            .into_any_element(),
    )
}

/// The way out of a window.
pub fn shutter(suite: &Suite, command: Command) -> Button {
    let suite = suite.clone();
    press::button("float-shut")
        .ghost()
        .cursor_pointer()
        .small()
        .label("✕")
        .tooltip(text::CLOSE)
        .on_click(move |_, _, cx| suite.press(command.clone(), cx))
}

/// The bar the window is moved by: whose it is, and two things to press.
pub fn bar(
    colour: Hsla,
    title: SharedString,
    of: SharedString,
    first: impl IntoElement,
    shut: Button,
) -> TitleBar {
    let bar = TitleBar::new().window_controls(false).cursor_grab();
    bar.child(
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .pr_1p5()
            .child(
                div()
                    .w(px(4.))
                    .h(px(16.))
                    .flex_none()
                    .rounded(px(2.))
                    .bg(colour),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(theme::dim())
                    .child(of),
            )
            .child(clicked(first))
            .child(clicked(shut)),
    )
}

/// Whether something is heard: lit when it is.
pub fn power(suite: &Suite, id: &'static str, on: bool, command: Command) -> Button {
    let suite = suite.clone();
    let colour = if on { theme::accent() } else { theme::dim() };
    press::button(id)
        .ghost()
        .cursor_pointer()
        .small()
        .icon(Icon::new(IconName::Power).text_color(colour))
        .tooltip(if on { text::ON } else { text::OFF })
        .on_click(move |_, _, cx| suite.press(command.clone(), cx))
}
