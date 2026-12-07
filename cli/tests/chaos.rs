//! Chaos: random writes and reads all over the I/O space (GPU, DMA,
//! CD-ROM, SPU, MDEC, timers, pads, interrupts, expansion) while the
//! machine runs. Whatever a program does, the emulator must not panic or
//! hang.

use ps1wasm_cli::testkit::{bootable_disc, demo_exe};
use ps1wasm_core::bus::Size;
use ps1wasm_core::disc::{Disc, MemReader};
use ps1wasm_core::Psx;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.next() as usize % v.len()]
    }
}

/// Interesting register addresses: every device's ports.
fn ports() -> Vec<u32> {
    let mut v = vec![];
    v.extend((0x1F80_1000..0x1F80_1024).step_by(4)); // memory control
    v.extend((0x1F80_1040..0x1F80_1060).step_by(2)); // pads, SIO1
    v.extend([0x1F80_1060, 0x1F80_1070, 0x1F80_1074]); // RAM size, IRQ
    v.extend((0x1F80_1080..0x1F80_1100).step_by(4)); // DMA
    v.extend((0x1F80_1100..0x1F80_1130).step_by(4)); // timers
    v.extend(0x1F80_1800..0x1F80_1804); // CD-ROM
    v.extend([0x1F80_1810, 0x1F80_1814, 0x1F80_1820, 0x1F80_1824]); // GPU, MDEC
    v.extend((0x1F80_1C00..0x1F80_1E00).step_by(2)); // SPU
    v.extend([0x1F00_0000, 0x1F80_2000, 0x1FA0_0000, 0xFFFE_0130]); // expansion, cache control
    v
}

/// Values that tend to find edges: zeros, all ones, sign bits, command
/// bytes, small counts.
fn value(r: &mut Rng) -> u32 {
    match r.next() % 8 {
        0 => 0,
        1 => 0xFFFF_FFFF,
        2 => r.next() & 0xFF,
        3 => (r.next() & 0xFF) << 24 | (r.next() & 0xFFFF),
        4 => 0x8000_0000 | r.next(),
        5 => r.next() & 0x1F_FFFF, // a RAM address
        6 => 1 << (r.next() % 32),
        _ => r.next() ^ (r.next() << 16),
    }
}

fn chaos(seed: u64, with_disc: bool) {
    let mut r = Rng(seed | 1);
    let mut p = Psx::new();
    if with_disc {
        let raw = bootable_disc(&demo_exe());
        let n = raw.len() as u64;
        p.insert_disc(Disc::from_single(n, true, Box::new(MemReader(vec![raw]))).unwrap());
    }
    p.load_exe_now(&demo_exe()).unwrap();
    let ports = ports();
    for round in 0..300u32 {
        for _ in 0..40 {
            let addr = r.pick(&ports);
            let size = r.pick(&[Size::Byte, Size::Half, Size::Word]);
            let addr = match size {
                Size::Word => addr & !3,
                Size::Half => addr & !1,
                Size::Byte => addr,
            };
            if r.next().is_multiple_of(3) {
                let _ = p.bus.read(addr, size);
            } else {
                p.bus.write(addr, value(&mut r), size);
            }
        }
        // sometimes a burst into one port (GP0 packets, MDEC data, FIFOs)
        if r.next().is_multiple_of(4) {
            let addr = r.pick(&[0x1F80_1810, 0x1F80_1820, 0x1F80_1802, 0x1F80_1DA8]);
            for _ in 0..r.next() % 64 {
                let size = if addr == 0x1F80_1802 { Size::Byte } else if addr == 0x1F80_1DA8 { Size::Half } else { Size::Word };
                p.bus.write(addr, value(&mut r), size);
            }
        }
        // a CD-ROM command with random parameters (index 0: params, command)
        if with_disc && r.next().is_multiple_of(3) {
            p.bus.write(0x1F80_1800, 0, Size::Byte);
            for _ in 0..r.next() % 6 {
                p.bus.write(0x1F80_1802, value(&mut r) & 0xFF, Size::Byte);
            }
            p.bus.write(0x1F80_1801, r.next() & 0x1F, Size::Byte);
        }
        // let the machine run a little (DMA, CD, GPU, SPU all ticking)
        for _ in 0..(r.next() % 20_000) {
            p.step();
        }
        if round.is_multiple_of(50) {
            let mut buf = vec![];
            p.render(&mut buf);
            let mut a = vec![];
            p.take_audio(&mut a);
            let s = p.save_state();
            p.load_state(&s).unwrap();
        }
    }
}

#[test]
fn random_io_never_panics() {
    let seeds: u64 = std::env::var("CHAOS_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(48);
    for seed in 1..=seeds {
        chaos(seed * 0x9E37_79B9, seed.is_multiple_of(2));
    }
}

/// Garbage as code: random words executed (every opcode, coprocessor ops,
/// exceptions, jumps anywhere), the devices ticking along. No panics.
#[test]
fn random_code_never_panics() {
    for seed in 1..=24u64 {
        let mut r = Rng(seed.wrapping_mul(0xA24B_AED4_963E_E407) | 1);
        let mut p = Psx::new();
        p.load_exe_now(&demo_exe()).unwrap();
        // 16 KiB of random instructions where the program would start
        let base = 0x8001_0000u32;
        for k in 0..4096 {
            p.bus.write(base + 4 * k, r.next() ^ (r.next() << 16), Size::Word);
        }
        p.cpu.set_pc(base);
        for _ in 0..200_000 {
            p.step();
        }
        let mut buf = vec![];
        p.render(&mut buf);
    }
}
