# Recording and editing

The Studio is one track with a marker for every file. A script, in Excel or CSV, leads the
session: the person reads, listens and says what they like; you, a person or a program,
write the lines and get back WAV files already cut, measured and named.

```bash
auriscope-cli script template LINES.xlsx   # a script to fill in (or LINES.csv)
auriscope-cli script check LINES.xlsx      # what is wrong in it, row by row, as JSON
auriscope record LINES.xlsx                # the Studio, for a person; prints the report when it closes
auriscope record LINES.xlsx --check        # no window: what is left to do
auriscope record "Orc voices.auri"         # go on with a project
auriscope record take.wav                  # edit a sound, in a new project
auriscope record --new "Orc voices" --in FOLDER LINES.xlsx   # no window: makes the project, prints its file
auriscope record --mics                    # the microphones; choose one with --mic "part of its name"
```

Exit code: `0` everything recorded, `3` something is left, `1` it did not work. On a
desktop the command waits until the window closes, so run it in the background and read
the report when it ends. In PowerShell add `| Out-String` to see what `auriscope` prints.

## The script

One row for each file. Take the template: its second sheet explains the columns and lists
the effects. In your own file only `File` and `Text` have to be there, in any order, and
columns it does not know are left alone, so notes for yourself can stay in it.

| Column | |
| :--- | :--- |
| `File` | the file's name; a `/` makes a folder: `ORC/Fight_1.wav`. Letters, digits, `_ - .`. Its ending chooses the format: `.wav` (16 bit; also without an ending), `.mp3`, `.flac`, `.ogg` |
| `Text` | what is said, shown big. A sound goes between stars: `*a long, tired growl*` |
| `Direction` | how it is acted: the mood and the situation, one short sentence |
| `Reference` | an audio file to hear first; its path starts from the spreadsheet's folder |
| `Min seconds`, `Max seconds` | the length to stay within. Both empty: from the reference, if there is one |
| `Effect` | the effect on the finished file, by name: see [EFFECTS.md](EFFECTS.md) |
| `Retake` | asks for a line already recorded to be done again, and says why |

`script check` answers with every line, its row and `about_secs`, how long the text takes to
say: use it to choose the two limits. With mistakes it exits with `1` and says the row.

**The spreadsheet is the source of truth.** It is only read, never written. Its project is a
folder with the same name beside it, made the first time. Save the spreadsheet while the
Studio is open and the list follows: a new row appears, a changed text is to be done again, a
removed row leaves the list and its recordings stay in `audio/`. A save with a mistake in it
is said in the window, and the list stays as it was.

## A project

```text
Orc voices/
  Orc voices.auri     the lines, and under them the takes and how each was edited
  audio/              the recordings as they came from the microphone, 24 bit; never changed
  export/             the finished files: edits and effects on them, in the format of their names
  effects/            the presets it uses that are not Auriscope's own, if any
```

Everything is in the folder, and every path in the `.auri` file is from the folder: copy it
to another place or another computer and it opens. `export/` can be deleted: it is made again
when the project is opened.

The `.auri` file is TOML. **The upper part is yours**: title, settings and `[[line]]`, with
your comments; Auriscope leaves it as it is, even if you change it while the window is open
(what you add is seen at the next opening). In the project of a spreadsheet the lines are in
`script.csv` instead, a copy of the last one that was right: change the spreadsheet. **Under the marked line Auriscope writes**: one
`[[recording]]` for each line that has something.

```toml
title = "Orc voices"
speaker = "Orc"
preset = "orc"              # optional: effects for every line, see EFFECTS.md

[[line]]
id = "ORC/Fight"            # its file: export/ORC/Fight_1.wav, Fight_2.wav
text = "Get them!"
direction = "Furious: you are throwing it in somebody's face"
target_secs = 0.8
variants = 2                # how many different ones; without it, one: ORC/Fight.wav

[[line]]
id = "ORC/Die"
text = "Noooo… the sauce…"
direction = "Last breath, sad about dinner"
max_secs = 2.5
preset = ""                 # this one without effects

# ---- From here on Auriscope writes. Add lines above. ----

[[recording]]
id = "ORC/Die"
text = "Noooo… the sauce…"
status = "kept"             # waiting, kept or skipped
kept_take = 0
file = "export/ORC/Die.wav"

[[recording.take]]
file = "audio/ORC/Die.take1.wav"

[[recording.take.piece]]    # no pieces: cut around the voice, by itself
from = 0.84                 # this part of the recording, in seconds
to = 2.1
at = 0.84                   # where it goes
gain_db = 3.0
fade_in = 0.03
fade_out = 0.25
```

You can write pieces too, with the window closed: they are made to fit, and the finished
file follows at the next opening (remove it from `export/`, then `--check`).

| Key of a line | |
| :--- | :--- |
| `id` | the file's name, with `.mp3`, `.flac` or `.ogg` at the end for one of those; letters, digits, `_ - .`, and `/` for folders |
| `text` | what is on the screen, big. For a sound: `*a long, tired growl*` |
| `direction` | the mood and the situation, one short sentence |
| `target_secs` | how long the voice should last. Within 35% is fine (`[checks] tolerance`) |
| `min_secs`, `max_secs` | exact limits, instead of the ones from the target |
| `variants` | how many different versions, each asked for on its own |
| `preset` | effects for this line instead of the project's; `""` for none |
| `retake` | ask for it again, and say why: see below |

`[checks]` may set `tolerance` (0.35), `min_peak_dbfs` (-24) and `min_voice_over_noise_db`
(20). `mic` at the top chooses a microphone by part of its name.

## The window

On the left the script: a green dot is done, a yellow one is to look at, an empty one is to
record. On top the line to say, its limits, its effect and its reference. In the middle the
track, with a marker for each line that has something.

**R** plays the reference, if there is one, then records; **R** again stops. While you speak
the green part of the track is where to end. The voice is then found and cut out of the
silence around it, put in its marker, and the marker takes its length. **Enter** keeps it and
goes to the next line.

| Key | |
| :--- | :--- |
| **R** | record, and stop (Space stops too) |
| **Enter**, **N** | keep and next; skip |
| **Space** | play the marker, or the selection; stop. **Shift+Space**: everything from here |
| **O**, **P**, **L** | play without the effects; the reference; over and over |
| **↑ ↓** | the line before, after |
| **1 2 3** | the tools: move, select, split |
| **Del**, **Shift+Del** | take out the selection; leave silence there |
| **M** | a marker at the playhead, in a project without a script |
| **F**, **+ −**, wheel | everything; zoom. Shift and the wheel: along |
| **Ctrl+Z**, **Ctrl+Shift+Z** | undo, redo |

On the chosen marker the white edges are the start and the end of a piece, the yellow dots its
fades; the body moves. What is cut away can always be pulled back. **Remove pauses**
shortens every pause; **Reset the cut** goes back to the automatic one. The microphone is
chosen at the top, with its input and a test: three seconds, then you hear them.

A take that is distorted, cut at an end, too quiet, noisy, too short or too long says so at
once; it may be kept all the same. Edits are saved as they are made, and the finished file is
made again when you leave the line. **Export markers** makes
them all in `export/` and shows the folder.

**Without a script**: *New recording*, or open a sound. **M** cuts it into markers, each
becomes a file; their names and effects are chosen above the track. A name that ends in `.mp3`,
`.flac` or `.ogg` is written in that format.

## Driving it from outside

`auriscope ctl` gives the open window any of these as a command, and answers with
its state as JSON: `ctl open LINES.xlsx`, `ctl line ORC/Die`, `ctl record`, `ctl keep`,
`ctl pauses`, `ctl undo`, `ctl export`. `auriscope ctl --help` has all of them. On
Windows write `auriscope-cli ctl`, which can answer in a terminal.

## A TOML script

`auriscope record script.toml` records into the script's own folder. It has the keys of a line
above, plus `out` (the folder, `recordings` if left out). In it:

- `ID.wav`: what was kept, edited, 16 bit, without effects; `fx/ID.wav`: the same with them;
- `takes/`: every take, whole. Nothing is ever deleted;
- `session.json`: the report, which also remembers the edits.

When every line is done the window closes by itself, and does not open again until a line
asks for something.

## The report

Printed when the window closes:

```json
{ "complete": true, "sample_rate": 48000,
  "lines": [ { "id": "ORC/Fight_1", "status": "kept", "file": "export/ORC/Fight_1.wav",
               "kept_take": 0,
               "takes": [ { "file": "audio/…", "voice_secs": 0.81, "peak_dbfs": -6.2,
                            "noise_dbfs": -62.0, "clipped_samples": 0, "problems": [] } ] } ] }
```

## Working with a person

1. `auriscope-cli script template`, then write **few** lines: ten or fifteen at a time,
   grouped by mood, the loud and tiring ones last.
2. `auriscope-cli script check` it, then say to the person what is about to open and what it will ask, and
   open it.
3. Read the report. Look at `problems` of the kept takes; for a closer look use
   `auriscope-cli analyze` and `render`. You can measure a recording, not judge the acting:
   ask the person whether they like it.
4. To have some done again, write in their `Retake` column "more angry, and closer to the
   microphone" (`retake = "…"` in TOML) and open it again. The reason is on the screen. The same reason asks once;
   write another to ask again.
