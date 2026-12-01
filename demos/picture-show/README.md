# Picture Show

Original procedural pictures and a looping video, decoded by the
PlayStation's MDEC — the motion decoder behind every FMV. Made for ps1wasm
to show what the other demos don't.

`build.rs` renders the art on the host (a Mandelbrot region with smooth
colouring, ray-traced spheres, ray-marched dunes at dusk and a 24-frame
tunnel flight) and compresses it with its own MDEC encoder: YCbCr 4:2:0,
8x8 DCT, zigzag quantisation and run-length codes, each picture squeezed to
a size budget by picking the quantiser scale.

## What it shows off

- MDEC decoding of quant/IDCT tables and bitstreams, fed by DMA0 and drained
  by DMA1 (output started first, as the hardware's small FIFOs require)
- 24-bit true-colour display — the GPU can't draw in it, only MDEC output
  fills it
- 640x480 interlaced hi-res
- the same picture decoded to 15 bits for comparison (banding), with a GPU
  info strip
- decoded video as a 15-bit texture on a warped grid of textured quads, with
  a CRT scanline overlay

## Controls

| Pad | Video | Gallery |
| --- | --- | --- |
| ✕ | to the gallery | back to the video |
| ◀ ▶ | speed | previous / next picture |
| △ | CRT scanlines | |
| ○ | screen warp | |
| □ | | 24-bit / 15-bit |
| Start | pause | |

Built with the other demos: see [../README.md](../README.md).
