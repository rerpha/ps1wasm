# The Descent

An original short 3D story for the PlayStation, made as a showcase for
ps1wasm. It is the morning after [Night Signal](../night-signal/README.md)
and [Albatross](../albatross/README.md): Ines takes the bathysphere Petrel
down below Gull Rock to find where the Albatross's pale fish came from.
Photograph what you find on the way to the floor, six hundred metres
down. Something down there notices the lamp.

All code, models and sound are original (sounds are synthesised by
[build.rs](build.rs)). Bare metal, no BIOS calls.

## What it shows off

- GTE lighting (NCDS): the searchlight is the light matrix's first light,
  aimed where you look and turned into each model's space; daylight from
  above is the second and fades as you sink
- GTE depth cueing: the far colour is the water's colour, so distant rock,
  coral and the creature sink into it
- RTPT/RTPS projection, NCLIP backface culling, AVSZ3/AVSZ4 depth sorting
  into an ordering table drawn by linked-list DMA
- a lit heightfield cliff and sea floor, a hand-built wreck, a shoal, a
  body built from rings every frame; additive glows for jellies and lights
- SPU samples with reverb (sonar, camera, the creature)

## Controls

| Pad | Action |
| --- | --- |
| D-pad, left stick | look around (the lamp follows) |
| ✕ (hold) | descend faster |
| □ | photograph (aim at it, close and lit) |
| ○ | lamp on/off |
