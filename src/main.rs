//! Auriscope — audio player and analyser.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ui;

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    let arg = std::env::args_os().nth(1);
    // A file called `record` is still opened, as `./record`.
    if arg.as_deref().is_some_and(|a| a == "record") {
        let args: Vec<String> = std::env::args_os()
            .skip(2)
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        return ui::record::main(&args);
    }
    // A double click on a project.
    if let Some(file) = arg.as_ref().map(PathBuf::from)
        && file
            .extension()
            .is_some_and(|e| e == auriscope::project::EXTENSION)
    {
        return ui::record::main(&[file.to_string_lossy().into_owned()]);
    }
    // `--version` is what the installer reads to decide whether an update is
    // due, so it prints the bare number and nothing else. On Windows the
    // release build has no console attached; these still work when run from
    // one, and are harmless when double-clicked.
    match arg.as_deref().and_then(|a| a.to_str()) {
        Some("--version" | "-V") => {
            println!("{}", ui::update::version_line());
            return ExitCode::SUCCESS;
        }
        Some("--help" | "-h") => {
            println!(
                "Auriscope {} — audio player and analyser\n\n\
                 Usage: auriscope [FILE]\n       \
                 auriscope PROJECT.auri         open a recording project\n       \
                 auriscope record --help        record and edit, line by line\n\n\
                 Options:\n  \
                 -V, --version  print the version and exit\n  \
                 -h, --help     print this help and exit\n\n\
                 Opening a file is also possible from the launcher, by drag and\n\
                 drop, or with Ctrl+O once the window is up.",
                env!("CARGO_PKG_VERSION")
            );
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let initial: Option<PathBuf> = arg.map(PathBuf::from);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Auriscope")
            .with_app_id("io.github.frdcmp.Auriscope")
            .with_icon(ui::icon::window_icon())
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 400.0])
            // We draw our own title bar (GNOME-style window buttons), so no
            // server-side decorations.
            .with_decorations(false)
            .with_drag_and_drop(true),
        ..Default::default()
    };
    let ran = eframe::run_native(
        "Auriscope",
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, initial)))),
    );
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}
