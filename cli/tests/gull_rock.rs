//! Gull Rock (demos/gull-rock): four chapters on one CD, booted through
//! OpenBIOS. The radio streams interleaved XA-ADPCM from the disc; the sea is
//! lit with the GPU mask bit; the dive and the flight are GTE 3D. The memory
//! card keeps the furthest chapter reached. The epilogue is a megademo:
//! six scenes in their video modes, a score driven by a timer interrupt.

use ps1wasm_cli::testkit::host;
use ps1wasm_core::bus::Size;
use ps1wasm_core::disc::{CueSheet, Disc, MemReader};
use ps1wasm_core::spu::Phase;
use ps1wasm_core::Psx;
use std::collections::HashSet;

const CROSS: u16 = 1 << 14;
const CIRCLE: u16 = 1 << 13;
const TRIANGLE: u16 = 1 << 12;
const LEFT: u16 = 1 << 7;

/// Boot the disc (with `card` in slot 1) to the title screen.
fn boot(card: Vec<u8>) -> Psx {
    let cue = host::disc("gull-rock").expect("the demo discs (needs Node.js)");
    let sheet = CueSheet::parse(&std::fs::read_to_string(&cue).unwrap()).unwrap();
    let bin = std::fs::read(cue.with_extension("bin")).unwrap();
    let n = bin.len() as u64;
    let mut p = Psx::new();
    p.load_bios(&host::openbios()).unwrap();
    p.set_memcard(0, card);
    p.insert_disc(Disc::from_cue(&sheet, &[n], Box::new(MemReader(vec![bin]))).unwrap());
    for _ in 0..1200 {
        p.run_frame();
        if p.tty.contains("Execute !") && brightness(&screen(&p), 0, 0, 320, 150) > 20.0 {
            break;
        }
    }
    frames(&mut p, 30);
    p
}

/// A formatted card, with our save at `chapter` if Some.
fn card(chapter: Option<u32>) -> Vec<u8> {
    let mut d = vec![0u8; 128 * 1024];
    let fix = |d: &mut [u8], f: usize| d[f * 128 + 127] = d[f * 128..f * 128 + 127].iter().fold(0, |a, &b| a ^ b);
    d[0] = b'M';
    d[1] = b'C';
    fix(&mut d, 0);
    for k in 1..16 {
        d[k * 128] = 0xA0;
        d[k * 128 + 8] = 0xFF;
        d[k * 128 + 9] = 0xFF;
        fix(&mut d, k);
    }
    if let Some(c) = chapter {
        let e = 128;
        d[e] = 0x51;
        d[e + 4..e + 8].copy_from_slice(&0x2000u32.to_le_bytes());
        d[e + 10..e + 30].copy_from_slice(b"BADEMO-00042GULLROCK");
        fix(&mut d, 1);
        let f = 64 * 128 + 2 * 128; // block 1, frame 2
        d[f..f + 4].copy_from_slice(b"GRK1");
        d[f + 4..f + 8].copy_from_slice(&c.to_le_bytes());
    }
    d
}

/// The chapter in our save on the card, if there is one.
fn saved_chapter(p: &Psx) -> Option<u32> {
    let d = p.memcard(0)?;
    let at = (1..16).find(|&b| d[b * 128] == 0x51 && &d[b * 128 + 10..b * 128 + 30] == b"BADEMO-00042GULLROCK")?;
    let f = &d[at * 64 * 128 + 2 * 128..];
    (&f[..4] == b"GRK1").then(|| u32::from_le_bytes([f[4], f[5], f[6], f[7]]))
}

/// Start chapter `k` (0-3) from the title, past its card. The card says
/// it's been reached, so the title offers it first.
fn chapter(k: u32) -> Psx {
    let mut p = boot(card(Some(k)));
    hold(&mut p, CROSS, 4);
    frames(&mut p, 60);
    hold(&mut p, CROSS, 4); // the chapter card
    frames(&mut p, 20);
    if k == 0 {
        // the radio loads its files from the disc and tunes in
        for _ in 0..600 {
            frames(&mut p, 2);
            if p.bus.cdrom.is_reading() && colours(&screen(&p)) > 400 {
                break;
            }
        }
    }
    p
}

fn frames(p: &mut Psx, n: u32) {
    for _ in 0..n {
        p.run_frame();
    }
}

fn hold(p: &mut Psx, mask: u16, n: u32) {
    p.set_buttons(0, mask);
    frames(p, n);
    p.set_buttons(0, 0);
}

fn screen(p: &Psx) -> Vec<[u8; 3]> {
    let mut buf = vec![];
    p.render(&mut buf);
    buf.chunks(4).map(|c| [c[0], c[1], c[2]]).collect()
}

fn colours(px: &[[u8; 3]]) -> usize {
    px.iter().collect::<HashSet<_>>().len()
}

/// Mean brightness of a screen rectangle.
fn brightness(px: &[[u8; 3]], x0: usize, y0: usize, x1: usize, y1: usize) -> f64 {
    let mut s = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            s += px[y * 320 + x].iter().map(|&v| v as u64).sum::<u64>();
        }
    }
    s as f64 / ((x1 - x0) * (y1 - y0) * 3) as f64
}

/// Caption-box pixels in a colour close to `rgb`.
fn caption_pixels(px: &[[u8; 3]], rgb: [u8; 3]) -> usize {
    px[212 * 320..].iter().filter(|c| (0..3).all(|k| c[k].abs_diff(rgb[k]) < 12)).count()
}

fn cd_volume(p: &mut Psx) -> u32 {
    p.bus.read(0x1F80_1DB0, Size::Half)
}

fn luma(p: &Psx, x0: usize, y0: usize, x1: usize, y1: usize) -> f64 {
    brightness(&screen(p), x0, y0, x1, y1)
}

fn mean(p: &Psx, y0: usize, y1: usize) -> [f64; 3] {
    let mut buf = vec![];
    let (w, _) = p.render(&mut buf);
    let mut s = [0f64; 3];
    for y in y0..y1 {
        for x in 0..w as usize {
            for (c, v) in s.iter_mut().enumerate() {
                *v += buf[(y * w as usize + x) * 4 + c] as f64;
            }
        }
    }
    s.map(|v| v / ((y1 - y0) * w as usize) as f64)
}

#[test]
fn the_title_saves_progress_to_the_card() {
    let mut p = boot(card(None));
    assert_eq!(saved_chapter(&p), None);
    hold(&mut p, CROSS, 4);
    frames(&mut p, 60);
    hold(&mut p, CROSS, 4);
    frames(&mut p, 30);
    assert_eq!(saved_chapter(&p), Some(0), "the save is made on starting a chapter");
}

// ---------------------------------------------------------------- chapter I

#[test]
fn boots_from_its_disc_and_tunes_the_xa_stream() {
    let mut p = chapter(0);
    assert!(p.tty.contains("BOOT =\tcdrom:\\PSX.EXE;1"), "SYSTEM.CNF read: {}", p.tty);
    assert!(colours(&screen(&p)) > 400, "the painted room, loaded from ROOM.IMG");
    hold(&mut p, CROSS, 4); // skip the introduction
    frames(&mut p, 30);
    // 1300 kHz is between stations: static, CD audio turned down
    assert!(p.bus.cdrom.is_reading(), "the XA stream is playing");
    assert!(cd_volume(&mut p) < 0x100, "no station at 1300 kHz");
    assert!(p.bus.cdrom.audio_queued() > 0, "XA-ADPCM sectors are being decoded");
    // to 1180 kHz: the hymn
    hold(&mut p, LEFT, 57);
    frames(&mut p, 60);
    assert!(cd_volume(&mut p) > 0x4000, "tuned in: the CD audio is mixed in");
    // the keeper's log lists it
    hold(&mut p, TRIANGLE, 4);
    frames(&mut p, 4);
    let log = screen(&p);
    hold(&mut p, TRIANGLE, 4);
    frames(&mut p, 4);
    assert!(brightness(&log, 16, 16, 304, 200) < brightness(&screen(&p), 16, 16, 304, 200), "the log darkens the room");
}

#[test]
fn chapter_one_plays_out() {
    let mut p = chapter(0);
    hold(&mut p, CROSS, 4);
    frames(&mut p, 20);
    hold(&mut p, LEFT, 150); // to the Morse at 810 kHz
    // copy the whole message: up to two passes of the 16 s loop
    let copied = [160, 255, 170];
    let mut done = false;
    for _ in 0..2200 / 20 {
        frames(&mut p, 20);
        if caption_pixels(&screen(&p), [255, 236, 180]) > 200 && caption_pixels(&screen(&p), copied) == 0 {
            done = true; // the "light the lamp" prompt
            break;
        }
    }
    assert!(done, "the distress call gets copied and the lamp prompt shows");
    let before = brightness(&screen(&p), 200, 14, 260, 50);
    hold(&mut p, CROSS, 4);
    frames(&mut p, 200);
    assert!(brightness(&screen(&p), 0, 0, 320, 240) < 20.0, "climbing the tower in the dark");
    frames(&mut p, 700);
    let mut lit = 0f64;
    for _ in 0..12 {
        frames(&mut p, 15);
        lit = lit.max(brightness(&screen(&p), 200, 14, 260, 50));
    }
    assert!(lit > before + 15.0, "the lamp burns and its beam sweeps round ({} -> {})", before, lit);
    // the trawler's answer on the same frequency, then X: on to chapter II
    // (the game saves on entering it)
    let mut next = false;
    for _ in 0..4000 / 40 {
        frames(&mut p, 36);
        hold(&mut p, CROSS, 4);
        if saved_chapter(&p) == Some(1) {
            next = true;
            break;
        }
    }
    assert!(next, "the Albatross answers and chapter II begins");
}

// ---------------------------------------------------------------- chapter II

#[test]
fn the_dark_sea_is_lit_only_round_the_boat() {
    let mut p = chapter(1);
    hold(&mut p, CROSS, 4); // the story pages
    frames(&mut p, 250);
    hold(&mut p, CROSS, 4); // to sea
    frames(&mut p, 70);
    let px = screen(&p);
    // the boat starts in the channel at x ~226, y ~150 on screen
    let lantern = brightness(&px, 206, 130, 246, 170);
    let dark = brightness(&px, 20, 40, 120, 120);
    assert!(lantern > dark * 3.0 && dark < 16.0, "lantern {} vs dark {}", lantern, dark);
}

// ---------------------------------------------------------------- chapter III

/// Wait for the dive's world to be built (its first picture).
fn dive() -> Psx {
    let mut p = chapter(2);
    for _ in 0..600 {
        frames(&mut p, 10);
        if luma(&p, 40, 30, 280, 200) > 5.0 {
            break;
        }
    }
    frames(&mut p, 30);
    p
}

#[test]
fn the_searchlight_lights_the_cliff() {
    let mut p = dive();
    hold(&mut p, CROSS, 4); // skip the introduction
    frames(&mut p, 10);
    hold(&mut p, CROSS, 300); // down into the dark (~300 m)
    hold(&mut p, LEFT, 40); // face the cliff
    frames(&mut p, 10);
    let lit = luma(&p, 120, 80, 200, 150);
    hold(&mut p, CIRCLE, 4); // lamp off
    frames(&mut p, 10);
    let dark = luma(&p, 120, 80, 200, 150);
    assert!(lit > dark * 3.0 && lit > 30.0, "lamp on {} vs off {}", lit, dark);
}

#[test]
fn the_dive_ends_with_the_surfacing() {
    let mut p = dive();
    hold(&mut p, CROSS, 4);
    frames(&mut p, 10);
    hold(&mut p, CROSS, 700); // to the floor
    // the creature comes, the dive ends (after ~25 s of it) and the Petrel
    // surfaces: the end card is text on black
    let mut ended = false;
    for _ in 0..300 {
        frames(&mut p, 30);
        if luma(&p, 0, 0, 320, 240) < 6.0 && luma(&p, 40, 86, 280, 112) > 8.0 {
            ended = true;
            break;
        }
    }
    assert!(ended, "the end card shows");
}

// ---------------------------------------------------------------- chapter IV

#[test]
fn dawn_sky_over_the_sea_and_the_first_delivery() {
    let mut p = chapter(3);
    frames(&mut p, 250); // the world is built, the titles start
    // a warm glow along the horizon, blue sea below it
    let (sky, sea) = (mean(&p, 92, 106), mean(&p, 170, 190));
    assert!(sky[0] > sky[2], "a warm dawn sky {:?}", sky);
    assert!(sea[2] > sea[0], "blue sea {:?}", sea);
    hold(&mut p, CROSS, 4);
    frames(&mut p, 10);
    // full throttle towards Gull Rock: the ring rings when flown through
    p.set_buttons(0, CROSS);
    let mut chimed = false;
    for _ in 0..60 {
        frames(&mut p, 10);
        if p.bus.spu.voices[2].phase != Phase::Off {
            chimed = true;
            break;
        }
    }
    assert!(chimed, "the delivery chime plays at Gull Rock");
}

// ---------------------------------------------------------------- chapter V

fn dream() -> Psx {
    let mut p = chapter(4);
    frames(&mut p, 200);
    p
}

fn next_scene(p: &mut Psx) {
    hold(p, CROSS, 4);
    frames(p, 60); // the change happens on the next 16th note
}

fn voices_on(p: &Psx) -> usize {
    p.bus.spu.voices.iter().filter(|v| v.phase != Phase::Off).count()
}

#[test]
fn six_scenes_in_their_video_modes() {
    let mut p = dream();
    let mut seen = vec![];
    for scene in 0..6 {
        if scene > 0 {
            next_scene(&mut p);
        }
        frames(&mut p, 90);
        let g = &p.bus.gpu;
        seen.push((g.interlace, g.depth24, colours(&screen(&p))));
    }
    // I-III and VI: 320x240, 15-bit
    for s in [0, 1, 2, 5] {
        assert_eq!((seen[s].0, seen[s].1), (false, false), "scene {}", s + 1);
        assert!(seen[s].2 > 40, "scene {} draws ({} colours)", s + 1, seen[s].2);
    }
    assert_eq!((seen[3].0, seen[3].1), (true, false), "the storm: 480 lines interlaced");
    assert_eq!((seen[4].0, seen[4].1), (true, true), "the memory: 24-bit");
    assert!(seen[4].2 > 1000, "an MDEC-decoded painting ({} colours)", seen[4].2);
    assert_eq!(p.bus.unhandled_io, 0);
}

#[test]
fn the_score_plays_from_the_timer_interrupt() {
    let mut p = dream();
    next_scene(&mut p); // the tide
    next_scene(&mut p); // the swarm: drums, bass, bells, lead
    let mut most = 0;
    for _ in 0..40 {
        frames(&mut p, 6);
        most = most.max(voices_on(&p));
    }
    assert!(most >= 12, "{} voices at once", most);
    // the lead is pitch-modulated by voice 22 (vibrato)
    assert_ne!(p.bus.spu.voices[22].phase, Phase::Off, "the vibrato oscillator runs");
    // time keeps going with the main loop busy: interrupts drive the music
    let before: Vec<u16> = p.bus.spu.voices.iter().map(|v| v.pitch).collect();
    frames(&mut p, 120);
    let after: Vec<u16> = p.bus.spu.voices.iter().map(|v| v.pitch).collect();
    assert_ne!(before, after, "notes change");
}

#[test]
fn after_the_dream_the_title_returns() {
    let mut p = dream();
    for _ in 0..5 {
        next_scene(&mut p);
    }
    next_scene(&mut p); // X in the last scene: the end
    frames(&mut p, 60);
    let g = &p.bus.gpu;
    assert!(!g.interlace && !g.depth24, "back to 320x240");
    assert!(brightness(&screen(&p), 0, 0, 320, 150) > 20.0, "the title's night sky");
    assert_eq!(saved_chapter(&p), Some(4));
}

// ---------------------------------------------------------------- extras

const R1: u16 = 1 << 11;
const SQUARE: u16 = 1 << 15;
const RIGHT: u16 = 1 << 5;
const DOWN: u16 = 1 << 6;
const SELECT: u16 = 1 << 0;
const START: u16 = 1 << 3;

/// Open extra `k` from the title (a fresh card: past chapter I's line, the
/// locked chapters are skipped).
fn extra(k: usize) -> Psx {
    let mut p = boot(card(None));
    for _ in 0..=k {
        hold(&mut p, DOWN, 4);
        frames(&mut p, 6);
    }
    hold(&mut p, CROSS, 4);
    frames(&mut p, 60);
    p
}

fn records() -> Psx {
    let mut p = extra(0);
    for _ in 0..600 {
        frames(&mut p, 2);
        if p.bus.cdrom.is_reading() {
            break;
        }
    }
    frames(&mut p, 120);
    p
}

fn music_box(analog: bool) -> Psx {
    let mut p = boot(card(None));
    p.bus.sio.ports[0].pad.analog = analog;
    for _ in 0..2 {
        hold(&mut p, DOWN, 4);
        frames(&mut p, 6);
    }
    hold(&mut p, CROSS, 4);
    frames(&mut p, 60);
    p
}

fn tap(p: &mut Psx, mask: u16) {
    hold(p, mask, 4);
    frames(p, 4);
}

fn hold_wait(p: &mut Psx, mask: u16) {
    hold(p, mask, 4);
    frames(p, 40);
}

fn screen_wh(p: &Psx) -> (u32, u32, Vec<[u8; 3]>) {
    let mut buf = vec![];
    let (w, h) = p.render(&mut buf);
    (w, h, buf.chunks(4).map(|c| [c[0], c[1], c[2]]).collect())
}

/// Mean loudness of the audio over `n` frames.
fn loudness(p: &mut Psx, n: u32) -> f64 {
    let (l, r) = levels(p, n);
    (l + r) / 2.0
}

/// Mean absolute level of each channel over `n` frames.
fn levels(p: &mut Psx, n: u32) -> (f64, f64) {
    let mut a = vec![];
    p.take_audio(&mut a);
    a.clear();
    frames(p, n);
    p.take_audio(&mut a);
    let (mut l, mut r) = (0f64, 0f64);
    for s in a.chunks(2) {
        l += (s[0] as f64).abs();
        r += (s[1] as f64).abs();
    }
    let k = (a.len() / 2).max(1) as f64;
    (l / k, r / k)
}

#[test]
fn select_and_start_leave_an_extra() {
    let mut p = extra(1);
    hold(&mut p, SELECT | START, 6);
    frames(&mut p, 60);
    assert!(brightness(&screen(&p), 0, 0, 320, 150) > 20.0, "the title's night sky");
    assert!(!p.bus.gpu.depth24);
}

#[test]
fn records_plays_the_audio_tracks_with_a_live_spectrum() {
    let mut p = records();
    assert!(p.bus.cdrom.is_reading(), "CD-DA is playing");
    assert!(loudness(&mut p, 30) > 300.0, "the music reaches the SPU's output");
    // spectrum bars: green and red in the display's lower half
    let px = screen(&p);
    let bars = (52..84).flat_map(|y| (12..120).map(move |x| (x, y))).filter(|&(x, y)| {
        let [r, g, b] = px[y * 320 + x];
        (g > 150 && r < 120 && b < 120) || (r > 150 && g < 120)
    });
    assert!(bars.count() > 60, "the spectrum analyser shows the music");
    // R1: the next track (its playlist line lights up)
    hold_wait(&mut p, R1);
    let px = screen(&p);
    let row = |k: usize| px[(126 + 20 + k * 12 + 2) * 320 + 200];
    assert!(row(1)[2] > row(0)[2] + 40, "track 2 selected: {:?} vs {:?}", row(1), row(0));
    assert!(p.bus.cdrom.is_reading());
}

#[test]
fn records_the_full_screen_visualiser_draws() {
    let mut p = records();
    hold_wait(&mut p, TRIANGLE);
    hold_wait(&mut p, TRIANGLE);
    frames(&mut p, 60);
    let n = colours(&screen(&p));
    assert!(n > 800, "{} colours", n);
}

#[test]
fn music_box_draws_its_ui() {
    let p = music_box(false);
    let mut buf = vec![];
    p.render(&mut buf);
    let colours: HashSet<_> = buf.chunks(4).map(|c| [c[0], c[1], c[2]]).collect();
    assert!(colours.len() > 200, "{} colours", colours.len());
}

#[test]
fn music_box_plays_music_in_stereo() {
    let mut p = music_box(false);
    let (l, r) = levels(&mut p, 240);
    assert!(l > 300.0 && r > 300.0, "levels {:.0} / {:.0}", l, r);
}

#[test]
fn music_box_right_stick_pans() {
    let mut p = music_box(true);
    // drums and bass stay centred: listen to the panned parts only
    tap(&mut p, CROSS);
    tap(&mut p, CIRCLE);
    let ratio = |p: &mut Psx, rx: u8| {
        p.bus.sio.ports[0].pad.sticks[0] = rx;
        frames(p, 30);
        let (l, r) = levels(p, 240);
        l / r
    };
    let left = ratio(&mut p, 0x00);
    let right = ratio(&mut p, 0xFF);
    assert!(left / right > 1.5, "pan barely changes the balance: {:.3} vs {:.3}", left, right);
}

#[test]
fn music_box_muting_every_track_goes_quiet() {
    let mut p = music_box(false);
    let (l0, _) = levels(&mut p, 120);
    for b in [CROSS, CIRCLE, SQUARE, TRIANGLE, R1] {
        tap(&mut p, b);
    }
    frames(&mut p, 240); // release tails and reverb fade out
    let (l1, _) = levels(&mut p, 120);
    assert!(l1 < l0 / 10.0, "still {:.0} after muting (was {:.0})", l1, l0);
}

/// The Magic Lantern, once its pictures have loaded from the disc.
fn lantern() -> Psx {
    let mut p = extra(2);
    for _ in 0..300 {
        frames(&mut p, 2);
        if colours(&screen_wh(&p).2) > 1000 {
            break;
        }
    }
    p
}

#[test]
fn lantern_video_plays_as_a_texture() {
    let mut p = lantern();
    let (w, h, a) = screen_wh(&p);
    assert_eq!((w, h), (320, 240));
    assert!(colours(&a) > 1000, "{} colours", colours(&a));
    frames(&mut p, 10);
    let (_, _, b) = screen_wh(&p);
    let changed = a.iter().zip(&b).filter(|(x, y)| x != y).count();
    assert!(changed > a.len() / 4, "the video moves ({} pixels changed)", changed);
}

#[test]
fn lantern_gallery_shows_true_colour_hi_res_stills() {
    let mut p = lantern();
    hold_wait(&mut p, CROSS);
    assert!(p.bus.gpu.depth24, "24-bit display");
    let (w, h, px) = screen_wh(&p);
    assert_eq!((w, h), (640, 480), "640x480 interlaced");
    let n24 = colours(&px);
    assert!(n24 > 20_000, "true colour: {} colours", n24);

    // next picture: a different image
    hold_wait(&mut p, RIGHT);
    let (_, _, px2) = screen_wh(&p);
    let changed = px.iter().zip(&px2).filter(|(a, b)| a != b).count();
    assert!(changed > px.len() / 2, "new picture ({} pixels changed)", changed);

    // Square: the same picture decoded to 15 bits (fewer colours, still detailed)
    let n24b = colours(&px2);
    hold_wait(&mut p, SQUARE);
    assert!(!p.bus.gpu.depth24, "15-bit display");
    let (_, _, px3) = screen_wh(&p);
    let n15 = colours(&px3);
    assert!(n15 > 2000 && n15 < n24b, "15-bit: {} colours (24-bit had {})", n15, n24b);
}
