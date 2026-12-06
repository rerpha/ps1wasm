//! The game's data files on the CD, loaded when a chapter (or an extra)
//! starts into one arena: only one runs at a time, so they share it.

use psx_rt::cd;

/// Big enough for the largest set (the Magic Lantern's pictures).
const ARENA_WORDS: usize = 84_000;
static mut ARENA: [u32; ARENA_WORDS] = [0; ARENA_WORDS];
static mut SECTOR: [u32; 512] = [0; 512];

/// The whole arena (a chapter that loads several files splits it).
pub fn arena() -> &'static mut [u32] {
    unsafe { &mut *core::ptr::addr_of_mut!(ARENA) }
}

/// Read file `name` (e.g. b"SEA.SPU;1") into `dst` (whole sectors); its
/// size in bytes.
pub fn read(name: &[u8], dst: &mut [u32]) -> Option<usize> {
    let sector = unsafe { &mut *core::ptr::addr_of_mut!(SECTOR) };
    let (lba, size) = cd::find(name, sector)?;
    let words = (size as usize).div_ceil(2048) * 512;
    (words <= dst.len() && cd::read(lba, &mut dst[..words])).then_some(size as usize)
}

/// Load file `name` into the arena; its bytes. A missing file stops the
/// game with a message (the disc is unreadable).
pub fn load(name: &[u8]) -> &'static [u8] {
    let a = arena();
    match read(name, a) {
        Some(n) => unsafe { core::slice::from_raw_parts(a.as_ptr() as *const u8, n) },
        None => crate::fatal(b"DISC READ ERROR"),
    }
}
