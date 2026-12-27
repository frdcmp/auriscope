# Recording and editing

For whoever needs a person's voice: write the lines, open the window, and get back WAV
files that were already measured and cut. It is made to be used by a program or a language
model as much as by a person: you write the lines, they record, the report comes back to you.

```bash
auriscope record                        # the window: make a project, or open one
auriscope record "Orc voices.auri"      # open a project; prints the report when it closes
auriscope record take.wav               # edit a sound, in a new project
auriscope record --new "Orc voices" --in FOLDER script.toml   # no window: makes the project, prints its file
auriscope record "Orc voices.auri" --check                    # no window: what is left to do
auriscope record --mics                 # the microphones; choose one with --mic "part of its name"
```

Exit code: `0` everything recorded, `3` something is left, `1` it did not work. On a
desktop the command waits until the window closes, so run it in the background and read
the report when it ends.

## A project

```text
Orc voices/
  Orc voices.auri     the lines, and under them the takes and how each was edited
  audio/              the recordings as they came from the microphone, 24 bit; never changed
  export/             the finished files, 16 bit: edits and effects on them
  effects/            the presets it uses that are not Auriscope's own, if any
```

Everything is in the folder, and every path in the `.auri` file is from the folder: copy it
to another place or another computer and it opens. `export/` can be deleted: it is made again
when the project is opened.

The `.auri` file is TOML. **The upper part is yours**: title, settings and `[[line]]`, with
your comments; Auriscope leaves it as it is, even if you change it while the window is open
(what you add is seen at the next opening). **Under the marked line Auriscope writes**: one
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
| `id` | the file's name; letters, digits, `_ - .`, and `/` for folders |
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

| Key | |
| :--- | :--- |
| **R** | record, and stop (Space stops too) |
| **Space** | play from the playhead, or the selection; stop. **O**: without the effects. **L**: over and over |
| **Enter** | keep the take and go on to the next line. **N**: skip the line. **↑ ↓**: move through the lines |
| **1 2 3** | the tools: move, select, split |
| **Del** | take out the selection or the piece. **M**: leave silence there. **T**: keep only the selection |
| **S** | split at the playhead. **U**: join with the next piece |
| wheel, **+ −**, **F** | zoom; everything. Alt and the wheel: taller. Shift and the wheel: along |
| **Ctrl+Z**, **Ctrl+Shift+Z** | undo, redo |

On the chosen piece: the white edges are the start and the end, the yellow triangles the
fades, the label in the middle the volume (up and down). A double click on a triangle or on
the label sets it back to zero. What is cut away stays in sight, faint, and can be pulled
back. **Remove pauses** shortens every pause to about a tenth of a second. **Auto trim** goes
back to the cut around the voice, **Whole take** to all of the recording.

The microphone's button has the list, the channel and a test: three seconds, then you hear
them. The button beside it has the voices: the effects on this line. A take that is
distorted, cut at an end, too quiet, noisy, too short or too long says so at once; it may be
kept all the same.

Edits are saved as they are made. A kept line's finished file is made again when you leave
the line.

## A script without a project

`auriscope record script.toml` records into the script's own folder, the way it did before
projects. The same keys, plus `out` (the folder, `recordings` if left out). In it:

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

1. Write **few** lines: ten or fifteen at a time, grouped by mood, the loud and tiring ones
   last. Put them in a script and `--new` a project from it, or write a `.auri` file in a
   folder of its own.
2. `--check` it, then say to the person what is about to open and what it will ask, and
   open it.
3. Read the report. Look at `problems` of the kept takes; for a closer look use
   `auriscope-cli analyze` and `render`. You can measure a recording, not judge the acting:
   ask the person whether they like it.
4. To have some done again, add `retake = "more angry, and closer to the microphone"` to
   those lines and open it again. The reason is on the screen. The same reason asks once;
   write another to ask again.
