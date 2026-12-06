//! Host-side asset build for Gull Rock: each chapter's sounds (and the
//! sea's water texture and sine table; the dream's pictures and video),
//! synthesised and encoded as SPU
//! ADPCM; the radio's stations, picture and script are on the disc
//! (master.mjs). Writes <chapter>_sounds.bin and <chapter>_assets.rs into
//! OUT_DIR.

mod sea {
    include!("build/albatross.rs");
}
mod dive {
    include!("build/descent.rs");
}
mod post {
    include!("build/last-post.rs");
}
mod dream {
    include!("build/keepers-dream.rs");
}
mod show {
    include!("build/picture-show.rs");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build");
    println!("cargo:rerun-if-changed=../shared/adpcm.rs");
    println!("cargo:rerun-if-changed=../shared/mdec.rs");
    let out = std::env::var("OUT_DIR").unwrap();
    sea::build(&out);
    dive::build(&out);
    post::build(&out);
    dream::build(&out);
    show::build(&out);
}
