# Recording from a script

For whoever needs a person's voice: write the lines, open the window, and get back WAV
files that were already measured. It is made to be used by a program or a language model
as much as by a person: you write the script, they record, the report comes back to you.

```bash
auriscope record script.toml              # opens the window; prints the report when it closes
auriscope record script.toml --check      # no window: is the script right, what is left to do
auriscope record --mics                   # the microphones; choose one with --mic "part of its name"
```

Exit code: `0` everything recorded, `3` something is left, `1` it did not work. On a
desktop the command waits until the window closes, so run it in the background and read
the report when it ends.

## The script

```toml
title = "Voices for the game"
speaker = "Goblin"
language = "it"             # of the window: en or it. The lines are in any language
out = "recordings"          # from this file's folder
preset = "orc"              # optional: effects for every line, see EFFECTS.md

[[line]]
id = "GOBLIN/Fight"          # its file: GOBLIN/Fight_1.wav, GOBLIN/Fight_2.wav
text = "Get them!"
direction = "Furious: you are throwing it in somebody's face"
target_secs = 0.8
variants = 2                # how many different ones; without it, one: GOBLIN/Fight.wav

[[line]]
id = "GOBLIN/Die"
text = "Noooo… the sauce…"
direction = "Last breath, sad about dinner"
max_secs = 2.5
preset = ""                 # this one without effects
```

| Key of a line | |
| :--- | :--- |
| `id` | the file's name; letters, digits, `_ - .`, and `/` for folders |
| `text` | what is on the screen, big. For a sound: `*a long, tired growl*` |
| `direction` | the mood and the situation, one short sentence |
| `target_secs` | how long the voice should last. Within 35% is fine (`[checks] tolerance`) |
| `min_secs`, `max_secs` | exact limits, instead of the ones from the target |
| `variants` | how many different versions, each asked for on its own |
| `preset` | effects for this line instead of the script's; `""` for none |
| `retake` | ask for it again, and say why: see below |

`[checks]` may set `tolerance` (0.35), `min_peak_dbfs` (-24) and `min_voice_over_noise_db`
(20). `mic` at the top chooses a microphone by part of its name.

## The window

Space records and stops, **P** plays, **O** plays without the effects, Enter keeps the
take and goes on, **S** skips the line, the arrows move through the list. A take that is
distorted, cut at an end, too quiet, noisy, too short or too long says so at once; the
person may keep it all the same, unless nothing was heard. Closed half-way, it goes on
from there the next time.

## What comes back

In `out`:

- `ID.wav`: what was kept, trimmed to the voice, mono, 16 bit, without effects;
- `fx/ID.wav`: the same with its preset on. Change the preset and open the script again
  (`--check` is enough): these are made again, nobody has to repeat anything;
- `takes/`: every take, whole. Nothing is ever deleted;
- `session.json`: the report, also printed when the window closes.

```json
{ "complete": true, "microphone": "…", "sample_rate": 48000,
  "lines": [ { "id": "GOBLIN/Fight_1", "status": "kept", "file": "GOBLIN/Fight_1.wav",
               "processed": "fx/GOBLIN/Fight_1.wav", "kept_take": 0,
               "takes": [ { "file": "takes/…", "voice_secs": 0.81, "peak_dbfs": -6.2,
                            "noise_dbfs": -62.0, "clipped_samples": 0, "problems": [] } ] } ] }
```

`status` is `waiting`, `kept` or `skipped`.

## Working with a person

1. Write a **short** script: ten or fifteen lines at a time, grouped by mood, the loud and
   tiring ones last.
2. `--check` it, then say to the person what is about to open and what it will ask, and
   open it.
3. Read the report. Look at `problems` of the kept takes; for a closer look use
   `auriscope-cli analyze` and `render`. You can measure a recording, not judge the acting:
   ask the person whether they like it.
4. To have some done again, add `retake = "more angry, and closer to the microphone"` to
   those lines and open the same script. Only they are asked for, with the reason on the
   screen. The same reason asks once; write another to ask again.
