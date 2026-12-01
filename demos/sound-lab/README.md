# Sound Lab

An original music toy for the PlayStation, made for ps1wasm to show off
what the other demos don't: the sound chip (SPU), played live with the
DualShock's analog sticks.

A sequencer plays drums, bass, a plucked arpeggio, a pad and a lead melody
that is generated from a seed (a random walk over a pentatonic scale, chord
tones on strong beats); press R2 for a new one. All sounds are synthesised
when the program starts — no samples or music from anywhere else.

## What it shows off

- instruments synthesised at start-up and encoded to the SPU's 4-bit ADPCM,
  uploaded through the SPU data FIFO
- ADSR envelopes, read back live from the SPU to drive the voice ring
- the hardware noise generator (hi-hats), pitch modulation (the lead's
  vibrato is a silent 6 Hz voice modulating it), stereo panning and the
  reverb unit (self-tuned room)
- the SPU capture buffers: voice 1 and 3 output, read back by DMA, drawn as
  oscilloscopes
- GPU lines and polylines, VRAM-to-VRAM copies for feedback trails, fills,
  additive and subtractive blending

## Controls

| Pad | Action |
| --- | --- |
| left stick | play the lead: direction picks the note, distance the volume |
| right stick | X: pan arp/pad/lead, Y: reverb depth |
| ✕ ○ □ △ R1 | mute drums, bass, arp, pad, lead |
| L1 | lead waveform (saw, square, organ, sine) |
| L2 | vibrato on/off |
| R2 | new melody |
| D-pad | ◀ ▶ tempo, ▲ ▼ key |
| Select | hi-hat noise colour |
| Start | pause |

The sticks need analog mode: press Analog (F2 in the browser, or the
toolbar button); on phones the on-screen sticks appear then.

Built with the other demos: see [../README.md](../README.md).
