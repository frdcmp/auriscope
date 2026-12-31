//! The windows of the instruments, from here: `plugin` is what runs in each.

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::{Context as _, Result};
use auriscope::instrument;
use auriscope::project::Project;

use crate::plugin::{ASKED, Ask, Shown, Tell};
use crate::prefs::Prefs;
use crate::text;
use crate::track;

struct Front {
    child: Child,
    to: ChildStdin,
    /// What it knows.
    shown: Shown,
    /// Its plugin is being read, there is no window yet.
    opens: bool,
}

/// What one says; none: it is gone.
type Said = (u32, Option<Tell>);

pub struct Fronts {
    all: HashMap<u32, Front>,
    count: u32,
    tx: async_channel::Sender<Said>,
    rx: async_channel::Receiver<Said>,
}

impl Default for Fronts {
    fn default() -> Self {
        let (tx, rx) = async_channel::unbounded();
        Self {
            all: HashMap::new(),
            count: 0,
            tx,
            rx,
        }
    }
}

impl Front {
    fn ask(&mut self, what: &Ask) {
        let line = serde_json::to_string(what).unwrap_or_default();
        let done = writeln!(self.to, "{line}").and_then(|()| self.to.flush());
        // It is ending: that is heard by itself.
        done.ok();
    }

    fn end(mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

static SCALE: AtomicU32 = AtomicU32::new(0);

/// How large things are drawn, as Auriscope's own window has it.
pub fn set_scale(scale: f32) {
    SCALE.store(scale.to_bits(), Ordering::Relaxed);
}

#[cfg(target_os = "linux")]
fn scale() -> f32 {
    Some(f32::from_bits(SCALE.load(Ordering::Relaxed)))
        .filter(|s| *s >= 1.0)
        .unwrap_or(1.0)
}

/// Whether what X11 windows draw is shown as it is, not made larger by the desktop:
/// then they are told of a display with all the pixels it has.
#[cfg(target_os = "linux")]
fn own_pixels(x: &impl x11rb::connection::Connection, root: u32) -> Result<bool> {
    use x11rb::protocol::randr::ConnectionExt as _;
    let all = x.randr_get_screen_resources_current(root)?.reply()?;
    for output in all.outputs {
        let output = x.randr_get_output_info(output, 0)?.reply()?;
        let best = output.modes.first();
        let best = best.and_then(|m| all.modes.iter().find(|a| a.id == *m));
        if output.crtc == 0 {
            continue;
        }
        let now = x.randr_get_crtc_info(output.crtc, 0)?.reply()?;
        let long = |w: u16, h: u16| w.max(h);
        if best.is_some_and(|b| long(b.width, b.height) != long(now.width, now.height)) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The screens of plugins are X11's, and so is what is around them.
#[cfg(target_os = "linux")]
fn on_x11(command: &mut Command) -> Result<()> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};
    const SCALE: &str = "GPUI_X11_SCALE_FACTOR";
    let (x, screen) = x11rb::connect(None).ok().context(text::NEEDS_X11)?;
    let root = x.setup().roots[screen].root;
    let (all, kind) = (AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING);
    let set = x.get_property(false, root, all, kind, 0, u32::MAX / 4)?;
    let set = String::from_utf8_lossy(&set.reply()?.value).contains("Xft.dpi");
    let set = set
        || [SCALE, "GDK_SCALE"]
            .iter()
            .any(|v| std::env::var_os(v).is_some());
    // Under Wayland most desktops make it larger. By the size of the display it would
    // be done twice.
    if !set && std::env::var_os("WAYLAND_DISPLAY").is_some() {
        let scale = if own_pixels(&x, root)? { scale() } else { 1.0 };
        command.env(SCALE, scale.to_string());
    }
    command.env_remove("WAYLAND_DISPLAY");
    Ok(())
}

/// What the window of the instrument of a track has in it.
fn shown(project: &Project, home: &std::path::Path, prefs: &Prefs, name: &str) -> Option<Shown> {
    let t = &project.tracks[project.track(name)?];
    let i = t.instrument.as_ref()?;
    Some(Shown {
        plugin: i.plugin.clone(),
        on: i.on,
        state: i.state.as_ref().map(|s| home.join(s)),
        preset: i.preset.clone(),
        track: name.to_owned(),
        colour: track::rgb_of(t),
        folder: prefs.instruments(),
        rate: project.sample_rate,
        bpm: project.tempo.bpm,
        speakers: prefs.speakers.clone(),
        to: std::path::PathBuf::new(),
    })
}

impl Fronts {
    /// The tracks that have one open.
    pub fn open(&self) -> Vec<String> {
        let mut all: Vec<_> = self.all.values().map(|f| f.shown.track.clone()).collect();
        all.sort();
        all
    }

    /// One is not there yet: Windows plugins take some seconds.
    pub fn opens(&self) -> bool {
        self.all.values().any(|f| f.opens)
    }

    /// Opens it, or brings it over the others.
    pub fn show(
        &mut self,
        project: &Project,
        home: &std::path::Path,
        prefs: &Prefs,
        track: &str,
    ) -> Result<()> {
        if let Some(f) = self.all.values_mut().find(|f| f.shown.track == track) {
            f.ask(&Ask::Raise);
            return Ok(());
        }
        let shown = shown(project, home, prefs, track);
        let mut shown = shown.with_context(|| format!("{track} has no instrument"))?;
        self.count += 1;
        let id = self.count;
        let own = format!("auriscope-instrument-{}-{id}", std::process::id());
        shown.to = std::env::temp_dir().join(own);
        let mut command = Command::new(instrument::own_program()?);
        command
            .arg(ASKED)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        #[cfg(target_os = "linux")]
        on_x11(&mut command)?;
        let mut child = command.spawn()?;
        let (to, from) = (child.stdin.take(), child.stdout.take());
        let (to, from) = to.zip(from).context("no way to talk to it")?;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(from).lines().map_while(Result::ok) {
                // The plugin may write there too.
                if let Ok(said) = serde_json::from_str(&line) {
                    tx.send_blocking((id, Some(said))).ok();
                }
            }
            tx.send_blocking((id, None)).ok();
        });
        let mut front = Front {
            child,
            to,
            shown,
            opens: true,
        };
        let all = front.shown.clone();
        front.ask(&Ask::Show {
            all: Box::new(all),
            load: false,
        });
        self.all.insert(id, front);
        Ok(())
    }

    pub fn hide(&mut self, track: &str) {
        let of = |(_, f): &(&u32, &Front)| f.shown.track == track;
        if let Some(id) = self.all.iter().find(of).map(|f| *f.0)
            && let Some(front) = self.all.remove(&id)
        {
            front.end();
        }
    }

    pub fn hide_all(&mut self) {
        self.all.drain().for_each(|(_, f)| f.end());
    }

    /// The next thing one says, with its track.
    pub fn next(&mut self) -> Option<(String, Tell)> {
        while let Ok((id, said)) = self.rx.try_recv() {
            match said {
                Some(said) => {
                    if let Some(f) = self.all.get_mut(&id) {
                        f.opens = false;
                        return Some((f.shown.track.clone(), said));
                    }
                }
                None => {
                    if let Some(f) = self.all.remove(&id) {
                        let (track, opens) = (f.shown.track.clone(), f.opens);
                        f.end();
                        if opens {
                            let why = text::INSTRUMENT_ENDED.to_owned();
                            return Some((track, Tell::Failed(why)));
                        }
                    }
                }
            }
        }
        None
    }

    /// A track is called otherwise.
    pub fn rename(&mut self, from: &str, to: &str) {
        for f in self.all.values_mut().filter(|f| f.shown.track == from) {
            f.shown.track = to.to_owned();
            let all = f.shown.clone();
            f.ask(&Ask::Show {
                all: Box::new(all),
                load: false,
            });
        }
    }

    /// Each has what the project has; `from`: the track whose window it comes from.
    /// Those of what is not there any more go.
    pub fn follow(
        &mut self,
        project: &Project,
        home: &std::path::Path,
        prefs: &Prefs,
        from: Option<&str>,
    ) {
        let mut gone = Vec::new();
        for (id, f) in &mut self.all {
            let new = shown(project, home, prefs, &f.shown.track);
            let Some(mut new) = new.filter(|n| n.plugin == f.shown.plugin) else {
                gone.push(*id);
                continue;
            };
            new.to.clone_from(&f.shown.to);
            if new != f.shown {
                let own = from == Some(new.track.as_str());
                let load = new.state != f.shown.state && !own;
                f.shown = new.clone();
                f.ask(&Ask::Show {
                    all: Box::new(new),
                    load,
                });
            }
        }
        for front in gone.iter().filter_map(|id| self.all.remove(id)) {
            front.end();
        }
    }
}

impl Drop for Fronts {
    fn drop(&mut self) {
        self.hide_all();
    }
}
