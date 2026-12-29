# Effects and FX chain presets

An **FX chain preset** is a list of effects, in their order, with their values: a TOML file. The
Player (the **Effects** tab), the Studio and the command line all use the same ones.

In the window they are under the **…** beside *Inserts*, of a track, a clip or the master in the Studio (beside *Add an effect* in the Player):

- *Load FX chain preset* puts one in place of the effects that are there: your own, and under
  *Factory* those that come with Auriscope. In the Studio, Undo brings back what there was.
- *Save FX chain preset…* saves the effects as they are, for every project. With the name of
  one of yours, it takes its place.
- *Remove all effects*.
- *Import FX chain preset…* takes a file somebody gave you; dropping it on the window does the
  same. *Open the presets folder* shows yours, to give them to somebody.

From outside: `ctl preset NAME`, `ctl save_preset NAME`, `ctl import_preset FILE.aurifx`, `ctl
preset none`. Loading copies the effects: changing a preset later changes no project. See
[RECORD.md](RECORD.md).

The master takes only those with no effect that needs a whole sound, like Pitch or Normalise.

```bash
auriscope-cli fx voice.wav --preset orc -o voice_orc.wav
auriscope-cli fx takes/ --preset ./goblin.aurifx -o takes_goblin/    # a whole folder
auriscope-cli fx voice.wav --preset orc -o voice_orc.mp3   # or .flac, .ogg
auriscope-cli fx --list                    # the presets there are
auriscope-cli fx --effects                 # every effect, its values, limits and defaults
```

One line of JSON for each file: `output`, `duration_secs`, `peak_dbfs`. The results are
16-bit WAV, or what the name of the new file says, with as many channels as the source, longer when there is an echo or a room. The originals are never written over.

## The files

A preset is a file that ends in `.aurifx`: text, in TOML, called as the preset is. **Yours** are
in `~/.config/auriscope/fx-chains` on Linux, `%APPDATA%\auriscope\fx-chains` on Windows. Folders in
there, one in the other as you like, are menus in the window: saving as `Games/Bridge troll` makes
the folder. To share some, give the files, or a whole folder to put in there.

A preset is found by its name, `Orc`, or with its folders, `Characters/Orc`; capitals don't count,
and `clean-voice` is `Clean voice`. Yours come first. A name ending in `.aurifx` is a file.

Those that come with Auriscope, `auriscope-cli fx --list` says what each is:

| Folder | |
| :--- | :--- |
| `Characters` | Alien, Demon, Dragon, Fairy, Ghost, Giant, Goblin, Guardian, Orc, Robot, Swarm, Troll, Witch, Zombie |
| `Guitar` | Clean, Crunch, High gain, Metal: an amp and its cabinet, see below |
| `Voice` | Clean voice, Narrator, Podcast, Shout, Small speakers, Whisper |
| `Spaces` | Bathroom, Booth, Cave, Church, Corridor, Dream, Dungeon, Hall, Room |
| `Echoes` | Canyon, Echo, Into the distance, Slapback |
| `Devices` | Behind a door, Loudspeaker, Megaphone, Old console, Old record, Radio, Telephone, Underwater, Walkie-talkie |
| `Master` | Clear, Glue, Night, Warm |

Those of *Spaces*, *Echoes* and *Master* leave the loudness alone, so they can go on the master
too. The others end with a normalise.

## The Amp Simulator and the Cabinet Simulator

Two effects, under *Distortion*, that are put one after the other: an amp, and its cabinet.

**Amp Simulator**, `amp`: an amp, a pedal or a whole rig as somebody captured it.

- **model**: one of the 28 that come with Auriscope, from its list, or a
  [Neural Amp Modeler](https://www.neuralampmodeler.com/) file, `.nam`. There are thousands to
  download, for instance at [TONE3000](https://www.tone3000.com/); each is its maker's.
- **input**, in dB: how hard the amp is driven. More is more of its own distortion, as its
  gain knob does.
- **bass**, **middle** and **treble**, ±12 dB, after the model, as in NAM's own plugin. A
  model is an amp with its knobs as they stood when it was captured; those can't be turned.
  For another gain or voicing of the same amp, take another model of it: *Peavey 5150* and
  *Peavey 5150 Boosted*, *Marshall JCM2000 Clean* and *Crunch*.
- **output**, in dB: only how loud.

It is one channel: left and right go in together and come out the same. A model that says how
loud it is comes out at -18 dB, as in NAM's own plugin; one made at another rate than the
project's is played at its own.

**Cabinet Simulator**, `cabinet`: a speaker cabinet and its microphone.

- **cabinet**: one of the 19 that come with Auriscope, from its list, or an impulse response,
  `.wav`: what they answer to a click. Only its first half second is used, and it is 18 dB
  quieter than its file, as in NAM's own plugin.
- **low cut** and **high cut**, in Hz, after it: what an engineer does to a microphone on a
  cabinet. All the way down and all the way up they do nothing.
- **output**, in dB.

Most models are of the amp alone, and sound harsh without a cabinet. A cabinet alone is a
small speaker, a megaphone or a room for a voice. Left and right each go through their own.

The order is that of a real rig: guitar, pedals, amp, effects loop, cabinet.

| Where | What goes there |
|---|---|
| before the Amp Simulator | the pedals: gate, compressor, drive, pitch |
| between the two | the amp's effects loop: chorus, flanger, delay, reverb |
| after the Cabinet Simulator | what a studio adds: equaliser, a room, gain |

**What comes with Auriscope.** The amps are listed as *Clean*, *Crunch*, *High gain* and
*Bass*, with the same guitar each as loud as the others; the *Pedals* are as they were
captured, since how hard a pedal pushes the amp is its sound. A pedal is an Amp Simulator of
its own, before the amp's. They are in the program: a preset or a project names one as
`auriscope:Fender Twin Reverb`, and has no copy of it. The window shows the one that is
chosen, as a photograph of the real thing for those that have one; pressed, it is the list
to choose another from, a file of your own, or none. Under it are its knobs, turned by
pulling them up or down; pressed twice, one is back where it is at first. The chains under *Guitar* (Clean, Crunch, High gain, Metal) are made
of them. Who made each, and its licence: `assets/gear/CREDITS.md`.

| | |
|---|---|
| Clean | Fender Twin Reverb, Vox AC15, Magnatone Super 59, Marshall JCM2000 Clean |
| Crunch | Marshall JCM2000 Crunch, Marshall JCM900, Friedman Dirty Shirley, Jet City JCA, Sovtek MIG-50, Laney GH100S |
| High gain | Marshall JVM, Peavey 5150, Peavey 5150 Boosted, Peavey 6505+, EVH 5150 III, Mesa Boogie Mark IV, Bugera 6262, Splawn Pro Mod, Peavey XXX, Driftwood Purple Nightmare, KSR Ceres |
| Bass | Tech 21 dUg |
| Pedals | Ibanez TS9, Klon, Boss DS-1, Boss HM-2, Boss SD-1, Maxon OD808 |
| Cabinets | 4x12, 2x12, 1x12, 4x10, 2x10, 1x15, 1x8, Twin, Bassman, Princeton, Marshall, AC30, Mesa, High Gain, Celestion V30, A2, Brilliant, Vitalize, Charisma |

Your own files: in a project they are copied to `data/imported/effects/`, so the folder can be given to
somebody. A preset takes them with it the same way: saving it copies them beside its
`.aurifx` file, and it names them from there. Give the preset with its files, in one folder,
and it works wherever it is put; importing it copies them into your presets folder too. A file
with the name of another that is already there gets a number: `cab_2.wav`. A whole path still
works, for a preset written by hand.

```toml
[[effect]]
type = "amp"
model = "Plexi crunch.nam"
input_db = 3
output_db = -2

[[effect]]
type = "reverb"
wet = 0.2

[[effect]]
type = "cabinet"
cabinet = "auriscope:Celestion V30"    # one that comes with Auriscope
```

## Writing one

```toml
description = "Big, rough and close"

[[effect]]
type = "pitch"
semitones = -5

[[effect]]
type = "eq"

[[effect.band]]             # as many as wanted
kind = "low_shelf"          # low_cut, low_shelf, bell, high_shelf, high_cut
hz = 160
db = 5

[[effect.band]]
kind = "bell"
hz = 900
db = 3
q = 1.0                     # higher is narrower

[[effect]]
type = "normalize"
peak_db = -1
```

They are applied in the order written. What is left out has its default; a wrong name or a
value out of its limits is an error that says which. `on = false` keeps an effect in the
file without using it.

Some habits that work for voices:

- **pitch first**, then what adds harmonics (`drive`, `ring`), then `eq`, `compressor`, and
  the room (`delay`, `reverb`) last but one;
- **end with `normalize`**: a chain that goes over 0 dB is cut flat in the file;
- under -7 semitones words are lost; `double` at -12 under the real voice sounds as big and
  stays clear;
- in a game many sounds play at once: a `reverb` over 0.2 or with a long tail muddies them.
