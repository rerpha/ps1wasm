# Last Post

An original short 3D flying story for the PlayStation, made as a showcase
for ps1wasm. The same morning as [The Descent](../descent/README.md): Teo
flies the island mail in the seaplane Kittiwake, from Gull Rock light to
Farrow Bank, Kettle Harbour (with the Albatross crew's letters home) and
the city of [Neon Coast](../neon-coast/README.md), while the dawn turns
to day.

All code, models and sound are original (sounds are synthesised by
[build.rs](build.rs)). Bare metal, no BIOS calls.

## What it shows off

- a heightmap terrain lit by the GTE (NCDS): one grid for sea, sand,
  grass and rock, with per-vertex normals
- the light changing through the sunrise: the sun's direction and colour
  (light matrices), the ambient light and the far colour all move as it
  climbs, and the morning mist is GTE depth cueing
- a sky gradient worked out per screen point from the view direction, so
  the horizon banks with the plane; the sun as additive glows
- a chase camera, a lit low-poly seaplane, lighthouse, villages and city
- RTPT, NCLIP, AVSZ4, ordering tables and linked-list DMA; SPU samples
  with reverb

## Controls

| Pad | Action |
| --- | --- |
| Left / Right, left stick | bank and turn |
| Up / Down | climb / descend |
| ✕ / R1 | throttle |
