//! Robustness: every entry point a program or a file can reach, fed random
//! or corrupted input, must never panic (a panic kills the emulator in the
//! browser). Failures report the seed; FUZZ_VERBOSE=1 prints backtraces and
//! FUZZ_SCALE=n runs n times more iterations.

use ps1wasm_core::bus::Size;
use ps1wasm_core::disc::{CueSheet, Disc, MemReader};
use ps1wasm_core::gpu::Gpu;
use ps1wasm_core::irq::Irq;
use ps1wasm_core::Psx;
use std::panic::{catch_unwind, AssertUnwindSafe};

struct R(u64);
impl R {
    fn n(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    fn r(&mut self, k: u32) -> u32 {
        self.n() % k
    }
}

fn run(name: &str, iters: u64, f: impl Fn(&mut R)) {
    let scale: u64 = std::env::var("FUZZ_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut fails = vec![];
    for seed in 1..=iters * scale {
        let mut r = R(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        if let Err(e) = catch_unwind(AssertUnwindSafe(|| f(&mut r))) {
            let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            fails.push(format!("seed {}: {}", seed, msg));
            if fails.len() > 5 {
                break;
            }
        }
    }
    if !fails.is_empty() {
        panic!("{}: {:#?}", name, fails);
    }
}

fn hook() {
    std::panic::set_hook(Box::new(|i| {
        if std::env::var("FUZZ_VERBOSE").is_ok() {
            eprintln!("{}\n{}", i, std::backtrace::Backtrace::force_capture());
        }
    }));
}

#[test]
fn gpu_random_commands() {
    hook();
    run("gpu", 60, |r| {
        let mut g = Gpu::new();
        let mut irq = Irq::default();
        for _ in 0..3000 {
            match r.r(10) {
                0 => g.gp1(r.n() & 0x3F00_00FF | (r.r(0x20) << 24), &mut irq),
                1 => g.gp1(r.n(), &mut irq),
                2..=6 => {
                    // a plausible command followed by random parameters
                    let op = r.r(256) << 24;
                    g.gp0(op | (r.n() & 0xFF_FFFF), &mut irq);
                    for _ in 0..r.r(16) {
                        let w = if r.r(3) == 0 { r.n() } else { r.n() & 0x03FF_03FF };
                        g.gp0(w, &mut irq);
                    }
                }
                7 => {
                    let _ = g.read_data();
                }
                8 => {
                    let _ = g.tick(r.r(5000), &mut irq);
                }
                _ => {
                    let mut out = vec![];
                    let _ = g.render_display(&mut out);
                }
            }
        }
    });
}

/// Random I/O traffic across every device, with DMA kicks and time passing.
#[test]
fn bus_random_io() {
    hook();
    run("bus", 25, |r| {
        let mut p = Psx::new();
        // a disc of random data so CD commands have something to read
        let data: Vec<u8> = (0..2352 * 64).map(|_| r.n() as u8).collect();
        let n = data.len() as u64;
        if let Ok(d) = Disc::from_single(n, true, Box::new(MemReader(vec![data]))) {
            p.insert_disc(d);
        }
        for _ in 0..4000 {
            let dev = [0x1000u32, 0x1040, 0x1070, 0x1080, 0x1100, 0x1800, 0x1810, 0x1820, 0x1C00, 0x1D80, 0x1DA0, 0x1E00][r.r(12) as usize];
            let addr = 0x1F80_0000 | (dev + r.r(0x80)) ;
            let size = [Size::Byte, Size::Half, Size::Word][r.r(3) as usize];
            let addr = addr & !(size as u32 - 1);
            match r.r(6) {
                0..=2 => p.bus.write(addr, r.n(), size),
                3 => {
                    let _ = p.bus.read(addr, size);
                }
                4 => {
                    // start a DMA channel with random set-up
                    let ch = r.r(7);
                    let base = 0x1F80_1080 + ch * 0x10;
                    p.bus.write(0x1F80_10F0, 0x0FFF_FFFF, Size::Word);
                    p.bus.write(base, r.n() & 0x1F_FFFC, Size::Word);
                    p.bus.write(base + 4, r.n() & 0x00FF_00FF, Size::Word);
                    p.bus.write(base + 8, r.n() | 0x0100_0000, Size::Word);
                }
                _ => {
                    p.bus.add_cycles(r.r(20000));
                    p.bus.sync();
                }
            }
        }
    });
}

#[test]
fn cpu_random_code() {
    hook();
    run("cpu", 50, |r| {
        let mut p = Psx::new();
        let mut exe = vec![0u8; 0x800];
        exe[0..8].copy_from_slice(b"PS-X EXE");
        exe[0x10..0x14].copy_from_slice(&0x8001_0000u32.to_le_bytes());
        exe[0x18..0x1C].copy_from_slice(&0x8001_0000u32.to_le_bytes());
        exe[0x1C..0x20].copy_from_slice(&0x1000u32.to_le_bytes());
        for _ in 0..0x400 {
            // bias towards COP0/COP2/loads/stores
            let w = match r.r(4) {
                0 => (r.r(64) << 26) | (r.n() & 0x03FF_FFFF),
                1 => (0x12 << 26) | (r.n() & 0x03FF_FFFF), // COP2
                2 => (0x10 << 26) | (r.n() & 0x03FF_FFFF), // COP0
                _ => r.n(),
            };
            exe.extend_from_slice(&w.to_le_bytes());
        }
        p.load_exe_now(&exe).unwrap();
        for _ in 0..20000 {
            p.step();
        }
    });
}

#[test]
fn save_state_corruption() {
    hook();
    let mut base = Psx::new();
    base.run_instructions(10_000);
    let good = base.save_state();
    run("state", 100, |r| {
        let mut s = good.clone();
        match r.r(3) {
            0 => {
                for _ in 0..1 + r.r(8) {
                    let i = r.r(s.len() as u32) as usize;
                    s[i] ^= 1 << r.r(8);
                }
            }
            1 => s.truncate(r.r(s.len() as u32) as usize),
            _ => {
                let i = r.r(s.len() as u32) as usize;
                for b in s.iter_mut().skip(i).take(64) {
                    *b = r.n() as u8;
                }
            }
        }
        let mut p = Psx::new();
        if p.load_state(&s).is_ok() {
            // a state that loads must also run and render
            p.run_instructions(20_000);
            let mut out = vec![];
            let _ = p.render(&mut out);
        }
    });
}

#[test]
fn cue_and_exe_parsing() {
    hook();
    run("cue/exe", 400, |r| {
        let words = ["FILE", "\"a.bin\"", "BINARY", "TRACK", "01", "02", "MODE2/2352", "AUDIO", "MODE1/2048", "INDEX", "00", "01", "00:00:00", "99:59:74", "00:02:00", "PREGAP", "\n", "\n", "x", "-1", "4294967295"];
        let text: String = (0..r.r(40)).map(|_| words[r.r(words.len() as u32) as usize]).collect::<Vec<_>>().join(" ");
        if let Ok(sheet) = CueSheet::parse(&text) {
            let sizes: Vec<u64> = sheet.files.iter().map(|_| [0u64, 1, 2352, 2352 * 300, u32::MAX as u64][r.r(5) as usize]).collect();
            let datas: Vec<Vec<u8>> = sizes.iter().map(|&s| vec![0; (s as usize).min(2352 * 300)]).collect();
            if let Ok(mut d) = Disc::from_cue(&sheet, &sizes, Box::new(MemReader(datas))) {
                let mut buf = [0u8; 2352];
                for _ in 0..20 {
                    let _ = d.read_sector(r.n() % 400_000, &mut buf);
                }
                let _ = d.region();
                let mut p = Psx::new();
                p.insert_disc(d);
                p.run_instructions(50_000);
            }
        }
        // EXE headers with random fields
        let mut exe = vec![0u8; 0x800 + r.r(0x2000) as usize];
        exe[0..8].copy_from_slice(b"PS-X EXE");
        for off in [0x10, 0x14, 0x18, 0x1C, 0x30, 0x34] {
            let v = if r.r(2) == 0 { r.n() } else { 0x8000_0000 | r.r(0x40_0000) };
            exe[off..off + 4].copy_from_slice(&v.to_le_bytes());
        }
        let mut p = Psx::new();
        if p.load_exe_now(&exe).is_ok() {
            p.run_instructions(1000);
        }
        let _ = p.load_exe_after_bios(&exe);
    });
}

#[test]
fn memcard_and_pad_traffic() {
    hook();
    run("sio", 60, |r| {
        let mut p = Psx::new();
        for _ in 0..3000 {
            match r.r(5) {
                0 => p.bus.write(0x1F80_104A, r.n() & 0xFFFF, Size::Half),
                1 => p.bus.write(0x1F80_1040, [0x01, 0x81, 0x42, 0x43, 0x44, 0x45, 0x4C, 0x4D, 0x52, 0x57, r.n() & 0xFF][r.r(11) as usize], Size::Byte),
                2 => {
                    let _ = p.bus.read(0x1F80_1040, Size::Byte);
                }
                3 => p.set_buttons(r.r(2) as usize, r.n() as u16),
                _ => {
                    p.bus.add_cycles(r.r(3000));
                    p.bus.sync();
                }
            }
        }
        let _ = p.memcard_take_dirty(0);
    });
}

#[test]
fn gte_random_commands() {
    hook();
    run("gte", 500, |r| {
        let mut g = ps1wasm_core::gte::Gte::new();
        for _ in 0..200 {
            match r.r(3) {
                0 => g.write_data(r.r(32), r.n()),
                1 => g.write_ctrl(r.r(32), r.n()),
                _ => g.command(r.n() & 0x1FF_FFFF),
            }
            let _ = g.read_data(r.r(32));
            let _ = g.read_ctrl(r.r(32));
        }
    });
}

#[test]
fn mdec_random_streams() {
    hook();
    run("mdec", 200, |r| {
        let mut m = ps1wasm_core::mdec::Mdec::new();
        for _ in 0..3000 {
            match r.r(8) {
                0 => m.write_control(r.n()),
                1 => m.write_command((r.r(8) << 29) | (r.n() & 0x1FFF_FFFF)),
                2 | 3 => {
                    let _ = m.read_dma();
                }
                4 => {
                    let _ = m.read_data();
                }
                _ => m.write_command(r.n()),
            }
            let _ = m.status();
        }
    });
}

/// Regression: an ADPCM block at the last 8 bytes of SPU RAM read past the
/// end (blocks are 16 bytes, start addresses only 8-aligned); it wraps.
#[test]
fn spu_voice_at_the_end_of_ram_wraps() {
    let mut p = Psx::new();
    p.bus.write(0x1F80_1DAA, 0x8000, Size::Half); // SPU on
    p.bus.write(0x1F80_1C06, 0xFFFF, Size::Half); // voice 0 start = 0x7FFF8
    p.bus.write(0x1F80_1C00, 0x3FFF, Size::Half); // volume
    p.bus.write(0x1F80_1D88, 1, Size::Half); // key on
    for _ in 0..100 {
        p.bus.add_cycles(10_000);
        p.bus.sync();
    }
}

/// Regression: a runaway block DMA (BCR 0xFFFF x 0xFFFF words) froze the
/// emulator and overflowed the timing maths; it's capped, and time still
/// advances by the (capped) stall.
#[test]
fn runaway_block_dma_is_capped() {
    let mut p = Psx::new();
    let t0 = p.bus.now();
    p.bus.write(0x1F80_10F0, 0x0FFF_FFFF, Size::Word);
    p.bus.write(0x1F80_1080, 0, Size::Word); // MDEC in
    p.bus.write(0x1F80_1084, 0xFFFF_FFFF, Size::Word);
    p.bus.write(0x1F80_1088, 0x0100_0201, Size::Word); // block mode, from RAM
    p.bus.sync();
    let dt = p.bus.now() - t0;
    assert!(dt >= ps1wasm_core::bus::MAX_DMA_WORDS as u64, "stall of {} cycles", dt);
}

/// CD-ROM driven through its real protocol: parameters, then a command
/// byte (every opcode, random parameters), responses read back, time passing.
#[test]
fn cdrom_command_sequences() {
    hook();
    run("cdrom", 60, |r| {
        let mut p = Psx::new();
        let sectors = 50 + r.r(400) as usize;
        let data: Vec<u8> = (0..2352 * sectors).map(|_| r.n() as u8).collect();
        let n = data.len() as u64;
        if r.r(4) != 0 {
            p.insert_disc(Disc::from_single(n, true, Box::new(MemReader(vec![data]))).unwrap());
        }
        let w = |p: &mut Psx, reg: u32, v: u32| p.bus.write(0x1F80_1800 + reg, v, Size::Byte);
        for _ in 0..300 {
            w(&mut p, 0, 0);
            for _ in 0..r.r(8) {
                let v = if r.r(2) == 0 { r.r(0x80) } else { r.n() & 0xFF };
                w(&mut p, 2, v);
            }
            w(&mut p, 1, r.r(0x20) | if r.r(10) == 0 { r.n() & 0xE0 } else { 0 });
            for _ in 0..r.r(4) {
                p.bus.add_cycles(r.r(200_000));
                p.bus.sync();
                // acknowledge interrupts, read responses and data
                w(&mut p, 0, 1);
                let _ = p.bus.read(0x1F80_1803, Size::Byte);
                w(&mut p, 3, 0x1F);
                for _ in 0..r.r(16) {
                    let _ = p.bus.read(0x1F80_1801, Size::Byte);
                }
                w(&mut p, 0, 0);
                w(&mut p, 3, if r.r(2) == 0 { 0x80 } else { 0 }); // request data
                for _ in 0..r.r(64) {
                    let _ = p.bus.read(0x1F80_1802, Size::Byte);
                }
            }
            if r.r(30) == 0 {
                p.bus.cdrom.eject();
            }
        }
    });
}
