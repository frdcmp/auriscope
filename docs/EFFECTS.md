# Effects and FX chain presets

An **FX chain preset** is a list of effects, in their order, with their values: a TOML file. The
Player (the **Effects** tab), the Studio and the command line all use the same ones.

In the window they are under the **…** beside *Effects*, of a track, a clip or the master:

- *Load FX chain preset* puts one in place of the effects that are there: your own, and under
  *Factory* those that come with Auriscope. In the Studio, Undo brings back what there was.
- *Save FX chain preset…* saves the effects as they are, for every project. With the name of
  one of yours, it takes its place.
- *Remove all effects*.

The master takes only those with no effect that needs a whole sound, like Pitch or Normalise.

From outside: `ctl preset NAME`, `ctl save_preset NAME`, `ctl preset none`. Loading copies the
effects: changing a preset later changes no project. See [RECORD.md](RECORD.md).

```bash
auriscope-cli fx voice.wav --preset orc -o voice_orc.wav
auriscope-cli fx takes/ --preset ./effects/goblin.toml -o takes_goblin/    # a whole folder
auriscope-cli fx voice.wav --preset orc -o voice_orc.mp3   # or .flac, .ogg
auriscope-cli fx --list                    # the presets there are
auriscope-cli fx --effects                 # every effect, its values, limits and defaults
```

One line of JSON for each file: `output`, `duration_secs`, `peak_dbfs`. The results are
16-bit WAV, or what the name of the new file says, with as many channels as the source, longer when there is an echo or a room. The originals are never written over.

## Where a preset is looked for

`orc`, in capitals or not, is looked for in
`effects/orc.toml` in the current folder, then among the person's own, then among the built-in ones. A name ending in `.toml` is a file.
The person's own are where the window saves them: `~/.config/auriscope/effects` on Linux,
`%APPDATA%\auriscope\effects` on Windows.

Built in: `orc`, `guardian`, `demon`, `giant`, `goblin`, `ghost`, `robot`, `radio`, `room`,
`hall`, `cave`, `echo`, `clean-voice`.

## Writing one

```toml
name = "Orc"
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
