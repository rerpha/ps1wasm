# Neon Coast: One Last Job

An original 3D open-city driving game for the PlayStation, made as a
showcase for ps1wasm. Rosa is out after three years, and she and Milo owe
a loan shark called Gator Gus twenty grand by Friday. One last job in the
sunny, crooked seaside city of Neon Coast, while half the town films them
on its phones:

1. **Out**: pick Rosa up from the county lockup at dawn.
2. **Wheels**: steal a Coaster GT from the Sunset Hotel valet and get it to
   Doc's for new plates.
3. **The Score**: Coral Bank at sunset; the silent alarm goes off, so lose
   the police before the boathouse.
4. **Gone Viral**: a tourist filmed the chase; get the tape from Channel 9
   before the six o'clock news.
5. **Square**: pay Gus at his marina, and get out over the causeway.

Then keep driving: Rosa's cousin has deliveries.

- **Damage**: crashes and rams wear the car down (the paint goes from pink
  to scrap grey); wreck it and the mission starts again.
- **Doc's Garage** (the cyan G on the map): stop in it for a repair and
  respray (which also loses the police) and three levels each of engine,
  tyres and armour. The police don't get faster.
- **Views**: the city films your drifts and chases; at 10K, 100K, 1M and
  10M views a sponsor pays.
- **On foot**: get out anywhere, walk or run, and take any car: civilians
  run off, a stolen police car keeps its lights (and brings the heat).
  Pedestrians walk the sidewalks, scatter from fast cars and get knocked
  flat; the city posts about it all on its social feed.
- **Cars**: sedans, Coaster GT sports cars (fast), pickups (slow, tough
  looking) and taxis, each handling its own way; steal what you want.
- **Police**: at three stars a helicopter joins in, its spotlight on you
  (it keeps the heat on while it's overhead, but a fast car can lose it).
- **24/7 stores** (green on the map): hold □ at the door on foot to empty
  the till: quick money, two stars, and the store shuts for a while.
- **Radio**: three stations of original music sequenced on the SPU from a
  timer interrupt: NEON 99.1 (synthwave), CALIENTE 104 (reggaeton) and
  GATOR COUNTRY 88.3 (swamp rock), two songs each, keeping time even when
  you're tuned elsewhere. The engine revs through its gears, tyres squeal,
  sirens wail and pan with where the police are.
- **Memory card**: progress, cash and the car save after each mission
  and purchase; the title offers CONTINUE.

All code, art (procedural textures, pixel font, models) and writing are
original. It runs bare metal: no BIOS calls, no SDK.

## What it shows off

- GTE perspective transforms (RTPT) for every vertex
- double-buffered ordering tables, cleared by OTC DMA and drawn with
  linked-list GPU DMA
- 4-bit textures with CLUTs, generated at start-up; texture windows to
  repeat facade/road tiles across big polygons
- CLUT animation for the day/night cycle (windows light up at night)
- gouraud shading, dithering, per-vertex fog done with an additive
  overlay so textured faces fade properly
- semi-transparency: additive street lamps, headlights, neon and police
  lights; subtractive shadows; half-blend HUD panels
- the 1 KiB scratchpad for the hottest vertex buffers
- a 30 fps frame loop with fixed-rate game logic

## Controls

| Pad | Action |
| --- | --- |
| ✕ / Up | accelerate |
| □ / Down | brake, reverse |
| Left / Right, left stick | steer |
| ○ | handbrake (drift) |
| L1 / R1 | radio station |
| L2 | horn |
| R2 | change camera |
| △ | get out; get in (any car: the driver runs, the police notice) |
| on foot: ▲ / ✕ (run), ◀ ▶ | walk, turn |
| on foot at a 24/7: □ (hold) | rob it |
| ▲ / ▼, ✕ | garage menu: choose, buy (△ leaves) |
| Select (hold) | fast-forward the time of day |
| Start | start, pause |

Built with the other demos: see [../README.md](../README.md)
(`FEATURES=neon-coast/perf` adds an on-screen perf HUD).
