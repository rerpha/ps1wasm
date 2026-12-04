# Demos

Standalone PlayStation programs made to show the emulator off. They aren't
part of the emulator: it doesn't depend on any of this code, and each demo
runs on real hardware the same way (bare metal, no BIOS calls).

| Demo | Shows off |
| --- | --- |
| [Keeper's Dream](keepers-dream/README.md) | everything at once: GTE lighting, all texture depths and blend modes, 2000 particles, 480i, the mask bit, MDEC 24-bit, 24 SPU voices from a timer interrupt |
| [Night Signal](night-signal/README.md) | the CD-ROM: booting from disc, ISO 9660, an 8-channel interleaved XA-ADPCM stream, CD audio through the SPU |
| [Albatross](albatross/README.md) | the mask bit for darkness and light, CLUT cycling, a memory card save |
| [The Descent](descent/README.md) | 3D: GTE lighting (NCDS) and depth cueing, NCLIP, AVSZ, ordering tables |
| [Last Post](last-post/README.md) | 3D: a GTE-lit heightmap terrain, lighting and fog animated through a sunrise |
| [Neon Coast](neon-coast/README.md) | 3D: GTE, ordering tables, textures, fog, lighting |
| [Sound Lab](sound-lab/README.md) | the SPU, analog sticks, GPU lines and VRAM copies |
| [Picture Show](picture-show/README.md) | the MDEC, 24-bit colour, 640x480 interlaced, video as a texture |

The controller test lives with the emulator's test programs
(`cli/src/testkit.rs`).

`psx-rt/` is a tiny shared runtime: start-up code, hardware access, an
original pixel font, a GTE module, ordering tables and an SPU driver;
`shared/` holds code shared by the demos' build scripts.

## Building

The built EXEs are committed (`<demo>/<demo>.exe`; Night Signal is a CD
image, `night-signal/night-signal.bin` + `.cue`) and copied into the web
build, so building the emulator doesn't need this toolchain. To rebuild
(Rust nightly with `rust-src`, target `mipsel-sony-psx`):

```sh
rustup toolchain install nightly --component rust-src
node demos/build.mjs                    # FEATURES=neon-coast/perf for a perf HUD
```

`cargo test -p ps1wasm-cli --test neon_coast --test sound_lab --test picture_show --test night_signal --test albatross --test descent --test last_post --test keepers_dream`
boots them in the emulator.
