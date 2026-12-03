//! Disc image containers, turned into `ps1wasm_core::disc::Disc`s:
//!
//! - CHD (MAME compressed hunks of CD frames; via the `chd` crate)
//! - PBP (PSP "PSISOIMG" eboots made from a disc; raw-deflate blocks)
//! - ECM (Error Code Modeler: sectors with their EDC/ECC stripped)
//!
//! Each becomes a synthetic cue sheet plus a sector reader, so the core's
//! disc model is the same as for .cue/.bin. Formats per psx-spx "CDROM Disk
//! Images" and MAME's CD conventions for CHD.

mod chdimg;
mod ecc;
mod ecm;
mod pbp;
#[cfg(any(test, feature = "write"))]
pub mod make;

pub use chdimg::open_chd;
pub use ecm::unecm;
pub use pbp::{open_pbp, pbp_disc_count};

/// MSF text ("mm:ss:ff") for a frame count, as cue sheets want it.
fn msf(frames: u32) -> String {
    format!("{:02}:{:02}:{:02}", frames / 4500, (frames / 75) % 60, frames % 75)
}
