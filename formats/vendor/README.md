# Vendored crates

`chd/`: [chd-rs](https://github.com/SnowflakePowered/chd-rs) 0.4.0
(BSD-3-Clause, see `chd/LICENSE`), patched so that damaged or hostile CHD
files give errors instead of panics (a panic would take the whole web page
down: WebAssembly can't unwind). Found by `cli/tests/fuzz_files.rs`; each
change is marked `// ps1wasm:`. Used through `[patch.crates-io]` in the
workspace `Cargo.toml`.
