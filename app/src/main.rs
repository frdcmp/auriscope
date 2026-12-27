//! Auriscope: the window, drawn with GPUI. The Player and the Studio.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod control;
mod mixdown;
mod model;
mod prefs;
mod rack;
mod record;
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

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use gpui_kit::component::TitleBar;
use gpui_kit::{App, AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};

use control::{Command, Part};
use suite::Suite;
use window::Shell;

const USAGE: &str = "\
Usage: auriscope [FILE]               a sound in the Player; a script (.xlsx, .csv)
                                      or a project (.auri) in the Studio
       auriscope record --help        record a script for another program
       auriscope ctl COMMAND ...      control the open window

  -V, --version  print the version and exit
  -h, --help     print this help and exit";

/// Without what the system's fonts and dialogs have to say about themselves.
const LOG: &str = "warn,fontdb=error,gpui::text_system=error,zbus=error";

/// What the window opens with, and whether somebody waits for the report.
#[derive(Default)]
struct Start {
    file: Option<PathBuf>,
    mic: Option<String>,
    record: bool,
}

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(LOG)).init();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let words = || -> Vec<String> {
        let rest = args.iter().skip(1);
        rest.map(|a| a.to_string_lossy().into_owned()).collect()
    };
    let fail = |e: anyhow::Error| {
        eprintln!("{e:#}");
        ExitCode::FAILURE
    };
    // A file called `record` is still opened, as `./record`.
    let start = match args.first().and_then(|a| a.to_str()) {
        Some("ctl") => {
            let words = words();
            if words.is_empty() || words.iter().any(|a| a == "--help" || a == "-h") {
                println!("{}", control::help());
                return ExitCode::SUCCESS;
            }
            return match control::parse(&words).and_then(|c| control::ask(&c)) {
                Ok(answer) => {
                    println!("{answer}");
                    ExitCode::from(u8::from(answer.starts_with("{\"failed\"")))
                }
                Err(e) => fail(e),
            };
        }
        Some("record") => {
            let words = words();
            if words.iter().any(|a| a == "--help" || a == "-h") {
                println!("{}", record::HELP);
                return ExitCode::SUCCESS;
            }
            match record::run(&words) {
                Ok(record::Next::Done(all)) => return ExitCode::from(if all { 0 } else { 3 }),
                Ok(record::Next::Window { file, mic }) => Start {
                    file,
                    mic,
                    record: true,
                },
                Err(e) => return fail(e),
            }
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
        _ => Start {
            file: args.first().and_then(|a| std::path::absolute(a).ok()),
            ..Start::default()
        },
    };
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| open(start, cx));
    ExitCode::SUCCESS
}

fn open(start: Start, cx: &mut App) {
    gpui_kit::init(cx);
    theme::init(cx);
    window::bind_keys(cx);
    let suite = Suite::new(cx);
    let (closing, waited) = (suite.clone(), start.record);
    cx.on_window_closed(move |cx, _| {
        if cx.windows().is_empty() {
            closing.leave(cx);
            if waited {
                report();
            }
            cx.quit();
        }
    })
    .detach();
    answer(&suite, cx);

    if let Some(mic) = start.mic {
        suite.studio.update(cx, |s, _| s.prefs.mic = Some(mic));
    }
    if start.record {
        let part = Part::Studio;
        suite.run(Command::Show { part }, cx).ok();
    }
    if let Some(path) = start.file {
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
        fit(1360., screen.map(|s| s.width), 1040.),
        fit(860., screen.map(|s| s.height), 560.),
    );
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(wide, high),
            cx,
        ))),
        window_min_size: Some(size(px(1040.), px(560.))),
        app_id: Some("io.github.frdcmp.Auriscope".into()),
        // For X11; elsewhere it comes from the program or its .desktop file.
        icon: image::load_from_memory(include_bytes!("../../assets/icon.png"))
            .ok()
            .map(|i| Arc::new(i.to_rgba8())),
        ..TitleBar::window_options()
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| Shell::new(suite, window, cx))
    })
    .detach();
}

/// Tells the program that waited what was recorded, and ends with its code.
fn report() {
    let last = studio::LAST.lock().unwrap().take();
    let code = match last.map(|path| record::report(&path)) {
        None | Some(Ok(true)) => 0,
        Some(Ok(false)) => 3,
        Some(Err(e)) => {
            eprintln!("{e:#}");
            1
        }
    };
    std::process::exit(code);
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
