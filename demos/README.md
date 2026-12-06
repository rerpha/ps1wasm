# Demos

Standalone PlayStation programs made to show the emulator off. They aren't
part of the emulator: it doesn't depend on any of this code, and each demo
runs on real hardware the same way (bare metal, no BIOS calls).

| Demo | Shows off |
| --- | --- |
| [Gull Rock](gull-rock/README.md) | five chapters and three extras on one CD: XA streaming, the mask bit for light and dark, GTE lighting under water, a 3D terrain at dawn, a megademo epilogue (480i, MDEC 24-bit, 24 SPU voices from a timer interrupt); a CD player for its audio tracks, a synth on the SPU, MDEC video; data loaded from the disc per chapter; memory card saves |
| [Neon Coast](neon-coast/README.md) | a crime story in a 3D open city: drive any car, go on foot, rob stores, police with a helicopter, pedestrians, a radio with three stations; GTE, ordering tables, textures, fog, SPU music from a timer interrupt |

The controller test lives with the emulator's test programs
(`cli/src/testkit.rs`).

`psx-rt/` is a tiny shared runtime: start-up code, hardware access, an
original pixel font, a GTE module, ordering tables and an SPU driver;
`shared/` holds code shared by the demos' build scripts.

## Building

The built EXEs are committed (`<demo>/<demo>.exe`) and copied into the web
build, so building the emulator doesn't need this toolchain. Disc demos'
CD images are mastered from their committed programs (and Gull Rock's
`disc/` data files) by `node demos/discs.mjs OUT_DIR` (the web build does
this; the images themselves aren't kept in git). To rebuild
(Rust nightly with `rust-src`, target `mipsel-sony-psx`):

```sh
rustup toolchain install nightly --component rust-src
node demos/build.mjs                    # FEATURES=neon-coast/perf for a perf HUD
```

`cargo test -p ps1wasm-cli --test neon_coast --test gull_rock`
boots them in the emulator.
