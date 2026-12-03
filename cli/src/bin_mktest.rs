//! ps1wasm-mktest OUT_DIR: writes demo.exe, demo.bin/.cue and the same disc as .chd, .pbp and
//! .bin.ecm (self-made test content).
fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&dir).unwrap();
    let exe = ps1wasm_cli::testkit::demo_exe();
    std::fs::write(dir.join("demo.exe"), &exe).unwrap();
    std::fs::write(dir.join("demo.bin"), ps1wasm_cli::testkit::bootable_disc(&exe)).unwrap();
    std::fs::write(dir.join("alu-bench.exe"), ps1wasm_cli::testkit::alu_bench_exe()).unwrap();
    std::fs::write(dir.join("controller.exe"), ps1wasm_cli::testkit::controller_demo_exe()).unwrap();
    std::fs::write(dir.join("demo.cue"), "FILE \"demo.bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n").unwrap();
    // the same disc in the other containers
    let bin = ps1wasm_cli::testkit::bootable_disc(&exe);
    std::fs::write(dir.join("demo.chd"), ps1wasm_formats::make::chd(&[(&bin, false, 0)])).unwrap();
    std::fs::write(dir.join("demo.pbp"), ps1wasm_formats::make::pbp(&[&bin])).unwrap();
    std::fs::write(dir.join("demo.bin.ecm"), ps1wasm_formats::make::ecm(&bin)).unwrap();
    println!("wrote demo.exe, demo.bin/.cue/.chd/.pbp/.bin.ecm, controller.exe, alu-bench.exe to {}", dir.display());
}
