# Keeper's Dream

A megademo for the PlayStation, made as a showcase for ps1wasm. After the
long night of [Night Signal](../night-signal/README.md), Ada the
lighthouse keeper finally sleeps, and the light turns on in her dream: six
scenes, each pushing a different part of the machine, to a score played
on all 24 SPU voices. Every pixel, note and polygon is original (the
instruments, textures and paintings are made by [build.rs](build.rs)).
Bare metal, no BIOS calls.

| Scene | Pushes |
| --- | --- |
| I. The Lens | the GTE: a 1000-quad trefoil knot lit by three coloured lights (light and colour matrices, NCDS), depth cueing, NCLIP, AVSZ4, linked-list DMA; a live quads-per-second counter |
| II. The Tide | the GPU's textures at all three depths (4-bit sea with CLUT animation and a texture window, 8-bit moon sprite, 15-bit stained glass), all four semi-transparency modes side by side |
| III. The Swarm | 2000 particles through RTPT every frame, morphing between shapes, drawn as additive sprites |
| IV. The Storm | 640x480 interlaced, drawn every field into the lines not on show; the mask bit keeps the rain off the lighthouse; additive lightning |
| V. The Memory | the MDEC decoding two 640x480 paintings into 24-bit colour, column by column |
| VI. Dawn | all of it at once, and the credits |

Also: the music runs from timer 2's interrupt through a bare-metal
exception handler (installed at 0x80000080, instruction cache flushed),
so it keeps time whatever the scene costs; the scenes follow the music.
The SPU plays ADPCM instruments through ADSR envelopes, reverb, the noise
generator (the storm's wind) and pitch modulation (the lead's vibrato
comes from a silent voice below it).

## Controls

| Pad | Action |
| --- | --- |
| ✕ / Start | next scene |
| △ | hide/show the counters |
