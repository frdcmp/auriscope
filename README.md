<div align="center">
  <img src="assets/icon.png" width="96" alt="Auriscope logo" />

  # Auriscope

  ### An audio player, analyser and recording studio for Linux, Windows and macOS

  *Play a file, and **see** it. Record, edit and mix, a voice or a song.*

  [![License: GPL v3](https://img.shields.io/badge/License-GPLv3-ff6f5a.svg?style=flat-square)](LICENSE)
  [![Rust](https://img.shields.io/badge/Rust-1.101+-3a4150.svg?logo=rust&logoColor=white&style=flat-square)](https://www.rust-lang.org/)
  [![GUI](https://img.shields.io/badge/GUI-GPUI-432d2a.svg?style=flat-square)](https://www.gpui.rs/)
  [![Decoding](https://img.shields.io/badge/Decode-Symphonia_0.6-c96f6a.svg?style=flat-square)](https://github.com/pdeljanov/Symphonia)
  [![Platform](https://img.shields.io/badge/Platform-Linux_%7C_Windows_%7C_macOS-2b2b35.svg?style=flat-square)](#-install)
  ![Status](https://img.shields.io/badge/Status-Beta-3fa46a.svg?style=flat-square)

  **[⬇ Download the latest release](https://github.com/frdcmp/auriscope/releases/latest)**
  &nbsp;·&nbsp; Linux `.tar.gz` &nbsp;·&nbsp; Windows `.zip` &nbsp;·&nbsp; macOS `.zip`
</div>

<div align="center">
  <img src="assets/screenshot.png" width="100%" alt="The Player showing a log sweep and two tones, with a clipped region flagged in red" />
  <sub><i>A synthetic test file: a log sweep on the left, two tones and impulses on the right, a clipped burst at 0:05 flagged in red.</i></sub>
</div>

---

> An auriscope is the instrument a doctor uses to look inside the ear.
> This one is for looking inside the audio.

Two rooms in one window. It opens in the Studio, and an audio file opens in the Player; a click on the name at the top left goes from one to the other:

- the **Player** opens any audio file and shows it: the waveform, a spectrogram of the whole file, a live spectrum, and its loudness, levels and problems;
- the **Studio** records, edits and mixes: tracks with their own effects, a marker for every file, sessions made from a script in Excel or CSV, and songs with a tempo, loops, instruments and a guitar through an amp.

Both can be driven from outside: whatever a button does, a command does too, and answers in JSON. Underneath sits a playback engine whose audio callback never blocks, never allocates and never takes a lock. Your files are never changed: effects and edits go into new ones.

---

## 🚀 Install

**Linux**, one line, no root:

```bash
curl -fsSL https://raw.githubusercontent.com/frdcmp/auriscope/main/install.sh | bash
```

**Windows**, one line, no admin, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/frdcmp/auriscope/main/install.ps1 | iex
```

**macOS**: download the `macos.zip` of the [latest release](https://github.com/frdcmp/auriscope/releases/latest), unzip it and move `Auriscope.app` to Applications. It is not signed by an Apple developer, so macOS refuses it the first time: open it once with right-click → *Open*, or, on macOS 15 and newer, *System Settings → Privacy & Security → Open Anyway*. On Apple silicon it runs through Rosetta.

The two scripts check the release SHA-256 and install for the current user only, into `~/.local` or `%LOCALAPPDATA%\Programs\Auriscope`, with a launcher entry and the icon; projects open with a double click, and on Linux audio files can too. **To update, run the same command again**, or press the notice in the title bar when a new version is out. It does nothing if you already have the newest version.

<details>
<summary><b>Manual download, installer flags and file associations</b></summary>

Every release carries `auriscope-<version>-x86_64-windows.zip`, `auriscope-<version>-x86_64-linux.tar.gz` and `auriscope-<version>-x86_64-macos.zip`, each with a `.sha256` beside it. Unpack anywhere and run it. There is nothing to install. Windows will warn that the publisher is unknown, because the binary is not code-signed: choose *More info → Run anyway*. The app checks once a day for a newer release and updates itself when its notice is pressed, so a hand-installed copy is not a dead end.

| Flag | What it does |
| :--- | :--- |
| `--git` | Build and install the newest `main` from GitHub. Linux only. |
| `--source` | Build and install the working tree you run it from. Linux only. |
| `--version vX.Y.Z` | Install a specific release. |
| `--force` | Reinstall even if that version is already there. |
| `--uninstall` | Remove everything the script installed. |

Piping leaves no script to pass flags to, so fetch it into a shell or a block first:

```bash
curl -fsSL https://raw.githubusercontent.com/frdcmp/auriscope/main/install.sh | bash -s -- --uninstall
```
```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/frdcmp/auriscope/main/install.ps1))) -Uninstall
```

To make Auriscope the default for a file type on Linux:

```bash
xdg-mime default io.github.frdcmp.Auriscope.desktop audio/x-wav
```

WAV resolves to more than one MIME type. If a file still opens elsewhere, run `gio info -a standard::content-type yourfile.wav` and claim that string too.

</details>

---

## ✨ Features

| | | |
| :---: | :--- | :--- |
| 🌊 | **Waveform** | Peak and RMS drawn from a multi-resolution pyramid, so a two-hour file zoomed out reads a few thousand cached values instead of millions of samples. A lane for each channel, a dBFS scale, clipped runs in red, zoom down to the single sample, and an overview of the whole file above. |
| 🔥 | **Spectrogram** | An STFT of the whole file, computed again as you zoom. Window size, overlap and function, linear or log frequency, palettes and one of your own, contrast, and reassignment for razor-thin lines. By itself, or with the waveform drawn over it. |
| 📈 | **Realtime spectrum** | A separate, cheap FFT over whatever just went to the output device, with averaging and a decaying peak-hold trace. |
| 📊 | **Measurements** | Integrated, short-term and momentary LUFS, loudness range and true peak (EBU R128). Clipping, DC offset, noise floor, stereo correlation, levels of each channel, the format and its tags, what a Broadcast Wave says of itself, and the file's own markers, on the views too. |
| 🎛️ | **A real player** | Sample-accurate seeking, select and loop, volume, one channel on its own. Double-click, drag and drop, `Ctrl+O`, the command line, and the files opened last. |
| 🎙️ | **The Studio** | Many tracks, each with its own effects, in groups and folders. Record, edit, mix, and export tracks and markers in any format. Undo, versions and backups. [More below](#-the-studio). |
| 📜 | **Voices from a script** | A spreadsheet becomes a session: a track for each character, a marker for each line, its reference under it. The **Script Recorder** shows the lines in large letters and goes from one to the next by itself: reference, countdown, recording. |
| 🎹 | **Songs** | A tempo, a metronome and a grid of bars and beats. The parts of the song named over the times, and a loop around any of them. MIDI clips, played by VST3 instruments in their own windows, with presets. |
| 🎸 | **A guitar, live** | Plug it in and hear it at once through an amp and a cabinet: 28 amps and pedals and 19 cabinets come with it, and it opens Neural Amp Modeler files. The track says how late you hear yourself. |
| ⏱️ | **Performance** | How much of its time the sound takes, by track, and when and where it broke. |
| 🪄 | **Effects** | Equaliser, pitch, drive, compressor, delay, reverb and more, with presets such as Orc, Guardian or Cave. Heard at once, saved to a new file. [More below](#-effects). |
| 📸 | **Pictures** | The camera saves the view as a PNG with time, frequency and decibel axes. |
| 🤖 | **Made for programs too** | `auriscope ctl` drives the open window; `auriscope-cli` does the analysis with no window at all, for one file or thousands. [More below](#-command-line). |

![A voice in the Player: the waveform over the spectrogram, its spectrum below, its loudness and checks at the right](docs/voice.png)

<div align="center"><sub><i>A voice in the Player: four seconds of it, close up. The lines are its harmonics; at the right, how loud it is and what is wrong with it.</i></sub></div>

<details>
<summary><b>How the spectrogram stays sharp when you zoom</b></summary>

The whole-file pass is computed at one hop, so magnifying past a column per pixel would only enlarge blocks. Zooming instead starts a background re-transform of the visible range, at a hop that suits the current zoom, and sampling interpolates rather than peak-picks wherever the view magnifies.

One honest limit: the hop controls how densely the transform is *sampled*, while true time resolution comes from the window length. To separate events closer together than one window, shorten the window.

The last high-resolution tile keeps being drawn while its replacement is computed, and recomputation waits for the view to settle, so the picture never snaps back to the coarse level between wheel notches. Rendering happens on a worker thread, in parallel across pixel columns. Until it lands, the previous image is drawn shifted and stretched to the new view, so a wheel notch costs a frame, not a redraw.

</details>

<details>
<summary><b>Time-frequency reassignment, and why the lines get thin</b></summary>

An ordinary spectrogram paints each bin's energy at the bin's nominal frequency and the frame's nominal time. A steady tone therefore smears across the window's main lobe, and a click smears across every frame that overlaps it.

**Reassignment** computes two extra transforms per frame, against the time-weighted window and the derivative window. Those give, for each bin, where the energy actually sits in time and what frequency it actually has, and the cell is painted there instead. Tones collapse to hairlines and clicks to single columns. **Sharp lines**, in the View tab. It costs three FFTs per frame instead of one.

Cells more than 70 dB below the frame's peak stay where a plain STFT would put them, because down there the estimates are dominated by leakage and point nowhere useful. Everything else is stored with its *sub-bin position*, one extra byte per cell. Rounding to whole bins would turn a gliding harmonic into a staircase, and smearing it across neighbouring bins would triple the line's width. Keeping the fraction holds lines one bin thin and lets them glide.

**Palettes.** *Amber* is blue in the quiet half and orange above. *Ember* keeps the warmth without the blue. Magma, Inferno, Viridis, Plasma, Turbo and Grey are there too.

</details>

---

## 🏛️ Architecture

```mermaid
flowchart TD
    FILE([Audio file]) --> DEC

    DEC[Decoder thread<br/>Symphonia] -->|generation-tagged chunks| RING[[rtrb ring<br/>lock-free SPSC]]
    RING --> RT[Audio callback<br/>realtime, never blocks]
    RT -->|device frames| OUT([cpal to PipeWire / WASAPI / Core Audio])

    RT -.->|tap, drops on full| TAP[[tap ring]]
    TAP --> LIVE[Live FFT<br/>realfft]

    DEC -->|open pass| PYR[Peak / RMS pyramid]
    DEC -->|open pass| STFT[Spectrogram tiles]
    DEC -->|open pass| LOUD[LUFS, true peak<br/>clip, DC, correlation]

    PYR --> UI
    STFT --> UI
    LOUD --> UI
    LIVE --> UI
    RT -.->|playhead atomic| UI[UI thread<br/>GPUI, ~60 fps]

    UI ==>|play / pause / seek| DEC
    UI ==>|gain, pan, mute| RT

    classDef store fill:#1b1e25,stroke:#3a4150,stroke-width:2px;
    classDef hot fill:#2a1420,stroke:#b6377a,stroke-width:2px;
    class PYR,STFT,LOUD store;
    class RT hot;
```

Three rules shape everything:

1. **The audio callback never blocks.** No locks, no allocation, no file I/O and no logging on that thread. An underrun is an audible click, and clicks in a tool built to hunt for clicks are unacceptable.
2. **Nothing waits on the audio callback either.** If the analysis tap falls behind, the callback drops frames into it rather than waiting for space.
3. **Seeks are generation-stamped.** Every seek bumps an atomic counter. Chunks carry the generation they were made under, and the callback throws away any stale one. That is what makes a seek flush correct without a lock.

<details>
<summary><b>Thread roles, the two analysis paths, memory and seeking</b></summary>

**The decoder** does two jobs. On open it runs a full background pass that builds the pyramid, the spectrogram tiles, the loudness numbers and the clip, DC and correlation statistics, reporting progress so the UI can draw partial results as they arrive. During playback it decodes ahead of the playhead, resamples, maps channels and pushes generation-tagged chunks into the ring.

**The audio callback** copies from the ring, drops stale generations, applies gain and pan, and converts to the device format. It publishes its playhead through an atomic and taps each buffer for the live FFT.

**The UI** owns no audio state. It reads atomics, cached results and the tap ring, then draws. If it stutters, the audio does not.

**Two analysis paths, not one.** The whole-file spectrogram is an offline STFT cached as 8-bit dB columns, max-pooled into coarser levels so that zooming out picks a level rather than recomputing. The realtime spectrum is a separate FFT over the playback tap. Keeping the two apart is what lets the spectrogram be instant. One fed from the tap would fill in only as you listen, which is useless for diagnosis.

**Memory.** The open pass needs every sample once and seeking needs random access, so decoded PCM is cached in RAM as `f32`. The intended design caps this at 2 GB by default, roughly 90 minutes of 48 kHz stereo, and falls back to re-decoding from disk above the cap. That fallback is **not implemented yet**, see the [Roadmap](#-roadmap).

**Seeking depends on the format.** WAV, AIFF and FLAC seek exactly. MP3 and AAC seek to the nearest packet, then decode and discard up to the target sample, honouring encoder delay and padding. You get sample accuracy either way, but the cost differs.

</details>

<details>
<summary><b>Tech stack, and why each crate</b></summary>

| Concern | Crate | Why |
| :--- | :--- | :--- |
| **GUI** | `gpui` 0.3 with `gpui-kit` | The GPU-drawn toolkit of the Zed editor: a retained layout with real typography, and full control of every pixel where the waveforms are. One program for each platform, with no GTK, Qt or webview behind it. |
| **Rendering** | the toolkit's | Vulkan or OpenGL on Linux through `wgpu`, Direct3D 11 on Windows, Metal on macOS. The pictures of `auriscope-cli` are drawn on the CPU. |
| **Decoding** | `symphonia` 0.6 | Pure Rust. WAV, AIFF, CAF, FLAC, ALAC, APE, MP3, AAC, OGG/Vorbis and Matroska, with no FFmpeg to link, audit or ship. |
| **Output** | `cpal` 0.18 | PipeWire and ALSA on Linux, WASAPI on Windows, Core Audio on macOS, one API. |
| **FFT** | `realfft` 3.5 | Exploits real-valued input for roughly twice the throughput, which matters when the whole file is transformed on open. |
| **Resampling** | `rubato` 5.0 | High-quality async sinc, for files whose rate does not match the device. |
| **Loudness** | `ebur128` | The reference R128 implementation, run in the same pass as the pyramid. |
| **Thread plumbing** | `rtrb` 0.4 | Lock-free SPSC rings, for both the playback ring and the analysis tap. |
| **Colour maps** | `colorous` plus our own | Amber and Ember are ours. Magma, inferno, viridis, plasma and turbo come from `colorous`. |
| **Encoding** | LAME, `flacenc`, `vorbis_rs` | MP3, FLAC and OGG, chosen by the file's name. |
| **Amps** | `nam-rs` | Plays Neural Amp Modeler files as they are, with no C++ beside it. |
| **Notes, instruments** | `midly`, `vst3-host` | `.mid` files, and VST3 plugins, each in a process of its own. |
| **Spreadsheets** | `calamine`, `csv`, `rust_xlsxwriter` | Scripts from Excel, LibreOffice or CSV, and the template to fill in. |

**Why not Tauri.** It would mean drawing a spectrogram into a canvas from JavaScript and moving audio frames across the webview boundary sixty times a second. For a tool whose whole job is high-rate custom drawing, that boundary is the wrong place to be.

The engine is a library (`src/`) that knows nothing of windows; `auriscope-cli` and the window (`app/`) are both built on it.

Text is set in [Inter](https://rsms.me/inter/) and [JetBrains Mono](https://www.nerdfonts.com/), both bundled; numbers are always in the second, so that they line up.

</details>

---

## ⌨️ Keyboard and mouse

| Player and Studio | | Studio | |
| :--- | :--- | :--- | :--- |
| `Space` | Play, stop | `R` or `*` | Record, stop |
| `←` `→` | A little back, forward | `Ctrl+X` `C` `V` | Cut, copy, paste |
| `Home` `End` | The start, the end | `Ctrl+Z` | Undo (`Ctrl+Shift+Z`: redo) |
| `/` | Loop | `Del` | Delete (`Shift`: and close the gap) |
| `G` `H` | Zoom out, in (`F`: everything) | `1` `2` `3` | Move, select, split |
| `Esc` | Drop the selection | `Alt+X` | Split at the playhead |
| wheel | Player: zoom at the pointer. Studio: up and down the tracks | `M` `S` | Mute, solo the track |
| `Ctrl`+wheel | Player: along the file. Studio: zoom at the pointer (`Shift`: along) | `Insert` | Add a marker (`C`: the metronome) |
| drag | Select | `↑` `↓` | The marker before, after |
| | | right button | A menu for the track, clip, marker or effect under it |

They are like Cubase's, and each can be changed in the settings (`Ctrl+,`).
All of the Studio's are in [docs/RECORD.md](docs/RECORD.md).

---

## 🤖 Command line

`auriscope ctl` drives the window that is open, Player and Studio alike, and
answers with its state as JSON: `auriscope ctl seek 12.5`, `auriscope ctl record`,
`auriscope ctl --help` for all of it. It is for scripts, and for an assistant working beside
a person: both see the same window. On Windows write `auriscope-cli ctl` instead: a window's
program can't write to a terminal there.

`auriscope-cli` needs no window: the same decoding, the same STFT, the same loudness pass,
with nothing on screen.

```bash
# Everything there is to measure, as JSON on stdout
auriscope-cli analyze take.wav | jq .loudness

# A whole tree of takes, measured in parallel, as a table
auriscope-cli analyze takes/ --all --csv -o takes.csv

# Checked against a delivery spec; exit 1 if anything failed
auriscope-cli qc takes/ --spec specs/mine.toml --render-failures bad/

# The waveform and spectrogram as a PNG, with axes drawn around them
auriscope-cli render take.wav -o take.png

# A tenth of a second around a suspected edit, at a shorter window
auriscope-cli render take.wav --start 3.44 --end 3.62 --window 1024 -o click.png
```

`analyze` writes the file, WAVE header, Broadcast Wave, tags, markers, loudness and
per-channel levels. Four further passes are there for the asking: `--structure` (lead, tail, pauses, breaths),
`--segments`, `--defects` (digital silence, clicks, edit seams, truncation) and
`--spectral` (centroid, rolloff, flatness, codec ceiling, hum). A folder is walked to any
depth and measured in parallel, one JSON object per line or one CSV row per file.

`qc` adds the judging: a TOML spec holds the numbers a client agreed to, each finding
carries a severity and the times it happened, and the exit code tells a failed file from a
broken run. [**docs/QC_SPECS.md**](docs/QC_SPECS.md) is how to write one.

[**`skills/auriscope-cli/`**](skills/auriscope-cli/) is a Claude Code skill, so a model
driving the tool knows what it can measure, when to trust a number over a picture, and how
to write a spec — its references travel with it rather than pointing at a checkout nobody
else has. `install.sh` puts it in `~/.claude/skills/` when that directory already exists
(`--skill` to insist, `--no-skill` to refuse); the Arch packages leave a copy under
`/usr/share/doc/auriscope/skills/` to copy across by hand.

`render` draws a waveform lane and a spectrogram lane per channel — by default the waveform
drawn *over* the spectrogram as one pane, amplitude with a decibel ruler beside it. `--no-merge` splits them apart and `--wave-scale db`
reshapes the envelope into decibels, which is what makes a noise floor and the gap between
two takes visible at all. `--json out.json` writes the report beside the picture with the
framing added: the time range, the frequency range, and what one pixel is worth, so
anything spotted in the image can be turned back into a position in the file.

The axes are the point. A bare spectrogram shows that something happened without saying
when or at what frequency, which is no use to a reader who cannot click on it — a note
weeks later, a batch report, or a model asked what is wrong with a file.

[**docs/CLI.md**](docs/CLI.md) is the full reference: every option, the JSON shape, exit
codes, and the habits that make the output trustworthy — numbers first, how to pick a window size, and
what an edit seam, a codec ceiling or a digital-silence gap actually look like.

<details>
<summary><b>Options</b></summary>

| Option | |
| :--- | :--- |
| `--start` `--end` | Seconds. Only the visible span is analysed, so a zoomed render of a long file is quick. |
| `--width` `--height` `--wave-height` | Pixels. Height is per lane; `--wave-height 0` or `--no-waveform` drops the waveform. |
| `--channel N` | One channel, counting from 0. The default draws them all, stacked. |
| `--window` `--overlap` `--window-fn` `--reassign` | The STFT. Overlap takes `75`, `75%` or `3/4`. |
| `--db MIN:MAX` `--contrast` `--colormap` | Colour mapping. |
| `--min-hz` `--max-hz` `--log` | The frequency axis. Linear by default; `--log` runs from 20 Hz. |
| `--no-merge` `--merge-opacity` `--wave-scale` `--wave-zoom` | The waveform: its own lane or over the spectrogram, linear or dB, and its vertical zoom. |
| `--spectrum` | A level-against-frequency pane for the whole span, below the time lanes. |
| `--no-axes` | The bare spectrogram, no margins and no labels, for feeding somewhere else. |
| `--quiet` | No progress on stderr. Errors still go there; JSON only ever goes to stdout. |

For `analyze` and `qc`:

| Option | |
| :--- | :--- |
| `--structure` `--segments` `--defects` `--spectral` `--all` | The passes that are off by default. |
| `--timeline` | Loudness and level against time, one entry per 100 ms. |
| `--csv` `--jobs N` | A flat table instead of JSON Lines, and how many files at a time. |
| `--spec PATH` `--fail-only` `--render-failures DIR` | `qc` only: the spec, the short list, and a picture of each failure. |

Zooming in re-transforms the visible range at one analysis column per pixel column, the
same way the window does, so a short span is as sharp as the window length allows.

</details>

---

## 🎙️ The Studio

![The Studio: effects on the left, the tracks with their markers in the middle](docs/record.png)

Tracks, each with its effects, volume and pan, and a marker for every file. An agent can
work in it while you look: everything in the window is a command too.

**For voices**

1. **Start from a script**, if there is one: Excel or CSV, with each file's name (`.wav`,
   `.mp3`, `.flac` or `.ogg`), its text, how it is acted and a reference.
   `auriscope-cli script template LINES.xlsx` makes one to fill in, and so does the Studio.
2. **Open it:** the tracks, the markers and the references are there. Change the lines in the
   window, bring a new script in, or export it as it is now.
3. **Record** in the **Script Recorder**: press Space once, and it plays the reference, counts,
   records until the voice ends, and goes to the next line. With no script, write the lines there.
4. **Edit, put effects, export.**

![The Script Recorder, counting down](docs/script-recorder.png)

**For music**

![A song in the Studio: sections over the ruler, a loop around the chorus, the drums in a folder](docs/song.png)

- **Tempo:** a metronome that counts in, a ruler in bars and beats, and a grid things snap to.
- **Sections:** Verse, Chorus… named over the times; press one to go there, loop it, move it.
- **Instruments:** VST3 plugins play MIDI clips, each in a process of its own, so that one that
  breaks does not take your work with it. `.mid` files are imported; there is no window to draw
  notes in yet.
- **Live input:** the loudspeaker on a track lets you hear a guitar or a voice at once through
  its effects, with the delay in milliseconds by its name.
- **Performance:** how much of its time the sound takes, by track, how late you hear yourself,
  and where it broke, if it did.

<div align="center">
  <img src="docs/amp.png" width="338" alt="The Amp Simulator: the amp's photograph, its name and its knobs" />
  &nbsp;&nbsp;
  <img src="docs/performance.png" width="340" alt="The Performance panel: the load of each track, the live latency and the dropouts" />
  <br />
  <sub><i>The Amp Simulator on the guitar, and the Performance panel. Photograph of the amp: Junya Ogura, <a href="https://creativecommons.org/licenses/by-sa/2.0/">CC BY-SA 2.0</a>; all of them are in <a href="assets/gear/CREDITS.md">CREDITS.md</a>.</i></sub>
</div>

**For both**

- **Groups and folders:** a group has one fader and one chain of effects for many tracks; a
  folder keeps them together, to hide, mute, solo and move as one.
- **Solo the selected track**, if you like: a setting, as in Cubase.
- **Effects are the project's:** each track and each clip has its own, in the order you
  like, with switches and FX chain presets; you hear them as you turn them.
- **References are under the line** they belong to, to compare with what is recorded.
- **Edit on the tracks:** drag the edges, the fades and the pieces; select, cut, split;
  shorten every pause in one go; undo.
- **Export as a grid:** tick the channels, the master or any track, and the markers; each
  pair is a file. Or the whole project, or the selection. In any format, rate and bit
  depth, at the loudness in LUFS and the true peak you ask.
- **Nothing is lost:** a project is one folder with everything in it: recordings and sounds as
  they came, references, scripts, and a text file, `NAME.auri`, that a program can write too.
  Versions when you want one, backups by themselves, and a history to go back to.
- **For programs:** `auriscope ctl` drives the open window and answers in JSON;
  `auriscope-cli project` makes, checks and exports projects with no window.

![The Export panel: which tracks, which range, the format, the loudness, and the files it will make](docs/export.png)

See [docs/RECORD.md](docs/RECORD.md).

## 🎛️ Effects

The **Effects** tab holds a chain of effects — equaliser, pitch, a second voice, drive,
compressor, delay, reverb, an amp simulator for Neural Amp Modeler files, a cabinet simulator and more — with presets such as Orc, Guardian or Cave. The file
is never changed: switch the effects off to hear the original, or save a new WAV.
The equaliser is drawn as a curve: drag its points, turn the wheel over one to make it narrower,
double-click to add one. Presets are TOML files, and `auriscope-cli fx` uses the same ones on whole folders. See
[docs/EFFECTS.md](docs/EFFECTS.md).

<div align="center">
  <img src="docs/equaliser.png" width="698" alt="The Equaliser: a curve with four points, and the knobs of the chosen one" />
  <br /><br />
  <img src="docs/effects.png" width="498" alt="The list of effects, by kind, with a search" />
</div>

## 🗺️ Roadmap

What is left to do.

| | To do |
| :---: | :--- |
| 🧠 | **Large files.** The streaming fallback above the PCM cache cap is not implemented, so every file is decoded fully into RAM. |
| 🪟 | **Windows.** It is cross-compiled, and tried with Wine and in a virtual machine; it needs more hours on real computers, above all recording and instruments. It still wants file associations for audio files and a winget manifest. |
| 🍎 | **macOS.** A build for Apple silicon, and a signature, so that it opens without a warning. Instruments are not tried there yet. |
| 🎹 | **Notes.** A window to draw and move them. |
| 📦 | **Distribution.** The AUR package is written but not published. |
| 🔖 | **A/B markers.** Drop two marks and jump between them. |

---

## 🔨 Building from source

You need a stable Rust toolchain, and `rust-toolchain.toml` pins the exact version. Linux needs the headers of ALSA, xkbcommon and XCB. The Windows program is cross-compiled from Linux with MinGW, and the macOS one is built on a Mac: see `packaging/release`.

```bash
sudo pacman -S alsa-lib libxkbcommon libxkbcommon-x11 libxcb fontconfig wayland     # Arch
sudo apt install libasound2-dev libxkbcommon-x11-dev libxcb1-dev libfontconfig-dev libwayland-dev   # Debian / Ubuntu

cargo run --bin auriscope -- path/to/file.flac
```

Debug builds are usable, because `Cargo.toml` compiles dependencies at `opt-level = 3` while keeping your own code at debug settings. Use `--release` for benchmarking and for anything you intend to ship, and expect a few minutes, since that profile uses fat LTO with one codegen unit.

For an edit-and-look loop, [`dev.sh`](dev.sh) rebuilds on every save and opens the window again where it was — about 1.5 s for a UI change:

```bash
./dev.sh
./dev.sh path/to/file.wav    # or a project
```

Rust has no practical hot reload, so this restarts the process. A failed build leaves the running window alone, so you keep the last version that worked on screen while you fix the error. It uses `inotifywait` when `inotify-tools` is installed and otherwise polls, so it needs nothing installed; `cargo watch -x run` does the same job.

<details>
<summary><b>Running the newest <code>main</code>, dev build stamps and Arch packaging</b></summary>

```bash
curl -fsSL .../install.sh | bash -s -- --git    # clone main, build, install
./install.sh --source                           # build YOUR working tree instead
cd packaging/arch/auriscope-git && makepkg -si  # Arch equivalent, managed by pacman
```

`--git` clones into `~/.cache/auriscope-src`, reusing and resetting it on later runs, and always takes the newest commit. A development build says so, through the `git describe` stamp in `--version`:

```console
$ auriscope --version
0.1.1                              # a release
0.1.1 (dev v0.1.1-7-g1a2b3c4)      # seven commits past v0.1.1
```

Installing a release over a development build always goes ahead rather than reporting "already current". That is how you get back to a tested version.

</details>

---

## 🧪 Testing

No audio files are committed. The tests synthesise their own signals: a sine that must land in the expected FFT bin at the expected magnitude for every window function, min, max and RMS checked at every pyramid level, a WAV that round-trips through Symphonia sample-exact, an R128 reference tone that must measure −23.0 LUFS within tolerance, and a 44.1 to 48 kHz conversion with the tone frequency and peak level preserved. This forces the analysis code into a library crate the tests can call, which is also what keeps the UI thin.

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

<details>
<summary><b>Development tools: playback harness, driving the window, spectrogram benchmark</b></summary>

```bash
# Play through the real device for 3 s, seek to 1.5 s mid-play, and report
# playhead progress, tap throughput and underruns. No window.
cargo run -p auriscope --example play -- file.wav 3 1.5

# A window that a script can click and photograph, through gpui-kit's driver.
GPUI_KIT_DRIVER=socket:/tmp/auriscope.sock cargo run --bin auriscope --features auriscope-app/driver
```

```bash
# Time the whole-file STFT, the detail tiles and the viewport render at four
# zoom levels, with and without reassignment.
cargo run -p auriscope --release --example bench_spec -- file.wav 2048 4
AURISCOPE_THREADS=1 cargo run -p auriscope --release --example bench_spec -- file.wav
```

`AURISCOPE_THREADS` caps the worker threads used for tile analysis and rendering anywhere in the app. The harness also checks the parallel tile against the single-threaded one, cell for cell.

</details>

---

## 📦 Packaging

Everything a distribution needs is in the repo: the desktop entry and AppStream metainfo in `assets/`, the recipes under `packaging/`. They all build from a version tag. `./release.sh publish` makes it, together with the Linux, Windows and macOS archives, on your own computers. The full step-by-step is in [RELEASING.md](RELEASING.md).

<details>
<summary><b>Update check, Arch, Windows and macOS specifics</b></summary>

**Update check.** Builds with the `update-check` feature, on by default and present in the release archives, ask `api.github.com` for the latest release at startup, at most once a day, and show a small button in the title bar. Pressed, it downloads this system's archive from the release, checks its SHA-256, puts its `auriscope` and `auriscope-cli` in place of the ones beside the running program, and then offers to restart. `auriscope --update` does the same from a terminal. Builds of a checkout only open the release's page. Nothing about the machine is sent beyond ordinary HTTPS requests. Distribution packages leave it out (`--no-default-features`), since their package manager is the update channel.

**Arch.** `packaging/arch/auriscope/PKGBUILD` builds the tagged release. `packaging/arch/auriscope-git/PKGBUILD` builds `main` and needs no release and no AUR account. To publish: `updpkgsums`, `makepkg --printsrcinfo > .SRCINFO`, then push to `ssh://aur@aur.archlinux.org/auriscope.git`.

**Windows.** `release.sh` makes a zip. The icon is put in the program by `app/build.rs`; the shaders were compiled once with Microsoft's compiler and are in `packaging/windows-shaders`, one folder for each version of the toolkit.

**macOS.** `packaging/release/mac.sh` builds `Auriscope.app` on a Mac, makes its icon from `assets/icon.png`, and zips it.

</details>

---

## ⚖️ Licence

**GPL-3.0-or-later.** Anyone may use it. Anyone who changes it and distributes it must publish their changes under the same terms. See [LICENSE](LICENSE).

The bundled JetBrains Mono Nerd Font (`assets/fonts/`) is © The JetBrains Mono Project Authors under the SIL Open Font License 1.1 (`assets/fonts/OFL.txt`). The Nerd Fonts glyph patch is MIT. MP3 files are written by LAME (LGPL). The Amp Simulator plays models with [nam-rs](https://github.com/OpenSauce/nam-rs) (MIT), a port of [Neural Amp Modeler](https://www.neuralampmodeler.com/) (MIT, Steven Atkinson); the small model its tests use, `src/effects/amp/test/lstm.nam`, is one of NAM's own examples. The amps, pedals and cabinets that come with it, and the photographs of some, are their makers', under the GPL and Creative Commons licences listed in `assets/gear/CREDITS.md`. Inter is © The Inter Project Authors under the same licence (`assets/fonts/OFL-Inter.txt`).

### Open decisions

*   **PCM cache cap.** The 2 GB default and the streaming fallback are not implemented yet.
*   **Plugins as effects.** VST3 instruments are played, each in a process of its own. Whether effects are to be loaded too, and CLAP, is open.
*   **Formats beyond Symphonia's set.** Opus and WavPack would need extra crates.
