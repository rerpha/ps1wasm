# Albatross: The Last Mile

An original night-fishing game for the PlayStation, made as a showcase for
ps1wasm and a sequel to [Night Signal](../night-signal/README.md). The
trawler Albatross limps home through the reef with an empty hold. Fish
what you can on the way, but stay near the light: out in the dark, panic
rises, and the sea starts showing you things. Eyes. Rocks that aren't
there. Something circling the boat.

All code, art and sound are original (sounds and the water texture are
synthesised by [build.rs](build.rs)). It runs bare metal: no BIOS calls.

## What it shows off

- the GPU's mask bit: the light shapes (beam, lantern, harbour lights)
  are drawn additively in black with "set mask" on, then the darkness is
  drawn with "check mask" so it skips them
- CLUT cycling on a 4-bit water texture, repeated over one big sprite by
  a texture window
- gouraud and semi-transparent primitives (additive glows and foam,
  subtractive darkness and vignette)
- SPU ADPCM samples moved in by DMA: the engine's pitch follows the
  throttle, the sea pans with the boat
- a save on memory card 1 in the standard format (directory entry, title
  frame with a Shift-JIS name and an icon), written frame by frame over SIO0

## Controls

| Pad | Action |
| --- | --- |
| ✕ / Up / R2 | ahead |
| □ / Down / L2 | astern |
| Left / Right, left stick | steer |
| △ | fish (at a spot, slowly); stop the needle in the green |
| ○ | horn |
| Start | start |
