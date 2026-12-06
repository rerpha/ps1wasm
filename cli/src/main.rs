//! ps1wasm-run: headless emulator runner for automated testing.
//!
//!   ps1wasm-run [--bios BIOS] [--exe FILE | --cue FILE | --bin FILE (.bin/.iso/.chd/.pbp/.ecm)] [--frames N]
//!           [--vram OUT.png] [--screen OUT.png] [--compare-vram REF.png [--region X,Y,W,H] [--diff OUT.png]]
//!           [--pixel X,Y[;X,Y...]] [--peek ADDR:WORDS] [--trace-cd]
//!           [--input MASK@FROM-TO[;...]] [--screen-every N --screen-prefix PATH] [--wav OUT.wav]
//!           [--profile OUT.txt] [--swap-at FRAME]
//!
//! --input holds pad-1 buttons (MASK as hex, 1 = pressed, digital-pad bit
//! order) during frames FROM..TO; --screen-every saves PATH-<frame>.png;
//! --profile writes "PC cycles" lines for the second half of the run;
//! --swap-at opens the drive lid at FRAME and closes it on the same disc
//! two seconds later.
//!
//! Without --bios the bundled OpenBIOS is used. Prints BIOS TTY output to
//! stdout. Exit code 1 if --compare-vram differs.

use ps1wasm_core::disc::{CueSheet, Disc, MemReader};
use ps1wasm_core::gpu::{VRAM_H, VRAM_W};
use ps1wasm_cli::testkit::host;
use ps1wasm_core::Psx;
use std::path::Path;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn save_png(path: &str, w: u32, h: u32, rgba: &[u8]) {
    let f = std::fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(rgba).unwrap();
}

/// VRAM as RGBA (15-bit -> 8-bit per channel, same expansion as ps1-tests' dumps).
fn vram_rgba(p: &Psx) -> Vec<u8> {
    let mut out = Vec::with_capacity(VRAM_W * VRAM_H * 4);
    for &px in &p.bus.gpu.vram {
        let c = |v: u16| ((v & 0x1F) << 3) as u8;
        out.extend_from_slice(&[c(px), c(px >> 5), c(px >> 10), 0xFF]);
    }
    out
}

/// Build a machine from the command line.
fn build(args: &[String]) -> Psx {
    let bios = match arg(args, "--bios") {
        Some(path) => std::fs::read(&path).expect("read bios"),
        None => host::openbios(),
    };
    let mut p = Psx::new();
    p.load_bios(&bios).expect("bad bios");
    if let Some(exe) = arg(args, "--exe") {
        p.load_exe_after_bios(&std::fs::read(&exe).expect("read exe")).expect("bad exe");
    }
    if let Some(disc) = disc(args) {
        p.insert_disc(disc);
    }
    p
}

/// The disc given with --cue or --bin.
fn disc(args: &[String]) -> Option<Disc> {
    if let Some(cue) = arg(args, "--cue") {
        let text = std::fs::read_to_string(&cue).expect("read cue");
        let sheet = CueSheet::parse(&text).expect("parse cue");
        let dir = Path::new(&cue).parent().unwrap().to_path_buf();
        let datas: Vec<Vec<u8>> = sheet.files.iter().map(|f| std::fs::read(dir.join(f)).expect("read bin")).collect();
        let sizes: Vec<u64> = datas.iter().map(|d| d.len() as u64).collect();
        let mut disc = Disc::from_cue(&sheet, &sizes, Box::new(MemReader(datas))).expect("disc");
        // LibCrypt subchannel data next to the cue sheet, if any
        if let Ok(sbi) = std::fs::read(Path::new(&cue).with_extension("sbi")) {
            let n = disc.load_sbi(&sbi).expect("bad .sbi file");
            eprintln!("[ps1wasm-run] {} LibCrypt sectors from the .sbi file", n);
        }
        return Some(disc);
    }
    let bin = arg(args, "--bin")?;
    let mut data = std::fs::read(&bin).expect("read bin");
    let lower = bin.to_lowercase();
    if lower.ends_with(".chd") {
        return Some(ps1wasm_formats::open_chd(data).expect("CHD"));
    }
    if lower.ends_with(".pbp") {
        return Some(ps1wasm_formats::open_pbp(std::rc::Rc::new(data), 0).expect("PBP"));
    }
    if lower.ends_with(".ecm") {
        data = ps1wasm_formats::unecm(&data).expect("ECM");
    }
    let n = data.len() as u64;
    Some(Disc::from_single(n, n.is_multiple_of(2352), Box::new(MemReader(vec![data]))).expect("disc"))
}

/// Run `frames` frames. If `fill` is given and an EXE was supplied, VRAM is
/// filled with that value at the moment the EXE starts (after BIOS init), so
/// the pixels the program writes can be told apart from leftover memory.
fn run(args: &[String], p: &mut Psx, frames: u32, fill: Option<u16>, echo: bool) {
    let entry = arg(args, "--exe").map(|e| ps1wasm_core::parse_exe(&std::fs::read(e).unwrap()).unwrap().pc);
    let start = p.bus.gpu.frame_count;
    let mut printed = 0;
    if let (Some(fill), Some(entry)) = (fill, entry) {
        let limit = p.bus.cycles + 33_868_800 * 60;
        while p.cpu.current_pc != entry && p.bus.cycles < limit {
            p.step();
        }
        if std::env::var("PSX_DEBUG").is_ok() {
            eprintln!("[run] entry {:08x} reached={} at cycle {}", entry, p.cpu.current_pc == entry, p.bus.cycles);
        }
        p.bus.gpu.vram.fill(fill);
    }
    let inputs: Vec<(u16, u64, u64)> = arg(args, "--input")
        .map(|spec| {
            spec.split(';')
                .map(|item| {
                    let (mask, range) = item.split_once('@').expect("--input MASK@FROM-TO");
                    let (a, b) = range.split_once('-').expect("--input MASK@FROM-TO");
                    (u16::from_str_radix(mask.trim_start_matches("0x"), 16).expect("hex mask"), a.parse().unwrap(), b.parse().unwrap())
                })
                .collect()
        })
        .unwrap_or_default();
    let every: Option<u64> = arg(args, "--screen-every").map(|n| n.parse().unwrap());
    let prefix = arg(args, "--screen-prefix").unwrap_or_else(|| "frame".into());
    let mut profile: Option<std::collections::HashMap<u32, u64>> = arg(args, "--profile").map(|_| Default::default());
    let swap: Option<u64> = arg(args, "--swap-at").map(|f| f.parse().expect("--swap-at FRAME"));
    let wav = arg(args, "--wav");
    let mut audio: Vec<i16> = vec![];
    while p.bus.gpu.frame_count - start < frames as u64 {
        let n = p.bus.gpu.frame_count - start;
        if let Some(f) = swap {
            if n == f {
                p.open_lid();
            } else if n == f + 120 {
                p.close_lid(disc(args).expect("--swap-at needs --cue or --bin"));
            }
        }
        if !inputs.is_empty() {
            let mask = inputs.iter().filter(|(_, a, b)| (*a..=*b).contains(&n)).fold(0, |m, (k, _, _)| m | k);
            p.set_buttons(0, mask);
        }
        if let (Some(h), true) = (profile.as_mut(), n >= frames as u64 / 2) {
            // cycles spent per instruction address, for one frame
            let f0 = p.bus.gpu.frame_count;
            while p.bus.gpu.frame_count == f0 {
                let (pc, c0) = (p.cpu.pc, p.bus.cycles);
                p.step();
                *h.entry(pc).or_default() += p.bus.cycles - c0;
            }
        } else {
            p.run_frame();
        }
        if wav.is_some() {
            p.take_audio(&mut audio);
        }
        if let Some(e) = every {
            if n > 0 && n.is_multiple_of(e) {
                let mut buf = vec![];
                let (w, h) = p.render(&mut buf);
                save_png(&format!("{}-{:05}.png", prefix, n), w, h, &buf);
            }
        }
        if echo && p.tty.len() > printed {
            print!("{}", &p.tty[printed..]);
            printed = p.tty.len();
        }
    }
    if let Some(path) = wav {
        write_wav(&path, &audio);
    }
    if let (Some(h), Some(path)) = (profile, arg(args, "--profile")) {
        write_profile(&path, &h);
    }
}

fn write_profile(path: &str, h: &std::collections::HashMap<u32, u64>) {
    let mut v: Vec<_> = h.iter().collect();
    v.sort();
    let text: String = v.iter().map(|(pc, n)| format!("{:08x} {}\n", pc, n)).collect();
    std::fs::write(path, text).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let frames: u32 = arg(&args, "--frames").map(|f| f.parse().unwrap()).unwrap_or(300);
    let compare = arg(&args, "--compare-vram").is_some();
    let mut p = build(&args);

    if args.iter().any(|a| a == "--trace-cd") {
        p.bus.cdrom.trace = true;
    }
    run(&args, &mut p, frames, if compare { Some(0x0000) } else { None }, true);
    eprintln!(
        "[ps1wasm-run] {} frames, {} instructions, pc={:08x}, unmapped accesses={}",
        frames, p.cpu.instructions, p.cpu.pc, p.bus.unhandled_io
    );

    if let Some(spec) = arg(&args, "--peek") {
        // --peek ADDR:WORDS (hex address)
        let (a, n) = spec.split_once(':').expect("--peek ADDR:WORDS");
        let a = u32::from_str_radix(a.trim_start_matches("0x"), 16).expect("hex address");
        let n: u32 = n.parse().expect("word count");
        for k in 0..n {
            if k % 8 == 0 {
                print!("\n{:08x}:", a + 4 * k);
            }
            print!(" {:08x}", p.bus.read(a + 4 * k, ps1wasm_core::bus::Size::Word));
        }
        println!();
    }
    // --pixel X,Y[;X,Y...] prints display pixels as RGB
    if let Some(spec) = arg(&args, "--pixel") {
        let mut buf = vec![];
        let (w, _h) = p.render(&mut buf);
        for pt in spec.split(';') {
            let (x, y) = pt.split_once(',').expect("--pixel X,Y");
            let (x, y): (usize, usize) = (x.parse().unwrap(), y.parse().unwrap());
            let i = (y * w as usize + x) * 4;
            println!("pixel {},{} = {:02x}{:02x}{:02x}", x, y, buf[i], buf[i + 1], buf[i + 2]);
        }
    }
    if let Some(out) = arg(&args, "--screen") {
        let mut buf = vec![];
        let (w, h) = p.render(&mut buf);
        save_png(&out, w, h, &buf);
    }
    let vram = vram_rgba(&p);
    if let Some(out) = arg(&args, "--vram") {
        save_png(&out, VRAM_W as u32, VRAM_H as u32, &vram);
    }
    if let Some(r) = arg(&args, "--compare-vram") {
        let (w, h, refpx) = host::load_png(Path::new(&r)).expect("read reference png");
        assert_eq!((w, h), (VRAM_W, VRAM_H), "reference must be a full 1024x512 VRAM dump");
        // Second run with VRAM pre-filled white: pixels identical in both runs
        // were written by the program; everything else is leftover memory and
        // is excluded (hardware dumps contain arbitrary prior VRAM contents).
        let mut q = build(&args);
        run(&args, &mut q, frames, Some(0x7FFF), false);
        let mut written: Vec<bool> = p.bus.gpu.vram.iter().zip(&q.bus.gpu.vram).map(|(a, b)| a == b).collect();
        // --region X,Y,W,H restricts the comparison to a rectangle
        if let Some(r) = arg(&args, "--region") {
            let v: Vec<usize> = r.split(',').map(|n| n.parse().expect("--region X,Y,W,H")).collect();
            for (k, w) in written.iter_mut().enumerate() {
                let (x, y) = (k % VRAM_W, k / VRAM_W);
                *w &= x >= v[0] && x < v[0] + v[2] && y >= v[1] && y < v[1] + v[3];
            }
        }
        let n_written = written.iter().filter(|&&w| w).count();
        let mut diff = 0usize;
        let mut max_err = 0i32;
        let mut hist = [0usize; 4]; // max channel error 1, 2, 3-7, 8+
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        let mut samples = vec![];
        let mut diff_img = vram.clone();
        for k in 0..VRAM_W * VRAM_H {
            let a = &vram[4 * k..4 * k + 3];
            let b = &refpx[k];
            // compare written pixels at 5-bit precision
            if written[k] && a.iter().zip(b).any(|(x, y)| (x >> 3) != (y >> 3)) {
                diff += 1;
                let mut e = 0;
                for c in 0..3 {
                    e = e.max(((a[c] >> 3) as i32 - (b[c] >> 3) as i32).abs());
                }
                max_err = max_err.max(e);
                hist[match e { 1 => 0, 2 => 1, 3..=7 => 2, _ => 3 }] += 1;
                let (x, y) = (k % VRAM_W, k / VRAM_W);
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
                if samples.len() < 8 {
                    samples.push(format!("({},{}) ours {:?} ref {:?}", x, y, [a[0] >> 3, a[1] >> 3, a[2] >> 3], [b[0] >> 3, b[1] >> 3, b[2] >> 3]));
                }
                diff_img[4 * k..4 * k + 4].copy_from_slice(&[255, 0, 255, 255]);
            }
        }
        if diff > 0 {
            println!("[compare] error histogram: 1:{} 2:{} 3-7:{} 8+:{}", hist[0], hist[1], hist[2], hist[3]);
            println!("[compare] differences within x {}..={} y {}..={}", x0, x1, y0, y1);
            for s in &samples {
                println!("[compare]   {}", s);
            }
            if let Some(out) = arg(&args, "--diff") {
                save_png(&out, VRAM_W as u32, VRAM_H as u32, &diff_img);
            }
        }
        println!(
            "[compare] {} of {} program-written pixels differ ({:.3}%), max channel error {} (5-bit units)",
            diff, n_written, diff as f64 * 100.0 / n_written.max(1) as f64, max_err
        );
        if diff > 0 {
            std::process::exit(1);
        }
    }
}

/// 44.1 kHz stereo 16-bit WAV of the SPU's output (--wav FILE).
fn write_wav(path: &str, samples: &[i16]) {
    let data = samples.len() as u32 * 2;
    let mut w = Vec::with_capacity(44 + data as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&44_100u32.to_le_bytes());
    w.extend_from_slice(&(44_100u32 * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        w.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, w).unwrap();
}
