# Night Signal

An original short story for the PlayStation, made as a showcase for
ps1wasm. A storm has cut the power to the Gull Rock lighthouse and the
great lamp is dark. All the keeper has is a battery radio: turn the dial,
listen to what the night is saying, and find out who needs the light.

Everything on the disc is original and made by [master.mjs](master.mjs):
the music for six stations, a synthesised "voice" that reads the shipping
forecast, Morse code, rain and thunder, the painted room, and the script.
The program runs bare metal: no BIOS calls, no SDK.

## What it shows off

- booting from CD: ISO 9660 with SYSTEM.CNF, through the BIOS (the web
  page uses the bundled OpenBIOS)
- a bare-metal CD-ROM driver: commands, interrupts (polled), Setloc/ReadN
  and DMA channel 3 for data, its own ISO 9660 file lookup
- one XA-ADPCM stream with 8 interleaved channels (37.8 kHz mono, single
  speed): every station plays at once on the disc and the dial picks one
  with Setfilter, the classic trick for seamless interactive music
- the SPU mixing CD audio with sampled rain and thunder (ADPCM loaded by
  DMA channel 4) and the noise generator's radio static
- a background loaded from disc into VRAM and copied in every frame;
  additive/subtractive semi-transparency for rain, lightning, the
  lighthouse beam, the dial glow, the magic-eye tube and fades

## Controls

| Pad | Action |
| --- | --- |
| Left / Right, left stick | turn the dial (hold to go faster) |
| △ | keeper's log |
| ✕ | skip the introduction; light the lamp when it's time |

## Building

`node demos/build.mjs` builds the program and masters
`night-signal.bin`/`.cue` (about 3 MB: 16 seconds of every station). The
disc's Form 1 sectors carry real EDC/ECC. `node master.mjs room.png`
previews the picture; `node master.mjs --wav DIR` writes each station.
