//! Time of day: sky gradient, fog colour, ambient light, sun, moon and stars.

use crate::gfx::{self, Frame, OT_SKY, OT_SKY2, ST_ADD};
use crate::math::{self, hash, lerp_rgb, rgb, scale_rgb};
use crate::world::{View, H};

/// (hour*256, sky top, horizon, fog, ambient 0..256, night 0..256)
const KEYS: [(i32, u32, u32, u32, i32, i32); 9] = [
    (0, rgb(6, 8, 28), rgb(26, 22, 58), rgb(20, 20, 46), 96, 256),
    (5 * 256, rgb(24, 26, 74), rgb(110, 70, 120), rgb(70, 56, 96), 120, 220),
    (6 * 256 + 128, rgb(60, 80, 170), rgb(255, 150, 120), rgb(200, 140, 140), 180, 60),
    (8 * 256, rgb(60, 130, 230), rgb(240, 210, 180), rgb(200, 196, 196), 230, 0),
    (12 * 256, rgb(36, 110, 236), rgb(160, 210, 250), rgb(176, 206, 236), 256, 0),
    (17 * 256, rgb(50, 110, 220), rgb(250, 206, 160), rgb(220, 196, 176), 236, 0),
    (19 * 256, rgb(70, 40, 130), rgb(255, 120, 70), rgb(200, 104, 104), 170, 110),
    (20 * 256 + 128, rgb(24, 16, 70), rgb(130, 50, 110), rgb(64, 36, 80), 112, 230),
    (24 * 256, rgb(6, 8, 28), rgb(26, 22, 58), rgb(20, 20, 46), 96, 256),
];

pub struct Sky {
    pub top: u32,
    pub horizon: u32,
}

/// Configure lighting for `tod` (hours * 256) and return the sky colours.
pub fn apply(v: &mut View, tod: i32) -> Sky {
    let tod = tod.rem_euclid(24 * 256);
    let mut k = 0;
    while KEYS[k + 1].0 <= tod {
        k += 1;
    }
    let (a, b) = (KEYS[k], KEYS[k + 1]);
    let t = (tod - a.0) * 256 / (b.0 - a.0);
    v.fog = lerp_rgb(a.3, b.3, t);
    v.amb = a.4 + (((b.4 - a.4) * t) >> 8);
    v.night = a.5 + (((b.5 - a.5) * t) >> 8);
    // sun rises in the east (+x) at 6:00, sets in the west at 18:00
    let th = (tod - 6 * 256) * 2048 / (12 * 256);
    v.sun = [math::cos(th) * 3 / 4, -(math::sin(th) * 3 / 4), -1800];
    Sky { top: lerp_rgb(a.1, b.1, t), horizon: lerp_rgb(a.2, b.2, t) }
}

/// Screen position of a world direction, if in front of the camera.
fn project_dir(v: &View, d: [i32; 3]) -> Option<(i32, i32)> {
    let c = v.m.apply(d);
    if c[2] <= 64 {
        return None;
    }
    let x = 160 + c[0] * H as i32 / c[2];
    let y = 120 + c[1] * H as i32 / c[2];
    if (-200..520).contains(&x) && (-200..440).contains(&y) { Some((x, y)) } else { None }
}

fn glow(f: &mut Frame, x: i32, y: i32, r: i32, c: u32) {
    for k in 0..8 {
        let a0 = k * 512;
        let a1 = a0 + 512;
        let p0 = gfx::xy(x + ((math::sin(a0) * r) >> 12), y + ((math::cos(a0) * r) >> 12));
        let p1 = gfx::xy(x + ((math::sin(a1) * r) >> 12), y + ((math::cos(a1) * r) >> 12));
        f.gtri(OT_SKY2, [gfx::xy(x, y), p0, p1], [c, 0, 0], Some(ST_ADD));
    }
}

fn disc(f: &mut Frame, x: i32, y: i32, r: i32, c: u32) {
    for k in 0..8 {
        let a0 = k * 512;
        let a1 = a0 + 512;
        let p0 = gfx::xy(x + ((math::sin(a0) * r) >> 12), y + ((math::cos(a0) * r) >> 12));
        let p1 = gfx::xy(x + ((math::sin(a1) * r) >> 12), y + ((math::cos(a1) * r) >> 12));
        f.gtri(OT_SKY2, [gfx::xy(x, y), p0, p1], [c, c, c], None);
    }
}

#[inline(never)]
pub fn draw(v: &View, f: &mut Frame, sky: &Sky) {
    // horizon line for the current pitch
    let (sp, cp) = (math::sin(v.pitch), math::cos(v.pitch));
    let hy = (120 - (H as i32 * sp / cp.max(1))).clamp(-400, 700);
    // bottom: fog colour (distant ground), queued first so it draws last
    if hy < 240 {
        let y0 = hy.max(0);
        f.rect(OT_SKY, 0, y0, 320, 240 - y0, v.fog);
    }
    // gradient bands
    let mid = lerp_rgb(sky.top, sky.horizon, 150);
    let bands = [(hy - 380, hy - 140, sky.top, mid), (hy - 140, hy, mid, sky.horizon)];
    for &(y0, y1, c0, c1) in &bands {
        if y1 <= 0 || y0 >= 240 {
            continue;
        }
        f.gquad(OT_SKY, [gfx::xy(0, y0), gfx::xy(320, y0), gfx::xy(0, y1), gfx::xy(320, y1)], [c0, c0, c1, c1], None);
    }
    if hy - 380 > 0 {
        f.rect(OT_SKY, 0, 0, 320, hy - 380, sky.top);
    }

    // stars
    if v.night > 60 {
        for k in 0..60 {
            let h = hash(k, 3, 11);
            let a = (h & 4095) as i32;
            let e = 200 + ((h >> 12) % 900) as i32; // elevation
            let (ce, se) = (math::cos(e), math::sin(e));
            let d = [(math::sin(a) * ce) >> 12, -se, (math::cos(a) * ce) >> 12];
            if let Some((x, y)) = project_dir(v, d) {
                if y < hy - 4 && (0..320).contains(&x) && (0..240).contains(&y) {
                    let tw = ((h >> 20) as i32 + v.t as i32 * 3) & 63;
                    let b = (((v.night - 60) * (160 + tw)) >> 8) as u32;
                    let sz = if h & 0x100 != 0 { 2 } else { 1 };
                    f.rect(OT_SKY2, x, y, sz, sz, rgb(b, b, (b + 30).min(255)));
                }
            }
        }
    }
    // sun
    if v.sun[1] < 600 {
        if let Some((x, y)) = project_dir(v, v.sun) {
            let low = (v.sun[1] + 3000).clamp(0, 3600) * 256 / 3600; // 0 high .. 256 at horizon
            let core = lerp_rgb(rgb(255, 250, 220), rgb(255, 150, 70), low);
            disc(f, x, y, 12, core);
            glow(f, x, y, 70, scale_rgb(core, 150));
        }
    }
    // moon
    let moon = [-v.sun[0], -v.sun[1], 1800];
    if v.night > 30 && moon[1] < 600 {
        if let Some((x, y)) = project_dir(v, moon) {
            disc(f, x, y, 8, scale_rgb(rgb(230, 230, 210), v.night));
            glow(f, x, y, 40, scale_rgb(rgb(80, 90, 120), v.night));
        }
    }
}
