# The Studio: recording, editing and mixing

The Studio has tracks, each with its own effects, and **markers**: a marker is a stretch of
the timeline with the name of a file. Exporting makes those files, out of the tracks you
choose. A script, in Excel or CSV, brings the markers by itself: the person reads, listens
and says what they like; you, a person or a program, write the lines and get the files.

```bash
auriscope-cli script template LINES.xlsx   # a script to fill in (or LINES.csv)
auriscope-cli script check LINES.xlsx      # what is wrong in it, row by row, as JSON
auriscope record LINES.xlsx                # the Studio, for a person; prints the report when it closes
auriscope record LINES.xlsx --check        # no window: what is left to do
auriscope record "Orc voices.auri"         # go on with a project
auriscope record --mics                    # the microphones; choose one with --mic "part of its name"

auriscope-cli project new LINES.xlsx       # no window: makes the project, prints its file
auriscope-cli project new take.wav         # the same, to edit a sound
auriscope-cli project new FOLDER/NAME      # an empty one
auriscope-cli project check NAME.auri      # what is in it and what is wrong, as JSON
auriscope-cli project export NAME.auri lufs=-16   # makes the files
```

Exit code of `record`: `0` everything recorded, `3` something is left, `1` it did not work. On
a desktop the command waits until the window closes, so run it in the background and read
the report when it ends. In PowerShell add `| Out-String` to see what `auriscope` prints.

## The script

One row for each file. Take the template: its second sheet explains the columns. In your
own file only `File` and `Text` have to be there, in any order, and columns it does not know
are left alone, so notes for yourself can stay in it.

| Column | |
| :--- | :--- |
| `File` | the file's name; a `/` makes a folder: `ORC/Fight_1.wav`. Letters, digits, `_ - .`. Its ending chooses the format: `.wav` (also without an ending), `.mp3`, `.flac`, `.ogg` |
| `Text` | what is said, shown big. A sound goes between stars: `*a long, tired growl*` |
| `Direction` | how it is acted: the mood and the situation, one short sentence |
| `Reference` | an audio file to hear first; its path starts from the spreadsheet's folder |
| `Min seconds`, `Max seconds` | the length to stay within. Both empty: from the reference, if there is one |
| `Retake` | asks for a line already recorded to be done again, and says why |

`script check` answers with every line, its row and `about_secs`, how long the text takes to
say: use it to choose the two limits. With mistakes it exits with `1` and says the row.

**The spreadsheet says what there is to record, and nothing of how it sounds**: effects,
volumes and cuts are in the project. It is only read, never written. Its project is a folder
with the same name beside it, made the first time:

- each line is a marker, on the track named as its folder: `ORC/Fight_1.wav` is recorded on
  the track *ORC*. Move it to another track and it stays there;
- the references are clips on a track of their own, *Reference*, each where its line is. It
  is muted, so it is not in the mix nor in what is exported: unmute it to compare.

Save the spreadsheet while the Studio is open and the markers follow: a new row appears, a
changed text is to be done again, a removed row takes its marker away, unless something was
recorded for it. A save with a mistake in it is said in the window, and nothing changes.

## A project

```text
Orc voices/
  Orc voices.auri     tracks, effects, clips and how they are cut, markers
  audio/              the recordings as they came from the microphone, 24 bit; never changed
  export/             what was exported, unless another folder was asked for
```

Paths in the `.auri` file start from the folder. It is TOML, and **you can write it**: with
the window open too, which follows at once, and Undo goes back to how it was. A mistake is
said by name, by the window and by `project check`.

```toml
format = 2
sample_rate = 48000
script = "../Orc voices.xlsx"   # left out: no script
ripple = true                   # what gets longer moves what comes after

[master]                        # volume_db, pan, [[master.effect]]
volume_db = 0.0

[[preset]]                      # the project's own; see EFFECTS.md
name = "Big orc"
[[preset.effect]]
type = "pitch"
semitones = -5

[[track]]
name = "Orc"
colour = "#62d08c"
volume_db = -1.5                # -60 to 12
pan = 0.0                       # -1 left, 1 right
mute = false
solo = false
reference = false               # true: heard before a marker is recorded
preset = "Big orc"              # only where the effects came from: these count
[[track.effect]]
type = "pitch"
semitones = -5
[[track.effect]]
type = "reverb"
on = false                      # there, and not heard
wet = 0.12

[[clip]]                        # a sound on a track
name = "ORC/Die"
track = "Orc"
start = 12.5                    # seconds
take = 1                        # which of its recordings, from 1
[[clip.effect]]                 # of this clip alone, before the track's
type = "normalize"
[[clip.recording]]
file = "audio/ORC/Die.take1.wav"
[[clip.recording.piece]]        # no pieces: all of it
from = 0.84                     # this part of the recording, in seconds
to = 2.1
at = 0.84                       # where it goes
gain_db = 3.0
fade_in = 0.03
fade_out = 0.25

[[marker]]                      # a file, when it is exported
file = "ORC/Die.wav"
start = 12.5
end = 13.76
track = "Orc"                   # where it is recorded
status = "kept"                 # waiting, kept or skipped
```

Of a line of the script the marker also has `line` (its name there), `text`, `direction` and
the limits: they are copied from the spreadsheet, so change them there. `file` is yours:
rename it and the line is still the same line.

The master mixes everything as it plays, so effects that need a whole sound (normalize,
pitch, speed, stretch, drive, double, reverse) go on tracks and clips.

`[checks]` may set `min_peak_dbfs` (-24) and `min_voice_over_noise_db` (20).

## Exporting

**Export…** (Ctrl+E) opens a window with every choice; `ctl export` and `project export` take
the same ones as words, and the project remembers them.

| | |
| :--- | :--- |
| `markers`, `tracks`, `mix` | a file for each marker, for each track, or one of them all |
| `tracks=A,B` | the tracks that are in it; `tracks=all`: those that are not muted |
| `markers=A,B` | only these; `markers=all` |
| `kept=on` | of the script's lines, only the kept ones; `off`: all that are recorded |
| `format=`, `bits=`, `quality=` | `wav`, `mp3`, `flac`, `ogg`, or `name`: as each marker's name says; `16`, `24`, `32f`; `best`, `good`, `small` |
| `rate=`, `channels=` | in Hz, or `project`; `same`, `mono`, `stereo` |
| `effects=`, `faders=`, `master=`, `tail=` | `on` or `off`: the effects; volume and pan; the master; what echoes after the end |
| `lufs=-16`, `peak=-1` | brings each file to a loudness, with no true peak over the second. `peak` alone: brings the loudest peak there. `off` |
| `range=1.5-12` | a stretch, of tracks and mix; `range=all` |
| `folder=`, `name=` | where; and the name of the mix, which also comes before each track's |

Every file comes back with its length, loudness and true peak, and a note when it is not as
asked: too short to have a loudness, or held lower by its peaks.

## The window

On the left the effects of the track, of the clip or of the master, each with its switch;
drag one to another place, press it to open it under the tracks. In the middle the markers,
and under them the tracks. On the right the list of the markers: a green dot is done, a
yellow one is to look at, an empty one is to record.

**R** plays the reference, if there is one, then records; **R** again stops. While you speak
the green part of the track is where to end. The voice is then found and cut out of the
silence around it, and the marker takes its length. **Enter** keeps it and goes to the next
line. A recording with no marker chosen goes at the playhead, on the chosen track, and gets
a marker of its own; in a project without a script the other tracks are heard meanwhile,
and what is recorded lands where it was said.

| Key | |
| :--- | :--- |
| **R** | record, and stop (Space stops too) |
| **Enter**, **N** | keep and next; skip |
| **Space** | play from the playhead, or the selection; stop. **Shift+Space**: the clip |
| **O**, **P**, **L** | the clip without effects; the reference; over and over |
| **↑ ↓** | the marker before, after |
| **1 2 3** | the tools: move, select, split. **S** splits at the playhead |
| **M** | a marker around the selection, or the clip. **Shift+M**: mutes the track |
| **Del**, **Shift+Del** | take out the selection, or the clip; leave silence there |
| **Ctrl+D**, **Ctrl+E**, **Ctrl+S** | duplicate the clip; export; save now |
| **F**, **+ −**, wheel | everything; zoom. Shift and the wheel: along. Ctrl and the wheel: up and down the tracks |
| **Ctrl+Z**, **Ctrl+Shift+Z** | undo, redo |

A marker is moved by its body, with what is under it, and made longer or shorter by its
edges; press it twice to change its name. A marker as long as its recording stays so when
the recording is cut. On the chosen clip the white edges are the start and the end, the
yellow dots its fades. What is cut away can always be pulled back. **Remove pauses** shortens
every pause; **Reset the cut** goes back to the automatic one. Sounds are dropped onto a track,
or brought with **Import**. The microphone is chosen at the top, with its input and a test.

A take that is distorted, cut at an end, too quiet, noisy, too short or too long says so at
once; it may be kept all the same. Everything is saved as it is done.

## Driving it from outside

`auriscope ctl` gives the open window any of these as a command, and answers with its state
as JSON:

```bash
auriscope ctl open LINES.xlsx
auriscope ctl track ORC
auriscope ctl preset orc                 # on the chosen track; `rack clip` for the clip
auriscope ctl knob 1 semitones -4
auriscope ctl marker ORC/Die
auriscope ctl record                     # again to stop
auriscope ctl keep
auriscope ctl rename_marker ORC/Death.ogg
auriscope ctl export tracks=ORC markers=all lufs=-16
```

`auriscope ctl --help` has all of them. On Windows write `auriscope-cli ctl`, which can answer
in a terminal.

## The report

Printed when the window closes, and by `project check`:

```json
{ "project": "…/Orc voices.auri", "script": "…/Orc voices.xlsx", "complete": true,
  "markers": [ { "file": "ORC/Fight_1.wav", "track": "ORC", "line": "ORC/Fight_1.wav",
                 "text": "Get them!", "status": "kept", "span": [0.0, 0.93],
                 "clip": "ORC/Fight_1" } ],
  "clips": [ { "name": "ORC/Fight_1", "track": "ORC", "takes": 2, "take": 2,
               "span": [0.0, 0.93] } ] }
```

`ctl state` also has how each recording is: `voice_secs` and `problems`.

## Working with a person

1. `auriscope-cli script template`, then write **few** lines: ten or fifteen at a time,
   grouped by mood, the loud and tiring ones last.
2. `auriscope-cli script check` it, then say to the person what is about to open and what it
   will ask, and open it. The effects of each track can be there already: `project new`, then
   write them in the `.auri`.
3. Read the report, then `project export` it, and look at the files with `auriscope-cli analyze`
   and `render`. You can measure a recording, not judge the acting: ask the person whether
   they like it.
4. To have some done again, write in their `Retake` column "more angry, and closer to the
   microphone" and open it again. The reason is on the screen. The same reason asks once;
   write another to ask again.
