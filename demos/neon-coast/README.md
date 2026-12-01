# Neon Coast

An original 3D open-city driving game for the PlayStation, made as a
showcase for ps1wasm. Milo drives courier jobs for Rosa around the
fictional seaside city of Neon Coast: pick up packages, beat the clock,
and shake off the police when things get hot.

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
| ✕ / Up / R2 | accelerate |
| □ / Down / L2 | brake, reverse |
| Left / Right, left stick | steer |
| ○ | handbrake (drift) |
| △ | change camera |
| Select (hold) | fast-forward the time of day |
| Start | start, pause |

## Building

This is a standalone PlayStation program; the emulator doesn't depend on
its source. The built game is committed as `neon-coast.exe` (the web build
copies it into `dist/demos/`), so building the emulator doesn't need this
toolchain. To rebuild it (Rust nightly with `rust-src`, target
`mipsel-sony-psx`):

```sh
rustup toolchain install nightly --component rust-src
node demos/neon-coast/build.mjs         # FEATURES=perf adds a perf HUD
```

`cargo test -p ps1wasm-cli --test neon_coast` boots it in the emulator.
