//! The first page: a new project, or one that is already there.

use std::path::{Path, PathBuf};

use auriscope::project::{self, EXTENSION, Start as With};
use eframe::egui::{self, RichText, Ui, vec2};

use super::look::*;
use super::prefs::Prefs;

pub struct Start {
    name: String,
    folder: PathBuf,
    /// A script or a sound to begin with.
    from: Option<PathBuf>,
    pub error: Option<String>,
}

pub fn is_script(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "toml")
}

/// What a file is to a new project.
pub fn with(path: Option<&Path>) -> With<'_> {
    match path {
        None => With::Empty,
        Some(p) if is_script(p) => With::Script(p),
        Some(p) => With::Audio(p),
    }
}

impl Start {
    pub fn new(prefs: &Prefs, from: Option<PathBuf>) -> Self {
        let folder = prefs.projects();
        let base = from
            .as_ref()
            .and_then(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "New project".into());
        // The first name that is free.
        let name = (1..)
            .map(|n| match n {
                1 => base.clone(),
                n => format!("{base} {n}"),
            })
            .find(|n| !folder.join(n).exists())
            .unwrap_or(base);
        Self {
            name,
            folder,
            from,
            error: None,
        }
    }

    /// Draws the page, and gives the project to open once there is one.
    pub fn show(&mut self, ui: &mut Ui, prefs: &mut Prefs) -> Option<PathBuf> {
        let mut open = None;
        let page = ui.max_rect().shrink2(vec2(40.0, 34.0));
        let half = (page.width() - 48.0) / 2.0;
        let left = egui::Rect::from_min_size(page.min, vec2(half, page.height()));
        let right = left.translate(vec2(half + 48.0, 0.0));
        let part = |ui: &mut Ui, r| ui.new_child(egui::UiBuilder::new().max_rect(r));

        let ui_left = &mut part(ui, left);
        ui_left.spacing_mut().item_spacing.y = 8.0;
        self.new_project(ui_left, prefs, &mut open);

        let ui_right = &mut part(ui, right);
        title(ui_right, "Open");
        ui_right.add_space(8.0);
        if Button::new(&format!("{}  Open a project…", icon::FOLDER), "")
            .tall(32.0)
            .show(ui_right)
        {
            open = rfd::FileDialog::new()
                .set_title("Open a project")
                .set_directory(&self.folder)
                .add_filter("Auriscope project", &[EXTENSION])
                .pick_file()
                .or(open);
        }
        ui_right.add_space(14.0);
        let there: Vec<_> = prefs.recent.iter().filter(|p| p.exists()).collect();
        if there.is_empty() {
            note(ui_right, "The projects you open will be listed here.");
        }
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui_right, |ui| {
                for path in there {
                    let name = path.file_stem().unwrap_or_default().to_string_lossy();
                    let folder = path.parent().and_then(Path::parent);
                    let folder = folder.map(|f| f.display().to_string()).unwrap_or_default();
                    if row(ui, &name, &folder, false).clicked() {
                        open = Some(path.clone());
                    }
                }
            });
        open
    }

    fn new_project(&mut self, ui: &mut Ui, prefs: &mut Prefs, open: &mut Option<PathBuf>) {
        title(ui, "New project");
        ui.add_space(8.0);
        let label = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).color(SOFT));
        };
        label(ui, "Name");
        let field = egui::TextEdit::singleline(&mut self.name)
            .desired_width(f32::INFINITY)
            .margin(vec2(10.0, 8.0));
        let entered = ui.add(field).lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.add_space(6.0);
        label(ui, "In the folder");
        ui.horizontal(|ui| {
            if Button::new("Choose…", "").show(ui)
                && let Some(to) = rfd::FileDialog::new()
                    .set_title("Where projects go")
                    .set_directory(&self.folder)
                    .pick_folder()
            {
                prefs.folder = Some(to.clone());
                prefs.save();
                self.folder = to;
            }
            ui.add(egui::Label::new(self.folder.display().to_string()).truncate());
        });
        ui.add_space(6.0);
        label(ui, "Starting from");
        ui.horizontal(|ui| {
            if Button::new("Nothing", "").on(self.from.is_none()).show(ui) {
                self.from = None;
            }
            let script = self.from.as_ref().is_some_and(|p| is_script(p));
            let sound = self.from.is_some() && !script;
            if Button::new("A script…", "")
                .on(script)
                .tip("Lines to read, written in a .toml file")
                .show(ui)
                && let Some(p) = rfd::FileDialog::new()
                    .set_title("The script")
                    .add_filter("Script", &["toml"])
                    .pick_file()
            {
                self.from = Some(p);
            }
            if Button::new("A sound…", "")
                .on(sound)
                .tip("An audio file to edit; the file itself is not touched")
                .show(ui)
                && let Some(p) = rfd::FileDialog::new()
                    .set_title("The sound to edit")
                    .add_filter(
                        "Audio",
                        &["wav", "flac", "mp3", "ogg", "m4a", "aiff", "aif", "aac"],
                    )
                    .add_filter("Every file", &["*"])
                    .pick_file()
            {
                self.from = Some(p);
            }
        });
        if let Some(p) = &self.from {
            note(ui, &p.display().to_string());
        }
        ui.add_space(12.0);
        let create = Button::new("Create", "")
            .kind(Kind::Keep)
            .tall(40.0)
            .show(ui);
        if create || entered {
            match project::create(&self.folder, &self.name, with(self.from.as_deref())) {
                Ok(file) => *open = Some(file),
                Err(e) => self.error = Some(format!("{e:#}")),
            }
        }
        if let Some(e) = &self.error {
            ui.add(egui::Label::new(RichText::new(e).color(RED)).wrap());
        }
        ui.add_space(20.0);
        note(
            ui,
            "A project is a folder: the recordings as they were made in audio, the finished \
             files in export, and your edits in the .auri file. Recordings are never changed.",
        );
    }
}
