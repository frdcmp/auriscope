//! Auriscope: the window, drawn with GPUI. The Player and the Studio.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adding;
mod control;
mod floating;
mod flow;
mod front;
mod gear;
mod history;
mod incoming;
mod keys;
mod logo;
mod menus;
mod mixdown;
mod model;
mod performance;
mod plugin;
mod prefs;
mod press;
mod rack;
mod script;
mod settings;
mod side;
mod stage;
mod studio;
mod suite;
mod text;
mod theme;
mod track;
mod update;
mod views;
mod window;

use std::cell::Cell;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::TitleBar;
use gpui_kit::{App, AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};

use control::Command;
use suite::Suite;
use window::Shell;

const USAGE: &str = "\
Usage: auriscope [FILE]               a sound in the Player; a script (.xlsx, .csv)
                                      or a project (.auri) in the Studio
       auriscope ctl COMMAND ...      control the open window
       auriscope --update             put the newest release in place of this one

  -V, --version  print the version and exit
  -h, --help     print this help and exit";

/// Without what the system's fonts and dialogs have to say about themselves.
/// The smallest window: less than half of a usual screen.
const LEAST: (f32, f32) = (860.0, 560.0);
const LOG: &str = "warn,fontdb=error,gpui::text_system=error,zbus=error";

fn main() -> ExitCode {
    auriscope::instrument::serve();
    auriscope::scan::serve();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(LOG)).init();
    plugin::serve();
    update::begin();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let words = || -> Vec<String> {
        let rest = args.iter().skip(1);
        rest.map(|a| a.to_string_lossy().into_owned()).collect()
    };
    let fail = |e: anyhow::Error| {
        eprintln!("{e:#}");
        ExitCode::FAILURE
    };
    // A file called `ctl` is still opened, as `./ctl`.
    let file = match args.first().and_then(|a| a.to_str()) {
        Some("ctl") => {
            let words = words();
            if words.is_empty() || words.iter().any(|a| a == "--help" || a == "-h") {
                println!("{}", control::help());
                return ExitCode::SUCCESS;
            }
            let answer = match words[0].as_str() {
                "wait" => control::wait(),
                "instruments" => Ok(control::instruments(
                    words.get(1).is_some_and(|w| w == "again"),
                )),
                "instrument_presets" if words.len() > 1 => Ok(control::presets(&words[1])),
                _ => control::parse(&words).and_then(|c| control::ask(&c)),
            };
            return match answer {
                Ok(answer) => {
                    println!("{answer}");
                    ExitCode::from(u8::from(answer.starts_with("{\"failed\"")))
                }
                Err(e) => fail(e),
            };
        }
        Some("--help" | "-h") => {
            println!(
                "Auriscope {}\n\n{USAGE}\n\n{}",
                update::CURRENT,
                control::help()
            );
            return ExitCode::SUCCESS;
        }
        Some("--version" | "-V") => {
            println!("{}", update::version_line());
            return ExitCode::SUCCESS;
        }
        Some("--update") => return update_now().map_or_else(fail, |()| ExitCode::SUCCESS),
        _ => args.first().and_then(|a| std::path::absolute(a).ok()),
    };
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| open(file, cx));
    ExitCode::SUCCESS
}

fn open(file: Option<PathBuf>, cx: &mut App) {
    gpui_kit::init(cx);
    theme::init(cx);
    keys::bind(cx);
    let suite = Suite::new(cx);
    let closing = suite.clone();
    // With the main window all goes, whatever else is open.
    let main = Rc::new(Cell::new(None));
    let opened = main.clone();
    cx.on_window_closed(move |cx, which| {
        if main.get() == Some(which) {
            closing.leave(cx);
            cx.quit();
        }
    })
    .detach();
    answer(&suite, cx);

    if let Some(path) = file {
        suite.run(Command::Open { path }, cx).ok();
    }
    // A small screen gets a smaller window, with room for the taskbar.
    let screen = cx.primary_display().map(|d| d.bounds().size);
    let fit = |want: f32, screen: Option<gpui_kit::gpui::Pixels>, least: f32| {
        px(want
            .min(screen.map_or(want, |s| f32::from(s) * 0.92))
            .max(least))
    };
    let (wide, high) = (
        fit(1360., screen.map(|s| s.width), LEAST.0),
        fit(860., screen.map(|s| s.height), LEAST.1),
    );
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(wide, high),
            cx,
        ))),
        window_min_size: Some(size(px(LEAST.0), px(LEAST.1))),
        app_id: Some("io.github.frdcmp.Auriscope".into()),
        // For X11; elsewhere it comes from the program or its .desktop file.
        icon: image::load_from_memory(include_bytes!("../../assets/icon.png"))
            .ok()
            .map(|i| Arc::new(i.to_rgba8())),
        ..TitleBar::window_options()
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        opened.set(Some(window.window_handle().window_id()));
        cx.new(|cx| Shell::new(suite, window, cx))
    })
    .detach();
}

/// From a terminal: the newest release, if this is not it.
fn update_now() -> anyhow::Result<()> {
    let Some(release) = update::newer()? else {
        println!("Auriscope {} is the newest", update::CURRENT);
        return Ok(());
    };
    if release.archive.is_none() {
        anyhow::bail!("{}: {}", text::no_archive(&release.version), release.url);
    }
    println!("{}", text::getting(&release.version));
    update::put(&release)?;
    println!(
        "Auriscope {} is in place: it starts with the next start",
        release.version
    );
    Ok(())
}

/// Commands from outside, one after the other.
fn answer(suite: &Suite, cx: &mut App) {
    let (tx, rx) = async_channel::unbounded::<control::Request>();
    if let Err(e) = control::serve(tx) {
        log::warn!("control from outside: {e:#}");
        return;
    }
    let suite = suite.clone();
    cx.spawn(async move |cx| {
        while let Ok(request) = rx.recv().await {
            let answer = cx.update(|cx| suite.run(request.command, cx).map(|()| suite.state(cx)));
            request.answer.send(answer).ok();
        }
    })
    .detach();
}
