# Gull Rock

One stormy night at a lighthouse and the morning after, in five short
chapters on one CD (with three extras), made as a showcase for ps1wasm. Everything (music,
voices, pictures, models, sounds) is made from scratch in code: the radio's
content by [master.mjs](master.mjs), which also masters the disc, and the
other chapters' sounds, pictures and video by [build.rs](build.rs). Bare metal, no BIOS calls.
The memory card keeps the furthest chapter reached, so the title can
continue from it.

| Chapter | Story | Shows off |
| --- | --- | --- |
| I. The Night Signal | the lamp is out; tune the keeper's radio through the gale, copy a trawler's mayday and light the lamp by hand | booting from disc (ISO 9660, SYSTEM.CNF), files, seven stations in one 8-channel interleaved XA-ADPCM stream, CD audio mixed with SPU rain, thunder and noise |
| II. The Last Mile | bring the Albatross home through the reef by the beam, fishing on the way; things swim in the dark water | the GPU mask bit for light and darkness, CLUT cycling, semi-transparency, SPU samples with pitch |
| III. The Descent | the morning after, Ines takes the bathysphere down below the rock to see what the nets found | GTE lighting (NCDS) and depth cueing, NCLIP, AVSZ, ordering tables |
| IV. Last Post | Teo flies the island mail in the seaplane: four stops before breakfast | a GTE-lit heightmap terrain, lighting and fog animated through a sunrise |
| V. The Keeper's Dream | Ada sleeps at last, and the light turns on in her dream | a megademo: a 1000-quad GTE-lit knot, every texture depth and blend mode, 2000 particles, 640x480 interlaced with the mask bit, MDEC paintings in 24-bit colour, and a score on all 24 SPU voices from a timer interrupt |

## Controls

✕ goes on from the title and the chapter cards.

| Chapter | Pad |
| --- | --- |
| I | ◀ ▶ or left stick: the dial; △: keeper's log; ✕: light the lamp |
| II | ✕ / ▲ ahead, □ / ▼ astern, ◀ ▶ steer; △ fish (stop the needle in the green); ○ horn |
| III | d-pad or stick: look (the lamp follows); hold ✕: descend; □: photograph; ○: lamp |
| IV | ◀ ▶ bank, ▲ ▼ climb and descend, ✕ / R1 throttle; fly through the rings |
| V | ✕ next scene; △ hides the counters |

## Extras

From the title, three of the keeper's things; Select+Start brings you back.

| Extra | Shows off |
| --- | --- |
| The Keeper's Records | a CD player in the style of the classic skinnable desktop players, for the disc's four CD-DA tracks: the TOC (GetTN/GetTD), Play with autopause, GetlocP, seeking, the CD volume matrix, a live spectrum and scope read from the SPU's CD capture buffers, a framebuffer-feedback visualiser |
| The Music Box | a synth on the SPU: sequenced drums, bass, arpeggio, pad and a lead played on the analog stick; ADSR, the noise generator, pitch modulation (vibrato), reverb, and scopes from the SPU's voice capture |
| The Magic Lantern | the MDEC: video decoded into a texture (with CRT effects), and 640x480 pictures in 24-bit colour, interlaced, with a 15-bit comparison |

| Records | Pad |
| --- | --- |
| ✕ / □ | play-pause / stop |
| L1 R1, ◀ ▶, ▲ ▼ | track, seek, playlist |
| L2 R2, right stick | volume, balance |
| ○, △ | output (stereo, mono, swapped, hall), visualiser |

| Music Box | Pad |
| --- | --- |
| left stick (analog) | play the lead: direction is the note, distance the volume |
| right stick | pan, reverb |
| ✕ ○ □ △ R1 | mute drums, bass, arpeggio, pad, lead |
| L1, L2, R2 | lead waveform, vibrato, a new melody |
| D-pad | tempo, key |

| Lantern | Pad |
| --- | --- |
| ✕ | video / gallery |
| ◀ ▶ | video speed; gallery: picture |
| △ ○ | scanlines, screen warp |
| □ | gallery: 24-bit / 15-bit |

## Building

`node demos/build.mjs` builds the program and copies the chapters' data
(sounds, pictures, video) into `disc/`; `node demos/discs.mjs OUT_DIR`
masters the disc (`gull-rock.bin` + `.cue`: the data track, then the four
songs as CD audio). `node demos/gull-rock/master.mjs [out.png]` previews
the keeper's room; `node demos/gull-rock/records.mjs --wav DIR` writes the
songs.
