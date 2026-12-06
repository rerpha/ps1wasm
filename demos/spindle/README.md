# Spindle

A CD player for the PlayStation in the style of the classic skinnable
desktop music players, made as a showcase for ps1wasm. It boots from its
own mixed-mode disc: the player on the data track, then four original
songs as CD-DA audio tracks (synthesised by [master.mjs](master.mjs) in
stereo at 44.1 kHz). Bare metal, no BIOS calls.

## What it shows off

- CD-DA: the table of contents (GetTN, GetTD), Play with autopause at
  each track's end, the head's position (GetlocP), seeking
- the CD audio volume matrix (stereo, mono, left/right swapped) and the
  SPU's CD input (volume, balance, reverb for "concert hall")
- a live spectrum analyser and oscilloscope of the actual music: the SPU
  writes CD audio into capture buffers in its RAM, read back by DMA and
  run through a small DFT every frame
- a full-screen visualiser that feeds the last frame back as a texture
  (in 64-pixel strips, one 15-bit texture page each), zoomed and turned,
  with the spectrum and waveform drawn into it
- a mixed-mode disc made from scratch: ISO 9660 with the track list on
  the data track, CD-DA tracks after the standard 2-second pregap

## Controls

| Pad | Action |
| --- | --- |
| ✕ | play / pause (or play the selected track) |
| □ | stop |
| L1 / R1 | previous / next track |
| ◀ / ▶ | seek 5 seconds |
| ▲ / ▼ | choose in the playlist |
| L2 / R2 | volume |
| right stick (analog) | balance |
| ○ | output: stereo, mono, swapped, concert hall |
| △ | visualiser: spectrum, scope, full screen |
| Select / Start | shuffle / repeat |

`node demos/discs.mjs OUT_DIR` masters the disc; `node demos/spindle/master.mjs --wav DIR`
writes the songs.
