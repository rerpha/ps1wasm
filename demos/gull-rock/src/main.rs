//! Gull Rock — one stormy night and the morning after at a lighthouse, in
//! four chapters on one disc, made for ps1wasm. Bare metal, no BIOS calls.
//!
//! I.   The Night Signal: tune the keeper's radio through the storm, find
//!      the trawler's mayday and light the lamp (CD-ROM XA radio stations).
//! II.  The Last Mile: take the Albatross's helm and bring her home by the
//!      beam, fishing on the way (2D sprites, memory card, SPU).
//! III. The Descent: the morning after, dive below the rock in the
//!      bathysphere (GTE 3D, lighting, fog).
//! IV.  Last Post: fly the morning mail round the islands in the seaplane
//!      (GTE terrain, sky, flight).
//! V.   The Keeper's Dream: Ada sleeps at last, and dreams: a megademo of
//!      six scenes, each pushing a part of the machine, to a score on all
//!      24 SPU voices driven by a timer interrupt.
//!
//! The memory card keeps the furthest chapter reached, so the title can
//! continue from it.

#![no_std]
#![no_main]

mod dive;
mod dream;
mod flight;
mod memcard;
mod radio;
mod sea;

use psx_rt::draw::{self, rgb, xy};
use psx_rt::gte::{cos, sin};
use psx_rt::hw::{self, btn};
use psx_rt::ot::{self, Frame, ST_ADD};

const CHAPTERS: [(&[u8], &[u8], [&[u8]; 3]); 5] = [
    (
        b"I. THE NIGHT SIGNAL",
        b"TUNE THE RADIO, FIND THE MAYDAY",
        [b"A GALE OVER GULL ROCK. THE LAMP IS OUT", b"AND THE KEEPER'S RADIO HISSES. SOMEWHERE", b"OUT THERE, SOMEONE IS CALLING FOR HELP."],
    ),
    (
        b"II. THE LAST MILE",
        b"BRING THE ALBATROSS HOME",
        [b"ABOARD THE ALBATROSS THEY SEE THE LIGHT.", b"THE REEF IS CLOSE AND THE HOLD IS EMPTY.", b"KETTLE HARBOUR IS ONE LAST MILE AWAY."],
    ),
    (
        b"III. THE DESCENT",
        b"DIVE BELOW THE ROCK",
        [b"THE MORNING AFTER. THE NETS CAME UP FULL", b"OF THINGS NOBODY HAS A NAME FOR. INES", b"TAKES THE BATHYSPHERE DOWN TO LOOK."],
    ),
    (
        b"IV. LAST POST",
        b"FLY THE MORNING MAIL",
        [b"THE SEA IS CALM. THE ISLANDS HAVE HAD NO", b"POST SINCE THE STORM, AND TEO'S SEAPLANE", b"IS FUELLED. FOUR STOPS BEFORE BREAKFAST."],
    ),
    (
        b"V. THE KEEPER'S DREAM",
        b"ADA SLEEPS, AND DREAMS",
        [b"THE MAIL IS IN. THE CREW ARE HOME. ADA", b"CLIMBS THE STAIRS ONE LAST TIME, LIES", b"DOWN BY THE LAMP, AND SLEEPS."],
    ),
];

fn run_chapter(k: usize) {
    match k {
        0 => radio::run(),
        1 => sea::run(),
        2 => dive::run(),
        3 => flight::run(),
        _ => dream::run(),
    }
}

/// The night scene behind the title and the chapter cards: sky, sea, the
/// rock and its lighthouse sweeping the beam round.
fn scene(f: &mut Frame, t: i32, lamp: bool) {
    let (sky0, sky1) = (rgb(8, 10, 30), rgb(36, 40, 74));
    f.quad(ot::OT_BACK, [xy(0, 0), xy(320, 0), xy(0, 150), xy(320, 150)], [sky0, sky0, sky1, sky1], None);
    let (sea0, sea1) = (rgb(16, 22, 44), rgb(4, 6, 14));
    f.quad(ot::OT_BACK, [xy(0, 150), xy(320, 150), xy(0, 240), xy(320, 240)], [sea0, sea0, sea1, sea1], None);
    // stars and wave glints
    let mut r = 0x1234_5678u32;
    for k in 0..40 {
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        let (x, y) = ((r % 320) as i32, (r >> 9) as i32 % 140);
        let tw = (sin(t * 40 + k * 300) + 4096) / 64;
        f.rect(900, x, y, 1, 1, rgb(80 + tw as u32, 80 + tw as u32, 100 + tw as u32 / 2), None);
        let (wx, wy) = (((r >> 3) % 320) as i32, 156 + (r >> 20) as i32 % 80);
        let d = (wy - 150) as u32;
        f.rect(900, (wx + t / 2 + k * 7) % 330 - 5, wy, 4 + d as i32 / 10, 1, rgb(20 + d / 2, 30 + d / 2, 60 + d / 2), None);
    }
    // the rock and the tower (white, with a red band) at x 236
    let rock = rgb(14, 14, 20);
    f.quad(800, [xy(196, 152), xy(276, 152), xy(180, 170), xy(300, 170)], [rock; 4], None);
    f.quad(800, [xy(210, 140), xy(262, 140), xy(196, 152), xy(276, 152)], [rock; 4], None);
    let (tx, top, base) = (236, 76, 140);
    let wall = |y: i32| if (y - top) / 16 % 2 == 1 { rgb(150, 40, 36) } else { rgb(200, 200, 196) };
    let mut y = top;
    while y < base {
        let w0 = 7 + (y - top) * 6 / (base - top);
        let w1 = 7 + (y + 16 - top).min(base - top) * 6 / (base - top);
        let y1 = (y + 16).min(base);
        f.quad(790, [xy(tx - w0, y), xy(tx + w0, y), xy(tx - w1, y1), xy(tx + w1, y1)], [wall(y); 4], None);
        y = y1;
    }
    f.rect(790, tx - 9, top - 4, 18, 4, rgb(40, 40, 46), None);
    f.rect(790, tx - 6, top - 14, 12, 10, if lamp { rgb(255, 236, 170) } else { rgb(40, 40, 60) }, None);
    f.tri(790, [xy(tx - 8, top - 14), xy(tx + 8, top - 14), xy(tx, top - 22)], [rgb(40, 40, 46); 3], None);
    if lamp {
        // the beam: a wedge turning round the tower, bright when it faces us
        let a = t * 18;
        let reach = 260 * cos(a).abs() / 4096 + 40;
        let side = if sin(a) > 0 { 1 } else { -1 };
        let spread = 6 + 30 * (4096 - cos(a).abs()) / 4096;
        let c = rgb(90, 84, 50);
        f.quad(700, [xy(tx, top - 10), xy(tx, top - 8), xy(tx + side * reach, top - 9 - spread), xy(tx + side * reach, top - 9 + spread)], [c, c, 0, 0], Some(ST_ADD));
        f.glow(700, tx, top - 9, 18 + (4096 - cos(a).abs()) / 160, rgb(120, 110, 70));
    }
}

/// A chapter card: its title and the story so far; X goes on.
fn card(k: usize) {
    let mut frame = Frame::new(8);
    let mut buf = 0;
    let mut t = 0;
    let mut prev = !0u16;
    loop {
        let pad = hw::read_pad();
        if pad.buttons & !prev & (btn::CROSS | btn::START) != 0 && t > 30 {
            return;
        }
        prev = pad.buttons;
        frame.begin(buf);
        scene(&mut frame, t, k > 0);
        frame.rect(600, 0, 150, 320, 90, 0, Some(ot::ST_HALF));
        let (title, _, story) = CHAPTERS[k];
        frame.text_c(170, title, rgb(255, 210, 130));
        for (i, l) in story.iter().enumerate() {
            frame.text_c(190 + i as i32 * 11, l, rgb(200, 204, 216));
        }
        if t > 30 && t / 30 % 2 == 0 {
            frame.text_c(228, b"X", rgb(140, 150, 170));
        }
        show(&mut frame, &mut buf, t == 0);
        t += 1;
    }
}

fn show(frame: &mut Frame, buf: &mut usize, first: bool) {
    hw::draw_sync();
    hw::vsync();
    hw::display_at(*buf as u32 * 240);
    frame.send();
    if first {
        hw::display_on(true);
    }
    *buf ^= 1;
}

/// The title: pick a chapter (as far as the card says you've got).
fn title(log: Option<memcard::Log>) -> usize {
    let reached = log.map_or(0, |l| (l.chapter as usize).min(CHAPTERS.len() - 1));
    let mut sel = reached;
    let mut frame = Frame::new(8);
    let mut buf = 0;
    let mut t = 0;
    let mut prev = !0u16;
    loop {
        let pad = hw::read_pad();
        let press = pad.buttons & !prev;
        prev = pad.buttons;
        if press & btn::DOWN != 0 && sel < reached {
            sel += 1;
        }
        if press & btn::UP != 0 && sel > 0 {
            sel -= 1;
        }
        if press & (btn::CROSS | btn::START) != 0 && t > 20 {
            return sel;
        }
        frame.begin(buf);
        scene(&mut frame, t, true);
        frame.big_text(22, 30, b"GULL ROCK", rgb(255, 224, 150), 3);
        frame.text(24, 62, b"A NIGHT AT THE LIGHTHOUSE", rgb(150, 150, 180));
        for (k, (name, what, _)) in CHAPTERS.iter().enumerate() {
            let y = 160 + k as i32 * 12;
            let open = k <= reached;
            let c = match (open, k == sel) {
                (true, true) => rgb(255, 230, 160),
                (true, false) => rgb(170, 176, 196),
                _ => rgb(60, 64, 80),
            };
            if k == sel {
                frame.text(14, y, b">", c);
            }
            frame.text(26, y, if open { name } else { b"..." }, c);
            if k == sel {
                frame.text(26, 226, what, rgb(110, 120, 150));
            }
        }
        let note: &[u8] = match log {
            None => b"NO MEMORY CARD: NO SAVING",
            Some(_) if reached > 0 => b"CONTINUE FROM THE CARD",
            Some(_) => b"PROGRESS SAVES TO THE CARD",
        };
        frame.text(318 - 8 * note.len() as i32, 4, note, rgb(90, 96, 120));
        show(&mut frame, &mut buf, t == 0);
        t += 1;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_main() -> ! {
    loop {
        hw::init();
        draw::init(640, 480);
        psx_rt::spu::init(&[0; 16]);
        let mut log = memcard::load();
        let mut k = title(log);
        while k < CHAPTERS.len() {
            hw::init();
            draw::init(640, 480);
            card(k);
            if let Some(l) = log.as_mut() {
                if l.chapter <= k as u32 {
                    l.chapter = k as u32;
                    memcard::save(l);
                }
            }
            run_chapter(k);
            k += 1;
        }
    }
}
