//! Untrusted files: whatever a user drops into the page (cue sheets, CHD,
//! PBP, ECM, EXE, save states, memory cards), the loaders must answer with
//! an error, never a panic. Valid files are mutated (bit flips, truncation,
//! garbage tails, spliced chunks) and fed to every loader; discs that do
//! open are read all over and briefly run.

use ps1wasm_cli::testkit::{bootable_disc, demo_exe};
use ps1wasm_core::disc::{CueSheet, Disc, MemReader, SECTOR_SIZE};
use ps1wasm_core::Psx;
use ps1wasm_formats::make;
use std::rc::Rc;

struct Rng(u64);

/// FUZZ_SEED picks another stream of inputs (FUZZ_ROUNDS sets how many).
fn seed(base: u64) -> u64 {
    base ^ std::env::var("FUZZ_SEED").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { self.next() as usize % n }
    }
}

fn mutate(r: &mut Rng, v: &[u8]) -> Vec<u8> {
    let mut v = v.to_vec();
    match r.next() % 6 {
        0 => {
            // flip a few bytes, biased to the header
            for _ in 0..1 + r.below(8) {
                let n = v.len().min(if r.next().is_multiple_of(2) { 256 } else { usize::MAX });
                if n > 0 {
                    let i = r.below(n);
                    v[i] ^= 1 << (r.next() % 8);
                }
            }
        }
        1 => v.truncate(r.below(v.len() + 1)),
        2 => v.extend((0..r.below(4096)).map(|_| r.next() as u8)),
        3 => {
            // overwrite a chunk with garbage or extremes
            if !v.is_empty() {
                let at = r.below(v.len());
                let fill = [0u8, 0xFF, r.next() as u8][r.below(3)];
                for b in v.iter_mut().skip(at).take(1 + r.below(64)) {
                    *b = fill;
                }
            }
        }
        4 => {
            // a 32-bit field set to an extreme (sizes, offsets, counts)
            if v.len() >= 4 {
                let i = r.below(v.len().min(512) - 3);
                let x: u32 = [0, 1, 0x7FFF_FFFF, 0xFFFF_FFFF, 0x8000_0000, r.next()][r.below(6)];
                v[i..i + 4].copy_from_slice(&x.to_le_bytes());
            }
        }
        _ => v = (0..r.below(8192)).map(|_| r.next() as u8).collect(),
    }
    v
}

/// Read sectors all over a disc and run it a moment.
fn exercise(disc: Disc) {
    let mut d = disc;
    let mut buf = [0u8; SECTOR_SIZE];
    for abs in [0u32, 1, 150, 166, 1000, 100_000, u32::MAX / 2, u32::MAX] {
        let _ = d.read_sector(abs, &mut buf);
    }
    let mut p = Psx::new();
    p.insert_disc(d);
    p.load_exe_now(&demo_exe()).unwrap();
    for _ in 0..3 {
        p.run_frame();
    }
}

#[test]
fn hostile_files_are_rejected_without_panicking() {
    let exe = demo_exe();
    let bin = bootable_disc(&exe);
    let chd = make::chd(&[(&bin, false, 0)]);
    let pbp = make::pbp(&[&bin, &bin]);
    let ecm = make::ecm(&bin);
    let state = {
        let mut p = Psx::new();
        p.load_exe_now(&exe).unwrap();
        p.run_frame();
        p.save_state()
    };
    let cue = b"FILE \"a.bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    PREGAP 00:02:00\n    INDEX 00 00:10:00\n    INDEX 01 00:12:00\n".to_vec();
    let mut r = Rng(seed(0x5EED_1234_ABCD));
    let rounds: usize = std::env::var("FUZZ_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(150);
    for round in 0..rounds {
        // cue sheets, with any sizes
        let text = String::from_utf8_lossy(&mutate(&mut r, &cue)).into_owned();
        if let Ok(sheet) = CueSheet::parse(&text) {
            let sizes: Vec<u64> = sheet.files.iter().map(|_| [0u64, 1, 2352, bin.len() as u64, 1 << 40][r.below(5)]).collect();
            if let Ok(d) = Disc::from_cue(&sheet, &sizes, Box::new(MemReader(vec![bin.clone(); sizes.len()]))) {
                exercise(d);
            }
        }
        // raw images of any size
        let raw = mutate(&mut r, &bin);
        if let Ok(d) = Disc::from_single(raw.len() as u64, r.next().is_multiple_of(2), Box::new(MemReader(vec![raw]))) {
            exercise(d);
        }
        // containers
        if let Ok(d) = ps1wasm_formats::open_chd(mutate(&mut r, &chd)) {
            exercise(d);
        }
        let p = Rc::new(mutate(&mut r, &pbp));
        if let Ok(n) = ps1wasm_formats::pbp_disc_count(&p) {
            for k in 0..n.min(3) + 1 {
                if let Ok(d) = ps1wasm_formats::open_pbp(p.clone(), k) {
                    exercise(d);
                }
            }
        }
        if let Ok(b) = ps1wasm_formats::unecm(&mutate(&mut r, &ecm)) {
            if let Ok(d) = Disc::from_single(b.len() as u64, true, Box::new(MemReader(vec![b]))) {
                exercise(d);
            }
        }
        // programs, states, cards
        let e = mutate(&mut r, &exe);
        let _ = ps1wasm_core::parse_exe(&e);
        let mut m = Psx::new();
        if m.load_exe_now(&e).is_ok() && round.is_multiple_of(10) {
            m.run_frame();
        }
        let mut m = Psx::new();
        if m.load_state(&mutate(&mut r, &state)).is_ok() {
            m.run_frame();
        }
        m.set_memcard(0, mutate(&mut r, &[0u8; 128 * 1024]));
        m.set_memcard(1, (0..r.below(300_000)).map(|_| r.next() as u8).collect());
        m.run_frame();
    }
}

/// Save states from several kinds of moment (a program drawing, a disc
/// booting and reading, the MDEC decoding), damaged anywhere: rejected, or
/// loaded and run without a panic.
#[test]
fn damaged_save_states_never_panic() {
    let exe = demo_exe();
    let mut states = vec![];
    let mut p = Psx::new();
    p.load_exe_now(&exe).unwrap();
    for _ in 0..30 {
        p.run_frame();
    }
    states.push(p.save_state());
    // a disc booting through the BIOS-less loader, CD reading
    let bin = bootable_disc(&exe);
    let mut p = Psx::new();
    p.insert_disc(Disc::from_single(bin.len() as u64, true, Box::new(MemReader(vec![bin.clone()]))).unwrap());
    p.load_exe_now(&exe).unwrap();
    p.bus.write(0x1F80_1800, 0, ps1wasm_core::bus::Size::Byte);
    p.bus.write(0x1F80_1802, 0x00, ps1wasm_core::bus::Size::Byte);
    p.bus.write(0x1F80_1802, 0x02, ps1wasm_core::bus::Size::Byte);
    p.bus.write(0x1F80_1802, 0x00, ps1wasm_core::bus::Size::Byte);
    p.bus.write(0x1F80_1801, 0x02, ps1wasm_core::bus::Size::Byte); // Setloc
    for _ in 0..5 {
        p.run_frame();
    }
    p.bus.write(0x1F80_1801, 0x06, ps1wasm_core::bus::Size::Byte); // ReadN
    for _ in 0..20 {
        p.run_frame();
    }
    states.push(p.save_state());
    let mut r = Rng(seed(0xD15C_0BAD));
    let rounds: usize = std::env::var("FUZZ_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(150);
    for round in 0..rounds {
        let base = &states[round % states.len()];
        let mut v = base.clone();
        let _ = base;
        // a few flips, mostly just after a device's section tag (the
        // registers and positions), sometimes anywhere
        let tags: Vec<usize> = [b"CPU ", b"BUS ", b"CDRM", b"DMA ", b"GPU ", b"GTE ", b"IRQ ", b"MDEC", b"SIO0", b"SIO1", b"SPU ", b"TMRS", b"MDC5"]
            .iter()
            .flat_map(|t| v.windows(4).position(|w| w == *t))
            // and just past the bulk images some sections start with (RAM,
            // VRAM, SPU RAM), where their registers are
            .flat_map(|t| [t, t + 8 + (2 << 20), t + 8 + (1 << 20), t + 8 + (512 << 10), t + 8 + (1 << 10)])
            .filter(|&t| t + 8 < v.len())
            .collect();
        for _ in 0..1 + r.below(6) {
            let i = if r.next().is_multiple_of(4) || tags.is_empty() {
                r.below(v.len())
            } else {
                let t = tags[r.below(tags.len())] + 4;
                // skip the bulk images that follow some tags (RAM, VRAM)
                let window = if r.next().is_multiple_of(2) { 64 } else { 4096 };
                (t + r.below(window)).min(v.len() - 1)
            };
            v[i] ^= 1 << (r.next() % 8);
            if r.next().is_multiple_of(4) && i + 4 <= v.len() {
                let x: u32 = [0, 0xFFFF_FFFF, 0x8000_0000, 0x7FFF_FFFF, r.next()][r.below(5)];
                v[i..i + 4].copy_from_slice(&x.to_le_bytes());
            }
        }
        let mut m = Psx::new();
        m.insert_disc(Disc::from_single(bin.len() as u64, true, Box::new(MemReader(vec![bin.clone()]))).unwrap());
        if m.load_state(&v).is_ok() {
            for _ in 0..2 {
                m.run_frame();
            }
            let mut buf = vec![];
            m.render(&mut buf);
        }
    }
}
