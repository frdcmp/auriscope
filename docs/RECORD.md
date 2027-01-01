# The Studio: recording, editing and mixing

The Studio is a multitrack editor: audio tracks, of one channel or two, each with its own
effects and its own **markers**. A marker is a stretch of a track with the name of a file: a
block to record in, and what an export makes a file of. Everything in it can be done by a
person and, at the same time, by a program: an agent sets the session up, plays, records, puts
effects and exports in the window the person is looking at.

A script, in Excel or CSV, makes a session by itself: a track for each folder, that is for
each character, and on it a marker for each line, with its reference under it. **How** the
lines are recorded, in what order, what is done again, is not Auriscope's business: it is the
person's, or the agent's that leads them.

```bash
auriscope LINES.xlsx                       # the Studio, on a script
auriscope "Orc voices.auri"                # on a project
auriscope ctl ...                          # drives the open window; see below

auriscope-cli script template LINES.xlsx   # a script to fill in (or LINES.csv)
auriscope-cli script check LINES.xlsx      # what is wrong in it, row by row, as JSON
auriscope-cli project new LINES.xlsx       # no window: makes the project, prints its file
auriscope-cli project new take.wav         # the same, to edit a sound
auriscope-cli project new FOLDER/NAME      # an empty one; `rate=44100` after any of them
auriscope-cli project check NAME.auri      # what is in it and what is wrong, as JSON
auriscope-cli project export NAME.auri lufs=-16   # makes the files
auriscope-cli mics                         # the microphones
```

## The script

One row for each file. Take the template: its second sheet explains the columns. In your
own file only `File` and `Text` have to be there, in any order, and columns it does not know
are left alone, so notes for yourself can stay in it.

| Column | |
| :--- | :--- |
| `File` | the file's name; a `/` makes a folder: `ORC/Fight_1.wav`. Letters, digits, `_ - .`. Its ending chooses the format: `.wav` (also without an ending), `.mp3`, `.flac`, `.ogg` |
| `Text` | what is said. A sound goes between stars: `*a long, tired growl*` |
| `Direction` | how it is acted: the mood and the situation, one short sentence |
| `Reference` | an audio file to imitate: a whole path, or one from the spreadsheet's folder. It is copied into the project, and many lines can have the same |
| `Min seconds`, `Max seconds` | how long it should be: a note for whoever records |
| `Track` | where it is recorded, when it is not the track named as the folder |

`script check` answers with every line, its row and `about_secs`, how long the text takes to
say: use it to choose the two limits. With mistakes it exits with `1` and says the row.

The first time, it makes a project: a folder with the same name beside it. Opened again, it
opens that project.

- each line is a marker, on the track named as its folder: `ORC/Fight_1.wav` is recorded on
  the track *ORC*. Move it to another track and it stays there. Each track starts from the
  left by itself, so the lines of two characters are at the same time: solo one to hear it alone;
- a reference goes with its line. It is copied into the project, once however many lines have
  it. It is seen under the clips of the track, where the line is,
  and pressing its name, or **Shift+R**, plays it (`ctl play_clip Reference/ORC/Fight_1`). It is never in the mix. **REF**,
  by the track's M, S and FX, folds it away (`ctl show_references off`).

**The name of a marker is its own on its track**: *IT* and *FR* can both have a `Halt.wav`. A
command, or `markers=` of an export, tells them apart as `IT/Halt.wav` and `FR/Halt.wav`, and when
two files of an export would have the same name each goes in the folder of its track.

**Then the project has the lines, and the spreadsheet is no longer needed**: its copy is in the
project, and saving the first one again changes nothing. A line is changed in the script's
window, by pressing its text, its direction or its seconds, or from outside:

```bash
auriscope ctl marker ORC/Fight_1
auriscope ctl line text "Get them all!"
auriscope ctl line direction "Furious"
auriscope ctl line seconds 0.5-2
```

**A script comes in again**, or another one, with *Import* in that window, or `ctl import
LINES.xlsx`. Its lines are found by their file's name: new ones are added after what is on their
track, changed ones are changed, and those it does not have stay. Recordings stay as they are.
When it would change lines that are there, the window shows which and asks first; from outside
they are in `incoming` of the state, and `ctl take_lines yes` or `no` answers.

**A script goes out** with *Export*, or `ctl export_script [FILE]`, `.xlsx` or `.csv`: the lines
as they are now, with their track, where they start, how long what was recorded is, and
whether it was. Somebody can work on it, and it can come in again.

## A project

```text
Orc voices/
  Orc voices.auri         tracks, effects, clips and how they are cut, markers, lines
  Orc voices v01.auri     a version somebody kept
  backups/                how it was, kept by itself
  data/
    raw/                  recordings, 24 bit, notes, and sounds that were brought in; never changed
      references/         what the lines are to sound like
    imported/scripts/     the spreadsheets that came in
    imported/effects/     what effects work with: models of amps, cabinets
    extracted/audio/      what was exported, unless another folder was asked for
    extracted/scripts/    the scripts that were exported
```

**Everything is copied in**, so the folder is the whole project: move it, rename it, send it to
somebody, and it opens. A project that names a file outside of its folder is refused.

**Versions.** *History*, at the top, has how the project was. *Save version* (Ctrl+Alt+S, `ctl
save_version NOTE`) keeps it as it is now, for good, as `v01`, `v02`… with a note if you like.
Backups are made by themselves: when it is opened, every ten minutes while it changes, and
before the lines of a script come in, a track is removed or it goes back. The last 20 stay, and
then one for each day there is one, for 30 days. *Go back to it* (`ctl go_back NAME`, a name in
`history` of the state) keeps how it is now first, and Undo works too. They are small: the
recordings are never changed, so a copy of the `.auri` is enough. Opening one of these files
goes back to it.

**The sample rate** is the project's: 48 kHz, or the one chosen beside *New project*; a project
made from a sound has the sound's. Change it at any time, in the settings under **Audio** or with `ctl
sample_rate 44100`. Nothing in `data/raw/` is converted: every file stays at the rate it was made
at (a recording, at the microphone's) and is brought to the project's in memory, always from
the original. A clip whose own rate is another says which: `44.1k`.

Paths in the `.auri` file start from the folder. It is TOML, and **you can write it**: with
the window open too, which follows at once, and Undo goes back to how it was. A mistake is
said by name, by the window and by `project check`.

```toml
format = 5
sample_rate = 48000
scripts = ["data/imported/scripts/Orc voices.xlsx"]   # that came in
ripple = true                   # what gets longer moves what comes after

# master_at = 1               # how many tracks are over the master in the list; left out: all

[tempo]                         # left out: 120, 4/4, no grid
bpm = 100.0                     # quarter notes in a minute, 20 to 400
signature = "4/4"
ruler = "bars"                  # or "time"
grid = "1/4"                    # bar, 1/2, 1/4, 1/8, 1/8T, 1/16, 1/16T, 1/32; left out: none

[master]                        # volume_db, pan, mute, solo, [[master.effect]]
stereo = true                   # what comes out; false: left and right together
volume_db = 0.0

[[track]]
name = "Orc"
colour = "#62d08c"
stereo = false                  # one channel; true: two
input = 2                       # it records this one; stereo: the pair it is in; left out: the default
group = false                   # true: other tracks go through it, and nothing is on it
output = "Voices"               # the group it goes to; left out: the master
volume_db = -1.5                # -60 to 12
pan = 0.0                       # -1 left, 1 right
mute = false
solo = false
[track.instrument]              # what plays the notes on it
plugin = "/home/me/Music/plugins/sfizz.vst3"
on = true                       # left out: it plays
state = "data/imported/instruments/Bass.vstpreset"  # how it is set; left out: as it begins
preset = "Bass/Fingers"         # what it was set by last
[[track.effect]]
type = "pitch"
semitones = -5
[[track.effect]]
type = "reverb"
on = false                      # there, and not heard
wet = 0.12

[[clip]]                        # a sound on a track
name = "Orc_0001"
track = "Orc"
start = 12.5                    # seconds
take = 1                        # which of its recordings, from 1
[[clip.effect]]                 # of this clip alone, before the track's
type = "normalize"
[[clip.recording]]
file = "data/raw/Orc_0001.wav"  # or a .mid: its first part that has notes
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
```

Of a line of a script the marker also has `line` (its name there), `text`, `direction`,
`min_secs`, `max_secs` and `reference`. Rename the `file` and it is still the same line.

The master mixes everything as it plays, so effects that need a whole sound (normalize,
pitch, speed, stretch, drive, double, reverse) go on audio tracks and clips. The same is true of groups.

The **Amp Simulator** and the **Cabinet Simulator** work with files: `ctl effect_file 1 model
amp.nam` on the amp, `ctl effect_file 2 cabinet cab.wav` on the cabinet after it, `none` for
neither. They are copied into the project. What is between the two is in the amp's effects
loop. See [EFFECTS.md](EFFECTS.md).

## Exporting

**Export…** (Ctrl+E) opens a window with every choice; `ctl export` and `project export` take
the same ones as words, and the project remembers them.

It is a grid. On one side the channels: the **Master**, which is the full mix, as it plays,
and each track by itself, muted or not. On the other the markers. Every channel that is ticked
with every marker that is ticked is a file, where there is something to hear. A marker is of its
track: its file has what is on that track, and not what the others have at the same time, but
for tracks that go `together`; beside each
marker is how many. Instead of the markers it can be the whole project, or the
selection. As it comes, it is the Master with every marker: the files of the script, with their
names.

| | |
| :--- | :--- |
| `tracks=Master,A,B` | the channels, each with its own files: a track by itself, a group with all that goes to it; `tracks=all`: every track that is not muted, without the groups |
| `together=on` | the tracks mixed in one file, through the master, and not one each |
| `markers=A,B` | only these; `markers=all` |
| `range=` | `markers`; `project`, from the start to the last sound; `1.5-12`, these seconds |
| `folder=`, `name=` | where; and the name of each file, with `{marker}`, `{track}` and `{project}` in it. Left out, `{marker}`; with the master and tracks as well, `{track}/{marker}` |
| `format=`, `bits=`, `quality=` | `wav`, `mp3`, `flac`, `ogg`, or `name`: as each marker's name says; `16`, `24`, `32f`; `best`, `good`, `small` |
| `rate=`, `channels=` | in Hz, or `project`; `same` (*Automatic*: mono when left and right are the same, else stereo), `mono`, `stereo` |
| `effects=`, `faders=`, `master=`, `tail=` | `on` or `off`: the effects; volume and pan; the master, which a track by itself never has; what echoes after the end |
| `lufs=-16`, `peak=-1` | brings each file to a loudness, with no true peak over the second. `peak` alone: brings the loudest peak there. `off` |

Every file comes back with its length, loudness and true peak, and a note when it is not as
asked: too short to have a loudness, or held lower by its peaks.

## The window

It fits in half of a screen. Under 1100 pixels wide the column at the left, the **Inspector**, closes and the
buttons have no names, only icons; the first button over the tracks opens and closes it, at any width (`ctl inspector on|off`).

On the left the effects of the track, of the clip, or of the master when it is chosen, each with its switch;
drag one to another place, press it to open its window. *Add an effect* opens the list of them: write
part of a name or of what it does, or press a group; the arrows and Enter take one, Esc closes it. Each is a window of its own: put it
anywhere, on another screen too, and open as many as you want. It stays for its track, clip or
master, whatever is chosen in the Studio.

In the middle the tracks. Drag the lower edge of one, by its name, to make it taller or lower;
with Ctrl all of them go with it, and twice on it brings it back. The **+** over them adds one:

- **mono**, one ring by its name: it records one input, and what it plays is one channel, also
  of a stereo file. It is so when it is added;
- **stereo**, two rings: it records two inputs, left and right, and its clips keep both.

Which ones is its **Input**, at the left when the track is chosen (`ctl input 2`): *Input 2* of a
mono track, *Inputs 1 + 2* of a stereo one. *Default* is what the settings say under **Audio**: at
first *Automatic*, the louder of the inputs, and of a stereo track 1 and 2.

The loudspeaker on the track (`ctl monitor on`) is its monitor: what comes in at its input is heard
at once, through the track's effects, its fader, the groups it goes to and the master. A guitar
is played through its Amp Simulator, a voice heard with its effects. What is recorded is still
the sound as it came in. One track at a time; not switched while it records. While it is on,
the system is asked for less sound at once, so that it is heard about a hundredth of a second
later and not a tenth; with loudspeakers and a microphone in one room it howls, as it would
anywhere.

Press the rings to change it at any time (`ctl track_channels stereo`): no recording is
touched. A sound dropped on an empty track makes it what the sound is.

Among the tracks, at first the last, is the **Master**, where all of them go: press it for its
effects, its fader and its pan. It is a group like the others, of everything: **M** silences all of it, and
**S** lets all of it be heard, whatever else is alone (`ctl mute_track on master`, `ctl solo on master`). How loud it is, and its highest peak, are by its fader. It has rings too: two at
first, and with one (`ctl track_channels mono master`) left and right are put together after everything
else, and so are the files exported through it. The tracks stay as they are: a mono voice with
a stereo reverb on it is stereo until there.

Drag a clip to another track; one in several pieces goes with all of them. Drag a track or a
group, or the Master, by its name up or down the list (`ctl move_track N`). The **right button**
of the mouse opens a menu for what is under it: a track, a clip, a marker, an effect among the
inserts, an empty part of a track, or the place under the tracks, where tracks are added.

A **group** (the **+**, *Group track*; `ctl add_group NAME`) is a track for other tracks to go
through, as in Cubase: it has their effects, fader, pan, mute and solo in one place, and no clips.
Every track goes to the Master, that is the last group, until *Output*, under its name at the left,
says another (`ctl output GROUP|master [TRACK]`); *New group* there makes one and puts the track in it. A
group can go to another group. Solo one and all that goes to it is heard; remove it and
its tracks go to its own output instead. Effects that need a whole sound can't be on it, as on the Master.

On top of each track are its markers, with the name and the text. What is not recorded yet has
a dashed block under it: press it, and **R** records it. Drag a marker to another track and
what is under it goes along (`ctl move_marker TRACK`). Markers over the same seconds are
one above the other, the chosen one next to the clips.

![The Script Recorder, counting down](script-recorder.png)

**Script Recorder**, at the top, opens a window with the script (`ctl script_panel on`): the line to say
is large, with how to say it, and a green tick is on those that are recorded. Press the button, or
**Space**, once, and it goes by itself: the reference, 3-2-1 with beeps, the recording, which ends when
the voice does, and then the next line that has none. The button says what goes on: **REF**, the
count, or a square while it records. **Space** ends a take early and goes on; **Escape** stops, and keeps
what was said (`ctl script_record on|off`).

Press any line to go to it. Recording one again adds a take, and the one before is kept. What comes
before and after the voice is cut from the clip and stays in the file. Press the text or the
direction to write it. Press a name at the top to have only the lines of that track
(`ctl script_of TRACK`, `ctl script_of all`).

Without a script the window has what to start with: **Import a script…**, **Save a script template…**, or
**Write a line**, which makes a marker after all there is on the chosen track and takes its text. A line that
has no text shows the name of its file.

The gear has its settings (`ctl script_option`): **Play the reference first**, **Countdown**, **Beep**, **Stop
recording** on silence or on key, and **Then**, on to the next line or wait.

**R** records, and **R** again stops: where the chosen marker is, on its track; with none, at the
playhead on the tracks that are **armed**, and each gets a marker of its own. The red dot on a track
arms it (`ctl arm on`), and the track a project begins with is armed. Several at once are each
recorded from their own input, at the same time; with none, nothing is recorded. What comes is put on the
track as it is, in a file with the name of the track and a number that was never used:
`data/raw/Guard_0032.wav`. The marker takes its length, and with **Ripple** what comes after makes room.
Recorded again, the takes stay one beside the other, to choose from. Without a script the
other tracks are heard meanwhile, and what is recorded lands where it was said.

**Tempo.** At the bottom are the metronome (**C**, `ctl metronome on|off`), the BPM of the project (press it and
write it, `ctl bpm 100`) and its time signature (`ctl signature 6/8`). The metronome is heard while
playing and recording, and is never in an export. It counts one bar in before a recording; how many
is in the settings (`ctl count_in 2`).

The switch over the tracks, beside the ruler, says what the ruler shows: **Time**, down to the
milliseconds when you zoom in, or **Bars** (`ctl ruler time|bars`).

The menu beside the magnet is the **grid** (`ctl grid 1/4`, `ctl grid off`). With one, and
**Snap** on (**J**), what is moved, cut, selected or clicked goes to the nearest line, and ← → go from line
to line. To make a loop, select some bars, **Ctrl+C**, and **Ctrl+V** as many times as you want: each one
begins where the last ends, in time, with the silence there was in the selection. **Ctrl+D** does it with a whole clip, that
counts as long as the beats it fills. Another BPM moves the lines and not the clips, and does not
stretch them.

**Notes.** A clip can have notes instead of a sound, and the **Instrument** of its track plays them: a VST3
plugin, chosen at the left. Drop a `.mid` on a track or **Import** it: its first part goes there, each of the
others on a new track. The clips are cut, copied, looped and mixed like all others, go with the BPM, and are
exported as they are heard. With no instrument they are silent.

The list of instruments is as that of the effects: write a part of a name, or choose a group. Plugins are
looked for in `plugins/` in the music folder, or in another one (settings, *Playback and recording*), and
where the system has them, as `~/.vst3`. A new one is there the next time the list opens; one that can't be
opened says why, and **Scan again** asks all of them anew. They have to be for the system Auriscope runs on;
on Linux those for Windows work through [yabridge](https://github.com/robbert-vdh/yabridge). Sampled
instruments (`.sfz`) are opened in one that plays them, as [sfizz](https://sfz.tools/sfizz/), that is free.

Choosing a plugin opens its **window**, and so does the piano beside it. It is the same around every plugin:
the plugin's own screen, and over it a switch, the list of presets, **Save as…** and **Parameters**, that has all there is
to set, also of a plugin with no screen. Its own keyboard is heard. What is changed there is saved in the
project a moment later, and the clips are played anew; Undo takes it back. On Linux the window needs X11 or Xwayland.

Presets are `.vstpreset` files, in `presets/PLUGIN/` beside `plugins/`; a folder in there is a heading in the list.
A plugin runs in a process of its own: one that breaks is said, and Auriscope goes on.

The notes are written from outside, by a person or an AI, in beats from the start of the clip:

```bash
auriscope ctl instruments                       # the plugins there are; `instruments again`: scans anew
auriscope ctl instrument sfizz Bass             # by a part of its name, for the track Bass
auriscope ctl instrument sfizz Bass Pick        # with one of its presets
auriscope ctl instrument_presets sfizz          # its presets
auriscope ctl instrument_preset Fingers Bass    # one of them, or a .vstpreset file
auriscope ctl show_instrument Bass              # its window; hide_instrument
auriscope ctl instrument_on off Bass
auriscope ctl track Bass
auriscope ctl add_notes E1@0+0.9:110 E1@1 G1@1.5 A1@2+2   # a new clip, at the playhead
auriscope ctl add_notes long=8 kick@0 hat@0.5 snare@1     # two bars of 4/4
auriscope ctl set_notes E1@0+4                  # instead of those of the clip
auriscope ctl state | jq -r .studio.notes       # as they are now
```

A note is `KEY@BEAT+LENGTH:VELOCITY`; the last two can be left out (half a beat, 96). C3 is 60, as in
Cubase; the drums are General MIDI's. There is no window to draw notes in yet.

| Key | |
| :--- | :--- |
| **R** or **\*** | record, and stop (Space stops too) |
| **Space**, **0** | play from the playhead, or the selection, and stop; stop. **Shift+Space**: the clip, by itself |
| **Shift+R** | the reference of the line; or press its name |
| **O**, **/** | the clip without effects; over and over |
| **↑ ↓** or **Shift+B**, **Shift+N** | the marker before, after. **B**, **N**: the clip |
| **Home** or **,**, **End**, **L** | the start, the end, the start of the selection or clip |
| **1 2 3** | the tools: move, select, split. **Alt+X** splits at the playhead |
| **Ctrl+X**, **Ctrl+C**, **Ctrl+V** | cut and copy the selection, or the clip; paste at the playhead, on the chosen track |
| **Del**, **Shift+Del** | delete it and leave silence; delete it and close the gap. On a selected marker: the marker, and the clip stays |
| **Ctrl+D**, **Shift+M** | duplicate, mute the clip |
| **M**, **S**, **T** | mute, solo the track; add one |
| **Insert**, **J**, **C** | a marker around the selection, or the clip; snap; the metronome |
| **G**, **H**, Ctrl and the wheel | zoom out, in, also further out than all there is. **F**: everything. **Alt+S**, **Shift+E**: the selection, the clip |
| **Shift+H**, **Shift+G**, **Z** | taller, lower tracks; the chosen one tall and the others low, and back |
| The wheel, Shift and the wheel | up and down the tracks, as with the bar at their right when they are not all in sight; along |
| **Ctrl+Z**, **Ctrl+Shift+Z** | undo, redo |
| **Ctrl+S**, **Ctrl+Alt+S** | save now, save a version |
| **Ctrl+E**, **Ctrl+,** | export, settings |

They are Cubase's where Cubase has the same thing. In the **settings**, under *Key commands*, every command can have other keys, as many as you want, also those that have none at
first, like **Trim silence** or **Ripple**. A key that is given to a command is taken from the
one that had it. What you changed, and only that, is in `keys.json`, in `~/.config/auriscope`
(on Windows `%APPDATA%\auriscope`): a new version keeps it. `ctl key split s alt-x` does the
same, and `ctl state` has the `keys` of all of them.

The playhead is moved by a click, or pulled by its handle on the times. It goes a little before
0:00 too: played from there, the first sound comes after that silence (a recording starts at 0:00).

**The loop** is the bar over the times, and its part of the tracks is tinted. Pull along that strip
to make one, its ends to change it, its middle to move it; a click on it turns it on or off. The
**loop** button (or **/**) puts it around the clip or the selection you chose, and turns it off when it
is there already. Played from before it, the playhead goes into it and stays there. It can be changed
while it plays, is saved with the project, and is `ctl loop on|off` and `ctl loop FROM TO`.

**Performance**, the dial in the bottom bar, says how much of its time the sound takes: of the mix, of the
input that is heard at once, and of each track, the heaviest first. At 100% the sound breaks; each time it does
is under **Dropouts**, with the track that took the most: press one to go there. A muted track takes nothing.
While the loudspeaker of a track is on, its name has the **live latency**: how long after it is played a guitar
is heard. The panel has its parts: the input, Auriscope and the output. They are what the system says; the
input's and the output's depend on the sound card. With `ctl`: `load_panel on`, and `load` in the state.

**Folders** keep tracks together. **+**, **Folder** makes one; drag tracks into it, or right-click a
track, **Folder**. The arrow by its name hides what is in it, and its own row still shows where there is
sound. **M** and **S** are for all of them, it moves with all of them, and it can be in another folder.
Sounds that are dropped on a folder have a new track each, from the same time: a kick, a snare and a hat are
three tracks. No sound goes through a folder: for one volume or one effect over many tracks, use a
group. With `ctl`: `add_folder Drums`, `to_folder Drums Kick`, `fold on Drums`, `import kick.wav Drums`.

**The parts of a song** are named over the times: right-click there, **Add a section here**, and type
Verse, Chorus... Each goes on until the next one. A click goes to it, and the loop button then loops
it; pull where it starts to move it, press it twice to change its name. With `ctl`: `add_section Verse 0`,
`section Chorus`, `section next`.

With *Solo the selected track* (settings, *Playback and recording*) the track that is chosen is soloed, and the
one before no more; choose the master to hear all. Another **S** can be pressed as always, until the next
track is chosen (`ctl solo_selected on`).

On stop the playhead goes back to where it started. To record or listen one piece after the
other, press the arrow beside the loop (`ctl stop_returns off`): then it stays where it
stopped, after a recording too.

A marker and the clip under it are selected each by itself: press the marker, and **Del** deletes
the marker alone; press the clip, and its marker stays. A marker is moved by its body, with what is under it, and made longer or shorter by its
edges; press it twice to change its name. A marker as long as its recording stays so when
the recording is cut. On the chosen clip the white edges are the start and the end, the
yellow dots its fades. The first sound that is brought to a track sets its volume to -8 dB. What is cut away can always be pulled back. **Remove pauses** shortens
every pause; **Trim silence** cuts what is before and after the voice. Drag sounds from a
folder over a track to see where they will go, and drop them; or use **Import**. **Recent** has
the projects that were open last. The microphone and the
sample rate are said at the top: a press there opens their settings. Everything is saved as it is done.

## Settings

The gear at the top right, or **Ctrl+,**. Those of the program, then those of the project that
is open:

| | |
| :--- | :--- |
| **Audio** | where it plays (`ctl speakers NAME`) and what it records from (`ctl mic NAME`), each with a test; the default input of the tracks, the level, and the sample rate of the project |
| **Playback and recording** | where the playhead goes on stop, whether the selected track is soloed by itself (`ctl solo_selected on`), whether the other tracks are heard while recording, the count-in of the metronome, the folder of the instruments (`ctl instruments_folder PATH`) |
| **New projects** | their folder and sample rate (`ctl projects_folder PATH`, `ctl new_rate HZ`) |
| **Key commands** | the keys of every command |
| **Version** | which one it is, whether it checks for updates, the folder of your settings and presets |
| **This project** | where it is, stereo or mono out, Ripple |

On Linux the *system output* and the *system microphone* are those chosen on the desktop. Another
one is used directly, and may be busy while something else plays through it.

## Driving it from outside

`auriscope ctl` gives the open window any of these as a command, and answers with its state
as JSON. `auriscope ctl --help` has all of them. On Windows write `auriscope-cli ctl`, which can
answer in a terminal; in PowerShell put quotes around what has commas in it:
`"tracks=Master,ORC"`.

```bash
auriscope ctl open LINES.xlsx
auriscope ctl track ORC
auriscope ctl preset orc                 # on the chosen track; `rack clip` for the clip
auriscope ctl knob 1 semitones -4
```

An agent that leads a person through a recording does, for each line:

```bash
auriscope ctl script_panel on                  # once: the lines, in large letters
auriscope ctl marker ORC/Fight_1               # this one
auriscope ctl play_clip Reference/ORC/Fight_1  # if there is a reference
auriscope ctl wait                             # answers when it is over
auriscope ctl record                           # the person speaks, and presses R
auriscope ctl wait                             # or you: `ctl stop`
auriscope ctl trim
```

then looks at the take, whose file is in the answer, with `auriscope-cli analyze`, asks the
person if they like it, and does it again or goes on. In the end:

```bash
auriscope ctl rename_marker ORC/Death.ogg
auriscope ctl export tracks=ORC markers=all lufs=-16
auriscope ctl wait
```

Of `studio` in the state, `markers` has each file with its text, direction, length and `clip`,
null until it is recorded; `clips` has each clip with its takes, the `file` of the one on the
track and where it is. `auriscope-cli project check` answers the same without a window:

```json
{ "project": "…/Orc voices.auri", "scripts": [ "…/data/imported/scripts/Orc voices.xlsx" ],
  "markers": [ { "file": "ORC/Fight_1.wav", "track": "ORC", "line": "ORC/Fight_1.wav",
                 "text": "Get them!", "direction": "Furious", "min_secs": 0.5, "max_secs": 1.1,
                 "span": [0.0, 0.93], "clip": "ORC_0001" } ],
  "clips": [ { "name": "ORC_0001", "track": "ORC", "takes": 2, "take": 2,
               "file": "data/raw/ORC_0002.wav", "span": [0.0, 0.93] } ] }
```
