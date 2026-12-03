//! Full boot-path tests using the bundled OpenBIOS (MIT, from PCSX-Redux).

use ps1wasm_cli::testkit::{bootable_disc, demo_exe, host::openbios, DEMO_PIXELS};
use ps1wasm_core::disc::{Disc, MemReader};
use ps1wasm_core::Psx;

fn check_demo_screen(p: &Psx) {
    let mut buf = vec![];
    let (w, h) = p.render(&mut buf);
    assert_eq!((w, h), (320, 240));
    for ((x, y), rgb) in DEMO_PIXELS {
        let i = (y * w as usize + x) * 4;
        let got = ((buf[i] as u32) << 16) | ((buf[i + 1] as u32) << 8) | buf[i + 2] as u32;
        assert_eq!(got, rgb, "pixel ({},{})", x, y);
    }
}

#[test]
fn openbios_kernel_boots() {
    let bios = openbios();
    let mut p = Psx::new();
    p.load_bios(&bios).unwrap();
    for _ in 0..120 {
        p.run_frame();
    }
    assert!(p.tty.contains("OpenBios"), "tty: {}", p.tty);
    assert!(p.tty.contains("KERNEL SETUP!"));
    assert_eq!(p.bus.unhandled_io, 0);
}

#[test]
fn exe_sideloaded_after_bios_runs() {
    let bios = openbios();
    let mut p = Psx::new();
    p.load_bios(&bios).unwrap();
    p.load_exe_after_bios(&demo_exe()).unwrap();
    for _ in 0..300 {
        p.run_frame();
    }
    check_demo_screen(&p);
}

#[test]
fn boots_from_cd_through_iso9660_and_system_cnf() {
    let bios = openbios();
    let raw = bootable_disc(&demo_exe());
    let n = raw.len() as u64;
    let mut p = Psx::new();
    p.load_bios(&bios).unwrap();
    p.insert_disc(Disc::from_single(n, true, Box::new(MemReader(vec![raw]))).unwrap());
    for _ in 0..800 {
        p.run_frame();
    }
    assert!(p.tty.contains("BOOT =\tcdrom:\\PSX.EXE;1"), "SYSTEM.CNF parsed: {}", p.tty);
    assert!(p.tty.contains("Execute !"));
    check_demo_screen(&p);
}

#[test]
fn boots_the_same_disc_from_chd_pbp_and_ecm() {
    let raw = bootable_disc(&demo_exe());
    let discs = [
        ("chd", ps1wasm_formats::open_chd(ps1wasm_formats::make::chd(&[(&raw, false, 0)])).unwrap()),
        ("pbp", ps1wasm_formats::open_pbp(std::rc::Rc::new(ps1wasm_formats::make::pbp(&[&raw])), 0).unwrap()),
        ("ecm", {
            let bin = ps1wasm_formats::unecm(&ps1wasm_formats::make::ecm(&raw)).unwrap();
            assert_eq!(bin, raw);
            let n = bin.len() as u64;
            Disc::from_single(n, true, Box::new(MemReader(vec![bin]))).unwrap()
        }),
    ];
    for (name, disc) in discs {
        let mut p = Psx::new();
        p.load_bios(&openbios()).unwrap();
        p.insert_disc(disc);
        for _ in 0..800 {
            p.run_frame();
        }
        assert!(p.tty.contains("Execute !"), "{}: {}", name, p.tty);
        check_demo_screen(&p);
    }
}
