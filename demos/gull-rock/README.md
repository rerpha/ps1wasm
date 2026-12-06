# Gull Rock

One stormy night at a lighthouse and the morning after, in five short
chapters on one CD, made as a showcase for ps1wasm. Everything (music,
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

`node demos/discs.mjs OUT_DIR` masters the disc (`gull-rock.bin` + `.cue`);
`node demos/gull-rock/master.mjs [out.png]` previews the keeper's room.
