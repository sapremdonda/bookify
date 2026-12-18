# Sound recordings

Audio files in this folder are **built into bookify.exe**, so they ship with the installer
and with auto-updates. Any sound without a recording here uses Bookify's synthesised
fallback.

## File names

Name each file after the sound it replaces. Several files for one sound are picked at
random, which keeps repeats from sounding identical: `thunder_1.ogg`, `thunder_2.ogg`, …

| File name            | Plays                                    | Tips |
|----------------------|------------------------------------------|------|
| `rain.*`             | rain outside (loops, louder in storms)   | 20–60 s of steady rain, no thunder in it |
| `wind.*`             | wind (loops, stronger in storms/snow)    | 20–60 s, no other sounds |
| `thunder*.*`         | after each lightning flash               | one rumble per file, a few seconds to ~15 s |
| `crickets.*`         | at night (loops)                         | 20–60 s of crickets, no birds, no traffic |
| `birds.*`            | in daylight (loops)                      | 30–90 s of birdsong |
| `page_turn*.*`       | turning a page                           | one page turn per file, short (< 1 s), no silence before it |
| `page_lift*.*`       | picking up a page corner (optional; otherwise a quieter page turn plays) | very short |
| `switch_on*.*`, `switch_off*.*` | lamp / ceiling light switch   | or a single `switch.*` for both |

Formats: **OGG Vorbis** (recommended, small), WAV, FLAC, MP3. Any sample rate, mono or
stereo. Loops are made seamless automatically (their end is crossfaded into their start),
and every file is normalised to the same peak level, so you don't need to edit levels.

`cargo test -p audio` checks that every file here decodes and has a recognised name, so CI
fails on a broken or misnamed file.

## Licensing (this repository is public)

Everything committed here is redistributed with the app, so only use recordings you may
share: **CC0 / public domain** (no attribution needed), or **CC-BY** with a line in
`CREDITS.md` naming the author, the source link and the licence. Do not use sounds whose
licence forbids redistribution (most "royalty-free" sound-effect packs and the BBC sound
effects archive, for example).

## Trying recordings without rebuilding

Put files with the same names in your Bookify data folder:
`%APPDATA%\bookify\Bookify\data\sounds\`. They are loaded at launch and replace the
built-in ones. **❓ → Controls** shows which sounds are currently recorded and which are
synthesised.
