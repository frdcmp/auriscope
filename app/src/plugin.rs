//! The window of an instrument, the same around every one: the plugin's own
//! screen, and over it a bar with what all of them have.
//!
//! It is a process of its own: a plugin that breaks takes only its window along.
//! Auriscope writes to it what to show, a line of JSON each, and reads what was
//! changed there. When Auriscope ends, so does the window.

use std::cell::Cell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use auriscope::audio::{Engine, engine::Source as _};
use auriscope::instrument::vst3_host::embed::{EditorRect, EmbeddedEditor};
use auriscope::instrument::vst3_host::{Plugin, Vst3Host};
use auriscope::instrument::{self, Live, PRESET};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{
    Disableable as _, Icon, Selectable as _, Sizable as _, TitleBar, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Render, ScrollHandle,
    SharedString, Size, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    WindowBounds, WindowKind, WindowOptions, canvas, div, px, size, uniform_list,
};
use serde::{Deserialize, Serialize};

use crate::control::Rgb;
use crate::floating::bar;
use crate::window::clicked;
use crate::{press, text, theme};

pub const ASKED: &str = "--instrument-window";
/// Between one look at the plugin and the next: its screen moves with it.
const BEAT: Duration = Duration::from_millis(16);
/// Between one look at how it is set and the next. What is the same twice is told.
const SETTLED: Duration = Duration::from_millis(400);
/// How long it may take to end.
const PATIENCE: Duration = Duration::from_secs(3);
/// The row under the title, and the title.
const ROW: f32 = 40.0;
const TITLE: f32 = 34.0;
/// Of a plugin with no screen of its own.
const USUAL: (f32, f32) = (560.0, 420.0);
const LEAST: f32 = 460.0;
/// Of a value that is pulled, and of its row.
const PULL: f32 = 180.0;
const LINE: f32 = 28.0;

/// What is in the window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    pub plugin: PathBuf,
    pub on: bool,
    pub state: Option<PathBuf>,
    pub preset: Option<String>,
    pub track: String,
    pub colour: Rgb,
    /// With `presets` in it.
    pub folder: PathBuf,
    pub rate: u32,
    pub bpm: f64,
    pub speakers: Option<String>,
    /// Where it can put a file for Auriscope to take.
    pub to: PathBuf,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Ask {
    /// `load`: it is set in another way than here.
    Show {
        all: Shown,
        load: bool,
    },
    Raise,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Tell {
    /// The window is there.
    Open,
    /// How it is set now, by a preset or by hand.
    Set {
        file: PathBuf,
        preset: Option<String>,
    },
    On(bool),
    Failed(String),
}

fn tell(what: &Tell) {
    let line = serde_json::to_string(what).unwrap_or_default();
    let mut out = std::io::stdout().lock();
    writeln!(out, "{line}").and_then(|()| out.flush()).ok();
}

/// When this program was started to be such a window, it is, and that is all.
pub fn serve() {
    if std::env::args().nth(1).as_deref() != Some(ASKED) {
        return;
    }
    let mut first = String::new();
    std::io::stdin().lock().read_line(&mut first).ok();
    let Ok(Ask::Show { all, .. }) = serde_json::from_str(&first) else {
        std::process::exit(2);
    };
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(cx);
            match open(all, cx) {
                Ok(()) => tell(&Tell::Open),
                Err(e) => {
                    tell(&Tell::Failed(format!("{e:#}")));
                    cx.quit();
                }
            }
        });
    // The plugin may have threads of its own that never end.
    std::process::exit(0);
}

type Shared = Arc<Mutex<Plugin>>;

/// One that broke while it was held is still the one there is.
fn hold(plugin: &Shared) -> MutexGuard<'_, Plugin> {
    plugin.lock().unwrap_or_else(|e| e.into_inner())
}

fn open(all: Shown, cx: &mut App) -> Result<()> {
    let (host, mut plugin) = instrument::load(&all.plugin, f64::from(all.rate), all.bpm, true)?;
    if let Some(state) = &all.state {
        plugin.load_vstpreset(state)?;
    }
    plugin.start_processing()?;
    let screen = plugin.has_editor().then(|| plugin.get_editor_size());
    let screen = screen.and_then(Result::ok);
    let screen = screen.map(|s| (s, plugin.editor_can_resize()));
    let resizable = screen.is_none_or(|s| s.1);
    let plugin = Arc::new(Mutex::new(plugin));
    let live = plugin.clone();
    let engine = Engine::live(all.speakers.as_deref(), move || {
        Box::new(Live(live.clone(), all.rate))
    });
    let engine = engine.map_err(|e| log::warn!("{e:#}")).ok();
    if let Some(e) = &engine {
        e.play();
    }
    let (w, h) = screen.map_or(USUAL, |((w, h), _)| (w as f32, h as f32));
    let now = size(px(w.max(LEAST)), px(h + TITLE + ROW));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, now, cx))),
        window_min_size: Some(size(px(LEAST), px(220.))),
        kind: WindowKind::Floating,
        is_resizable: resizable,
        is_minimizable: false,
        app_id: Some("io.github.frdcmp.Auriscope".into()),
        ..TitleBar::window_options()
    };
    cx.on_window_closed(|cx, _| cx.quit()).detach();
    gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| Face::new(all, plugin, host, engine, screen, window, cx))
    })
    .detach();
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Page {
    Screen,
    Values,
}

/// How it can be set at once.
#[derive(Debug, Clone, PartialEq)]
enum Pick {
    File(PathBuf),
    /// Of the plugin itself: its unit, and which.
    Program(i32, i32),
}

struct Value {
    id: u32,
    name: SharedString,
    now: f64,
    said: SharedString,
}

struct Face {
    all: Shown,
    plugin: Shared,
    _host: Vst3Host,
    engine: Option<Engine>,
    page: Page,
    /// How large its own screen is, in pixels; none: it has none.
    screen: Option<(i32, i32)>,
    /// It can be made larger and smaller.
    resizable: bool,
    /// Of the window, for that.
    size: Option<Size<Pixels>>,
    editor: Option<Screen>,
    /// Where the screen goes in the window.
    room: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Where the values are pulled, from the left.
    pull: Rc<Cell<Pixels>>,
    pulled: Option<u32>,
    values: Vec<Value>,
    picks: Vec<(String, Pick)>,
    /// The list of them is open; it has the keys.
    menu: Option<Subscription>,
    list: ScrollHandle,
    /// Where its button is, and the list itself.
    under: Rc<Cell<Bounds<Pixels>>>,
    over: Rc<Cell<Option<Bounds<Pixels>>>>,
    #[cfg(target_os = "linux")]
    mover: Option<holder::Mover>,
    naming: Option<(Entity<InputState>, Subscription)>,
    /// Of how it is set: what Auriscope knows, and what was seen last.
    known: Option<u64>,
    seen: Option<u64>,
    looked: Instant,
    /// Files it has put for Auriscope.
    put: u32,
    error: Option<String>,
}

impl Face {
    fn new(
        all: Shown,
        plugin: Shared,
        host: Vst3Host,
        engine: Option<Engine>,
        screen: Option<((i32, i32), bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let resizable = screen.is_none_or(|s| s.1);
        let screen = screen.map(|s| s.0);
        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                if let Ok(ask) = serde_json::from_str::<Ask>(&line)
                    && tx.send_blocking(ask).is_err()
                {
                    break;
                }
            }
            // Auriscope is gone. A plugin that hangs doesn't stay for that.
            drop(tx);
            std::thread::sleep(PATIENCE);
            std::process::exit(1);
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(ask) = rx.recv().await {
                this.update_in(cx, |this, window, cx| this.asked(ask, window, cx))
                    .ok();
            }
            // Auriscope is gone.
            cx.update(|_, cx| cx.quit()).ok();
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(BEAT).await;
                if this
                    .update_in(cx, |this, window, cx| this.beat(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let mut new = Self {
            all,
            plugin,
            _host: host,
            engine,
            page: if screen.is_some() {
                Page::Screen
            } else {
                Page::Values
            },
            screen,
            resizable,
            size: None,
            editor: None,
            room: Rc::default(),
            pull: Rc::default(),
            pulled: None,
            values: Vec::new(),
            picks: Vec::new(),
            menu: None,
            list: ScrollHandle::new(),
            under: Rc::default(),
            over: Rc::default(),
            #[cfg(target_os = "linux")]
            mover: None,
            naming: None,
            known: None,
            seen: None,
            looked: Instant::now(),
            put: 0,
            error: None,
        };
        new.find_picks();
        new
    }

    fn asked(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        match ask {
            Ask::Raise => window.activate_window(),
            Ask::Show { all, load } => {
                if load {
                    let done = match &all.state {
                        Some(file) => hold(&self.plugin).load_vstpreset(file),
                        None => Ok(()),
                    };
                    self.error = done.err().map(|e| e.to_string());
                    (self.known, self.seen) = (None, None);
                    self.looked = Instant::now();
                }
                self.all = all;
            }
        }
        cx.notify();
    }

    fn beat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.engine.is_none() {
            // It takes what is changed only while it plays.
            let mut out = vec![vec![0.0; 512]; 2];
            Live(self.plugin.clone(), self.all.rate).read(0, &mut out, 512);
        }
        #[cfg(target_os = "linux")]
        if self.mover.as_mut().is_some_and(|m| !m.follow()) {
            self.mover = None;
        }
        self.place(window, cx);
        if self.looked.elapsed() > SETTLED {
            self.looked = Instant::now();
            self.look(cx);
        }
    }

    /// The plugin's screen, where there is room for it.
    fn place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(own) = self.screen else { return };
        // On a Mac it is measured as the window is, elsewhere in pixels.
        let scale = match cfg!(target_os = "macos") {
            true => 1.0,
            false => window.scale_factor(),
        };
        let Some(room) = self.room.get() else { return };
        if self.editor.is_none() {
            match Screen::new(&self.plugin, window, own) {
                Ok(editor) => self.editor = Some(editor),
                Err(e) => {
                    self.error = Some(format!("{e:#}"));
                    (self.screen, self.page) = (None, Page::Values);
                    return cx.notify();
                }
            }
            hold(&self.plugin).set_editor_scale_factor(scale).ok();
            self.fit(own, scale, window);
        }
        let Some(editor) = &mut self.editor else {
            return;
        };
        if let Some(new) = editor.inside.take_resize_request() {
            self.screen = Some(new);
            self.fit(new, scale, window);
        }
        // Some desktops give windows a size of their own when they open.
        if let Some(to) = self.size.filter(|_| !self.resizable)
            && !alike(window.viewport_size(), to)
        {
            window.resize(to);
        }
        if let Some(editor) = &mut self.editor {
            let f = |v: Pixels| f32::from(v) * scale;
            editor.place(EditorRect {
                x: f(room.origin.x),
                y: f(room.origin.y),
                width: f(room.size.width),
                height: f(room.size.height),
            });
            let over = self.over.get().filter(|_| self.menu.is_some());
            let over = over.map(|b| EditorRect {
                x: f(b.origin.x - room.origin.x),
                y: f(b.origin.y - room.origin.y),
                width: f(b.size.width),
                height: f(b.size.height),
            });
            if editor.uncover(over) {
                cx.notify();
            }
            // Where nothing can be shown over the plugin, it makes room for the list.
            let hidden = cfg!(not(target_os = "linux")) && self.menu.is_some();
            editor.show(self.page == Page::Screen && !hidden);
        }
        hold(&self.plugin).service_run_loop();
    }

    /// The window as large as the plugin wants to be.
    fn fit(&mut self, (w, h): (i32, i32), scale: f32, window: &mut Window) {
        let (w, h) = (w as f32 / scale, h as f32 / scale);
        let to = size(px(w.max(LEAST)), px(h + TITLE + ROW));
        #[cfg(target_os = "linux")]
        if let Some(editor) = self.editor.as_ref().filter(|_| !self.resizable) {
            let all = [to.width, to.height].map(|v| (f32::from(v) * scale).round() as i32);
            editor.holder.only(all.into()).ok();
        }
        self.size = Some(to);
        window.resize(to);
    }

    /// Whether it is set in another way than Auriscope knows. Every plugin can be
    /// asked, and few say it by themselves.
    fn look(&mut self, cx: &mut Context<Self>) {
        let Ok(state) = hold(&self.plugin).save_state() else {
            return;
        };
        let mut hasher = DefaultHasher::new();
        state.hash(&mut hasher);
        let now = Some(hasher.finish());
        let still = std::mem::replace(&mut self.seen, now) == now;
        if self.page == Page::Values {
            self.read_values();
            cx.notify();
        }
        if !still {
            return;
        }
        if self.known.is_none() {
            self.known = now;
        } else if self.known != now {
            self.known = now;
            self.say_set();
        }
    }

    fn say_set(&mut self) {
        self.put += 1;
        let file = PathBuf::from(format!("{}-{}.{PRESET}", self.all.to.display(), self.put));
        match hold(&self.plugin).save_vstpreset(&file) {
            Ok(()) => tell(&Tell::Set {
                file,
                preset: self.all.preset.clone(),
            }),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn read_values(&mut self) {
        let plugin = hold(&self.plugin);
        let all = plugin.get_parameters().unwrap_or_default();
        self.values = all
            .into_iter()
            .filter(|p| p.can_automate && !p.is_read_only)
            .map(|p| Value {
                id: p.id,
                said: plugin
                    .format_parameter(p.id, p.value)
                    .unwrap_or_default()
                    .into(),
                name: p.name.into(),
                now: p.value,
            })
            .collect();
    }

    fn find_picks(&mut self) {
        let own = instrument::presets(&self.all.folder, &self.all.plugin);
        self.picks = own.into_iter().map(|(n, f)| (n, Pick::File(f))).collect();
        let units = hold(&self.plugin).get_units().unwrap_or_default();
        // Some have one, that is what is there already.
        for unit in units.into_iter().filter(|u| u.programs.len() > 1) {
            for (i, name) in unit.programs.into_iter().enumerate() {
                self.picks.push((name, Pick::Program(unit.id, i as i32)));
            }
        }
    }

    fn pick(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some((name, pick)) = self.picks.get(at).cloned() else {
            return;
        };
        let mut plugin = hold(&self.plugin);
        let done = match &pick {
            Pick::File(file) => plugin.load_vstpreset(file),
            Pick::Program(unit, i) => plugin.select_program(*unit, *i),
        };
        drop(plugin);
        self.error = done.err().map(|e| e.to_string());
        if self.error.is_none() {
            self.all.preset = Some(name);
            // Told once it is still.
            self.known = Some(0);
            self.seen = None;
        }
        cx.notify();
    }

    /// The preset before or after.
    fn step(&mut self, on: bool, cx: &mut Context<Self>) {
        let all = self.picks.len();
        let now = self.all.preset.as_ref();
        let now = now.and_then(|n| self.picks.iter().position(|p| p.0 == *n));
        if all > 0 {
            let to = match (now, on) {
                (None, true) => 0,
                (None, false) => all - 1,
                (Some(i), true) => (i + 1) % all,
                (Some(i), false) => (i + all - 1) % all,
            };
            self.pick(to, cx);
        }
    }

    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        let usual = match self.screen {
            Some(_) => Page::Screen,
            None => Page::Values,
        };
        self.page = if self.page == page { usual } else { page };
        self.values.clear();
        if self.page == Page::Values {
            self.read_values();
        }
        cx.notify();
    }

    /// Opens the list of the presets, or closes it.
    fn list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.over.set(None);
        if self.menu.take().is_none() {
            self.find_picks();
            let now = self.all.preset.as_ref();
            let now = now.and_then(|n| self.picks.iter().position(|p| p.0 == *n));
            self.list = ScrollHandle::new();
            if let Some(i) = now {
                self.list.scroll_to_item(i);
            }
            let (face, here) = (cx.entity().downgrade(), window.window_handle());
            self.menu = Some(cx.intercept_keystrokes(move |e, window, cx| {
                if window.window_handle() == here && e.keystroke.key == "escape" {
                    face.update(cx, |this, cx| this.shut(cx)).ok();
                    cx.stop_propagation();
                }
            }));
        }
        cx.notify();
    }

    fn shut(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.over.set(None);
        cx.notify();
    }

    /// By its title, to be moved. Hyprland says it moves the windows of X11 that ask
    /// for it, and does not.
    fn held(&mut self, window: &Window) {
        #[cfg(target_os = "linux")]
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() && !window.default_prevented()
        {
            use raw_window_handle::HasWindowHandle;
            let of = HasWindowHandle::window_handle(window).ok();
            self.mover = of.and_then(|w| holder::Mover::new(w.as_raw()).ok());
        }
        #[cfg(not(target_os = "linux"))]
        let _ = window;
    }

    fn start_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.all.preset.clone().unwrap_or_default();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(now)
                .placeholder(text::CHAIN_NAME)
        });
        input.update(cx, |i, cx| {
            i.select_all(window, cx);
            i.focus(window, cx);
        });
        let heard = cx.subscribe(&input, |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.save(cx);
            }
        });
        self.naming = Some((input, heard));
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some((input, _)) = self.naming.take() else {
            return;
        };
        let name = input.read(cx).value().trim().to_owned();
        let done = || -> Result<()> {
            let file = preset_file(&self.all.folder, &self.all.plugin, &name)?;
            let dir = file.parent().unwrap_or(Path::new(""));
            std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
            Ok(hold(&self.plugin).save_vstpreset(&file)?)
        };
        self.error = done().err().map(|e| format!("{e:#}"));
        if self.error.is_none() {
            self.all.preset = Some(name);
            self.say_set();
        }
        self.find_picks();
        cx.notify();
    }

    fn turn(&mut self, id: u32, at: Pixels, cx: &mut Context<Self>) {
        let now = f64::from((at - self.pull.get()) / px(PULL)).clamp(0.0, 1.0);
        hold(&self.plugin).set_parameter(id, now).ok();
        self.pulled = Some(id);
        self.read_values();
        cx.notify();
    }

    fn row(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let row = h_flex()
            .h(px(ROW))
            .flex_none()
            .px_2()
            .gap_1()
            .border_b_1()
            .border_color(theme::line());
        if let Some((input, _)) = &self.naming {
            let save = press::button("save-now").small().primary();
            let not = press::button("save-not").small().ghost();
            return row
                .child(div().flex_1().child(Input::new(input).small()))
                .child(
                    save.label(text::SAVE)
                        .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                )
                .child(
                    not.label(text::CANCEL)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.naming = None;
                            cx.notify();
                        })),
                );
        }
        let step = |id, icon, on| {
            press::button(id)
                .ghost()
                .small()
                .icon(icon)
                .disabled(self.picks.is_empty())
                .on_click(cx.listener(move |this: &mut Self, _, _, cx| this.step(on, cx)))
        };
        let back = step("preset-before", IconName::ChevronLeft, false);
        let on = step("preset-after", IconName::ChevronRight, true);
        let now = self.all.preset.clone();
        let name = press::button("presets")
            .small()
            .flex_1()
            .label(now.unwrap_or_else(|| text::PRESETS.into()))
            .dropdown_caret(true)
            .selected(self.menu.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.list(window, cx)));
        let under = self.under.clone();
        let place = canvas(move |b, _, _| under.set(b), |_, (), _, _| {});
        let name = h_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .child(place.absolute().inset_0())
            .child(name);
        let save = press::button("preset-save").small().label(text::SAVE_AS);
        let values = press::button("values")
            .small()
            .label(text::PARAMETERS)
            .selected(self.page == Page::Values)
            .on_click(cx.listener(|this, _, _, cx| this.go(Page::Values, cx)));
        row.child(back)
            .child(name)
            .child(on)
            .child(save.on_click(cx.listener(|this, _, window, cx| this.start_naming(window, cx))))
            .when(self.screen.is_some(), |r| r.child(values))
    }

    /// The list of the presets, under its button and over the plugin.
    fn presets(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let line = |i: usize, name: &String| {
            let now = self.all.preset.as_ref() == Some(name);
            h_flex()
                .id(("preset", i))
                .h(px(LINE))
                .px_3()
                .flex_none()
                .cursor_pointer()
                .rounded(px(5.))
                .when(now, |d| d.bg(theme::raised()).text_color(theme::accent()))
                .hover(|d| d.bg(theme::hover()))
                .child(instrument::parts(name).1.to_owned())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.pick(i, cx);
                    this.shut(cx);
                }))
        };
        let head = |title: String| {
            let head = div().px_3().pt_2().text_size(px(11.));
            head.text_color(theme::dim()).child(title)
        };
        // Under the folder they are in.
        let mut all = Vec::new();
        let mut last = None;
        for (i, (name, pick)) in self.picks.iter().enumerate() {
            let title = match (pick, instrument::parts(name).0) {
                (Pick::Program(..), _) => text::FACTORY_CHAINS,
                (Pick::File(_), "") => text::OWN_CHAINS,
                (Pick::File(_), folder) => folder,
            };
            let head = (last.replace(title) != Some(title)).then(|| head(title.to_owned()));
            all.push(v_flex().flex_none().children(head).child(line(i, name)));
        }
        let (under, over) = (self.under.get(), self.over.clone());
        let top = under.bottom() + px(4.);
        let place = canvas(move |b, _, _| over.set(Some(b)), |_, (), _, _| {});
        let card = div()
            .absolute()
            .left(under.left())
            .top(top)
            .w(under.size.width)
            .occlude()
            .border_1()
            .border_color(theme::line())
            .bg(theme::panel())
            .child(
                v_flex()
                    .id("all-presets")
                    .max_h(window.viewport_size().height - top - px(10.))
                    .p_1()
                    .text_size(px(13.))
                    .overflow_y_scroll()
                    .track_scroll(&self.list)
                    .children(all)
                    .when(self.picks.is_empty(), |d| {
                        d.child(div().p_3().text_color(theme::dim()).child(text::NO_PRESETS))
                    }),
            )
            .child(place.absolute().inset_0());
        // Pressing beside it only closes it.
        div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.prevent_default();
                    this.shut(cx);
                }),
            )
            .child(card.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
    }

    fn all_values(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let list = uniform_list(
            "values",
            self.values.len(),
            cx.processor(|this: &mut Self, range: std::ops::Range<usize>, _, cx| {
                let rows = range.filter_map(|i| this.values.get(i));
                rows.map(|v| {
                    let (id, left) = (v.id, this.pull.clone());
                    let part = div()
                        .h_full()
                        .rounded(px(3.))
                        .bg(theme::accent())
                        .w(px(PULL * v.now as f32));
                    let place = canvas(move |b, _, _| left.set(b.origin.x), |_, (), _, _| {});
                    let pull = div()
                        .relative()
                        .w(px(PULL))
                        .h(px(8.))
                        .flex_none()
                        .rounded(px(3.))
                        .bg(theme::raised())
                        .cursor_pointer()
                        .child(part)
                        .child(place.absolute().inset_0())
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                                this.turn(id, e.position.x, cx);
                            }),
                        );
                    h_flex()
                        .w_full()
                        .h(px(LINE))
                        .px_3()
                        .gap_3()
                        .child(div().flex_1().min_w_0().truncate().child(v.name.clone()))
                        .child(pull)
                        .child(
                            div()
                                .w(px(84.))
                                .flex_none()
                                .truncate()
                                .text_color(theme::soft())
                                .child(v.said.clone()),
                        )
                })
                .collect::<Vec<_>>()
            }),
        );
        div()
            .size_full()
            .py_1()
            .text_size(px(12.5))
            .child(list.size_full())
    }
}

/// Where a preset of this name goes: in the folder of its plugin, whatever is written.
fn preset_file(folder: &Path, plugin: &Path, name: &str) -> Result<PathBuf> {
    let parts: Vec<_> = name.split('/').map(str::trim).collect();
    let good = |p: &&str| !p.is_empty() && !p.starts_with('.') && !p.contains(['\\', ':']);
    anyhow::ensure!(parts.iter().all(good), text::CHAIN_NAME);
    let mut file = instrument::presets_of(folder, plugin);
    file.extend(&parts);
    file.as_mut_os_string().push(format!(".{PRESET}"));
    Ok(file)
}

impl Render for Face {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.all.plugin.file_stem().unwrap_or_default();
        let name = SharedString::from(name.to_string_lossy().into_owned());
        window.set_window_title(&format!("{name} — {}", self.all.track));
        let on = self.all.on;
        let colour = if on { theme::accent() } else { theme::dim() };
        let power = press::button("on")
            .ghost()
            .small()
            .icon(Icon::new(IconName::Power).text_color(colour))
            .on_click(cx.listener(|this, _, _, cx| {
                this.all.on = !this.all.on;
                tell(&Tell::On(this.all.on));
                cx.notify();
            }));
        let shut: Button = press::button("shut")
            .ghost()
            .small()
            .label("✕")
            .on_click(|_, _, cx| cx.quit());
        let title = bar(
            theme::of(self.all.colour),
            name,
            self.all.track.clone().into(),
            clicked(power),
            shut,
        );
        let room = self.room.clone();
        let body = div().flex_1().min_h_0().w_full();
        let body = match self.page {
            Page::Screen => {
                body.child(canvas(move |b, _, _| room.set(Some(b)), |_, (), _, _| {}).size_full())
            }
            Page::Values => body.child(self.all_values(cx)),
        };
        let list = self.menu.is_some().then(|| self.presets(window, cx));
        let error = self.error.clone().map(|e| {
            div()
                .flex_none()
                .px_3()
                .py_1()
                .text_size(px(12.))
                .text_color(theme::red_soft())
                .child(e)
        });
        v_flex()
            .size_full()
            .bg(theme::panel())
            .text_color(theme::ink())
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                match this
                    .pulled
                    .filter(|_| e.pressed_button == Some(MouseButton::Left))
                {
                    Some(id) => this.turn(id, e.position.x, cx),
                    None => this.pulled = None,
                }
            }))
            .child(div().flex_none().child(title.h(px(TITLE))).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, _| this.held(window)),
            ))
            .child(self.row(cx))
            .children(error)
            .child(body)
            .children(list)
    }
}

/// The plugin's own screen, inside of the window.
struct Screen {
    inside: EmbeddedEditor,
    at: Option<EditorRect>,
    seen: bool,
    /// Where something else is shown over it.
    over: Option<EditorRect>,
    #[cfg(target_os = "linux")]
    holder: holder::Holder,
}

impl Screen {
    fn new(plugin: &Shared, window: &Window, (w, h): (i32, i32)) -> Result<Self> {
        use raw_window_handle::HasWindowHandle;
        let window = HasWindowHandle::window_handle(window)?.as_raw();
        #[cfg(target_os = "linux")]
        let holder = holder::Holder::new(window)?;
        #[cfg(target_os = "linux")]
        let window = holder.handle();
        let first = EditorRect {
            x: 0.0,
            y: 0.0,
            width: w as f32,
            height: h as f32,
        };
        Ok(Self {
            inside: EmbeddedEditor::embed(plugin.clone(), window, first)?,
            at: None,
            seen: true,
            over: None,
            #[cfg(target_os = "linux")]
            holder,
        })
    }

    fn place(&mut self, to: EditorRect) {
        if self.at.replace(to) == Some(to) {
            return;
        }
        #[cfg(target_os = "linux")]
        let to = {
            self.holder.place(to);
            EditorRect {
                x: 0.0,
                y: 0.0,
                ..to
            }
        };
        self.inside.set_rect(to);
    }

    /// Leaves this part to what is under it, with all that is pressed. Whether that
    /// is new.
    fn uncover(&mut self, over: Option<EditorRect>) -> bool {
        if std::mem::replace(&mut self.over, over) == over {
            return false;
        }
        #[cfg(target_os = "linux")]
        if let Some(all) = self.at {
            self.holder.uncover(all, over).ok();
        }
        true
    }

    fn show(&mut self, yes: bool) {
        if self.seen != yes {
            self.seen = yes;
            #[cfg(target_os = "linux")]
            self.holder.show(yes);
            self.inside.set_visible(yes);
        }
    }
}

/// Whether two sizes are the same but for the rounding of a desktop that enlarges. To
/// insist on the rest would never end, and each new size takes away what is drawn.
fn alike(a: Size<Pixels>, b: Size<Pixels>) -> bool {
    let near = |a: Pixels, b: Pixels| (f32::from(a) - f32::from(b)).abs() < 1.5;
    near(a.width, b.width) && near(a.height, b.height)
}

/// GPUI's windows can be seen through, and a plugin's can't be inside one: between
/// them is one of the usual kind.
#[cfg(target_os = "linux")]
mod holder {
    use std::num::NonZeroU32;

    use anyhow::{Context as _, Result, bail};
    use auriscope::instrument::vst3_host::embed::EditorRect;
    use raw_window_handle::{RawWindowHandle, XcbWindowHandle};
    use x11rb::connection::Connection as _;
    use x11rb::properties::WmSizeHints;
    use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
    use x11rb::protocol::xproto::{
        ClientMessageEvent, ClipOrdering, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux,
        EventMask, KeyButMask, Rectangle, WindowClass,
    };
    use x11rb::rust_connection::RustConnection;

    /// Of the panel.
    const BACK: u32 = 0x0014_151a;

    fn number(of: RawWindowHandle) -> Result<u32> {
        Ok(match of {
            RawWindowHandle::Xcb(h) => h.window.get(),
            RawWindowHandle::Xlib(h) => u32::try_from(h.window)?,
            _ => bail!("the window of a plugin needs X11 (Xwayland)"),
        })
    }

    /// Moves a window with the pointer, as long as its button is down.
    pub struct Mover {
        x: RustConnection,
        root: u32,
        of: u32,
        /// From the pointer to the corner of the window, and where that is.
        from: (i32, i32),
        at: (i32, i32),
    }

    impl Mover {
        pub fn new(of: RawWindowHandle) -> Result<Self> {
            let of = number(of)?;
            let (x, screen) = x11rb::connect(None)?;
            let root = x.setup().roots[screen].root;
            let now = x.query_pointer(of)?.reply()?;
            let from = (-i32::from(now.win_x), -i32::from(now.win_y));
            let at = (
                i32::from(now.root_x) + from.0,
                i32::from(now.root_y) + from.1,
            );
            Ok(Self {
                x,
                root,
                of,
                from,
                at,
            })
        }

        /// Whether it is still held.
        pub fn follow(&mut self) -> bool {
            let now = self.x.query_pointer(self.root).ok();
            let Some(now) = now.and_then(|n| n.reply().ok()) else {
                return false;
            };
            let to = (
                i32::from(now.root_x) + self.from.0,
                i32::from(now.root_y) + self.from.1,
            );
            if std::mem::replace(&mut self.at, to) != to {
                let to = ConfigureWindowAux::new().x(to.0).y(to.1);
                self.x.configure_window(self.of, &to).ok();
                self.x.flush().ok();
            }
            now.mask.contains(KeyButMask::BUTTON1)
        }
    }

    /// What is left of it around a part.
    pub fn around(all: EditorRect, part: EditorRect) -> Vec<Rectangle> {
        let end = |from: f32, long: f32, most: f32| (from + long).ceil().clamp(0.0, most);
        let (w, h) = (all.width, all.height);
        let (left, top) = (part.x.floor().clamp(0.0, w), part.y.floor().clamp(0.0, h));
        let (right, bottom) = (end(part.x, part.width, w), end(part.y, part.height, h));
        let parts = [
            (0.0, 0.0, w, top),
            (0.0, top, left, bottom - top),
            (right, top, w - right, bottom - top),
            (0.0, bottom, w, h - bottom),
        ];
        let some = parts.into_iter().filter(|p| p.2 >= 1.0 && p.3 >= 1.0);
        some.map(|(x, y, width, height)| Rectangle {
            x: x as i16,
            y: y as i16,
            width: width as u16,
            height: height as u16,
        })
        .collect()
    }

    pub struct Holder {
        x: RustConnection,
        /// The window it is in.
        of: u32,
        id: u32,
    }

    impl Holder {
        pub fn new(of: RawWindowHandle) -> Result<Self> {
            let of = number(of)?;
            let (x, screen) = x11rb::connect(None)?;
            let screen = &x.setup().roots[screen];
            let root = screen.root;
            let (depth, visual) = (screen.root_depth, screen.root_visual);
            let id = x.generate_id()?;
            let look = CreateWindowAux::new()
                .background_pixel(BACK)
                .border_pixel(0)
                // Of another depth than what it is in, it can't have the same.
                .colormap(screen.default_colormap);
            let kind = WindowClass::INPUT_OUTPUT;
            x.create_window(depth, id, of, 0, 0, 1, 1, 0, kind, visual, &look)?
                .check()?;
            x.map_window(id)?.check()?;
            let holder = Self { x, of, id };
            holder.belongs(root).ok();
            Ok(holder)
        }

        /// It is a part of Auriscope, with no icon of its own among the open programs. A
        /// window that is open asks the desktop for that.
        fn belongs(&self, root: u32) -> Result<()> {
            let atom = |name: &[u8]| Ok::<_, anyhow::Error>(self.x.intern_atom(false, name)?);
            let state = atom(b"_NET_WM_STATE")?;
            let bar = atom(b"_NET_WM_STATE_SKIP_TASKBAR")?;
            let pager = atom(b"_NET_WM_STATE_SKIP_PAGER")?;
            let (state, bar) = (state.reply()?.atom, bar.reply()?.atom);
            // 1 adds them, and it is a program that asks.
            let what = [1, bar, pager.reply()?.atom, 1, 0];
            let ask = ClientMessageEvent::new(32, self.of, state, what);
            let who = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
            self.x.send_event(false, root, who, ask)?.check()?;
            Ok(())
        }

        pub fn handle(&self) -> RawWindowHandle {
            let id = NonZeroU32::new(self.id).context("no window");
            RawWindowHandle::Xcb(XcbWindowHandle::new(id.unwrap_or(NonZeroU32::MIN)))
        }

        pub fn place(&self, to: EditorRect) {
            let at = ConfigureWindowAux::new()
                .x(to.x as i32)
                .y(to.y as i32)
                .width((to.width as u32).max(1))
                .height((to.height as u32).max(1));
            self.x.configure_window(self.id, &at).ok();
            self.x.flush().ok();
        }

        /// A hole in it. While there is one, what is pressed goes to the window it is in.
        pub fn uncover(&self, all: EditorRect, part: Option<EditorRect>) -> Result<()> {
            let (x, id, any) = (&self.x, self.id, ClipOrdering::UNSORTED);
            match part {
                Some(part) => {
                    let left = around(all, part);
                    x.shape_rectangles(SO::SET, SK::BOUNDING, any, id, 0, 0, &left)?;
                    x.shape_rectangles(SO::SET, SK::INPUT, any, id, 0, 0, &[])?;
                }
                None => {
                    x.shape_mask(SO::SET, SK::BOUNDING, id, 0, 0, x11rb::NONE)?;
                    x.shape_mask(SO::SET, SK::INPUT, id, 0, 0, x11rb::NONE)?;
                }
            }
            Ok(x.flush()?)
        }

        /// The window it is in has this size and no other.
        pub fn only(&self, all: (i32, i32)) -> Result<()> {
            let mut hints = WmSizeHints::get_normal_hints(&self.x, self.of)?
                .reply()?
                .unwrap_or_default();
            (hints.min_size, hints.max_size) = (Some(all), Some(all));
            hints.set_normal_hints(&self.x, self.of)?.check()?;
            Ok(())
        }

        pub fn show(&self, yes: bool) {
            match yes {
                true => self.x.map_window(self.id).ok(),
                false => self.x.unmap_window(self.id).ok(),
            };
            self.x.flush().ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn a_rounded_size_is_not_asked_for_again() {
        // 614 pixels at 133 %, of which Hyprland makes 613.
        let wanted = size(px(581.25), px(460.25));
        assert!(alike(size(px(581.25), px(459.75)), wanted));
        assert!(!alike(size(px(581.25), px(436.0)), wanted));
        assert!(!alike(size(px(600.0), px(460.25)), wanted));
    }

    #[test]
    fn a_list_over_a_plugin_leaves_what_is_around_it() {
        let all = |x, y, width, height| EditorRect {
            x,
            y,
            width,
            height,
        };
        let left = |part| -> Vec<_> {
            let left = holder::around(all(0.0, 0.0, 100.0, 50.0), part);
            left.iter().map(|r| (r.x, r.y, r.width, r.height)).collect()
        };
        let some = left(all(10.0, -5.0, 30.0, 25.0));
        assert_eq!(some, [(0, 0, 10, 20), (40, 0, 60, 20), (0, 20, 100, 30)]);
        assert!(left(all(-1.0, -1.0, 200.0, 200.0)).is_empty());
    }

    #[test]
    fn a_preset_stays_in_its_folder() {
        let file = |n| preset_file(Path::new("/a"), Path::new("/p/Synth.vst3"), n);
        let good = PathBuf::from("/a/presets/Synth/Bass/Warm 1.5.vstpreset");
        assert_eq!(file("Bass/Warm 1.5").unwrap(), good);
        for bad in ["", "/etc/x", "../x", "a//b", "a/../../b", "C:\\x"] {
            assert!(file(bad).is_err(), "{bad}");
        }
    }
}
