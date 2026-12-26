// Fixed-size road data slot for the local Python baker. The byte count is
// little-endian. An empty slot has an invalid count and a recognizable filler.
fn main() {
    println!("cargo:rerun-if-env-changed=ALIFE_ROADS");
    let dest = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("roads.bin");
    let mut slot = b"ALIFE-ROADS-V2!!".to_vec();
    if let Some(src) = std::env::var_os("ALIFE_ROADS") {
        println!("cargo:rerun-if-changed={}", src.to_string_lossy());
        let data = std::fs::read(src).expect("read ALIFE_ROADS");
        assert!(
            (data.starts_with(b"ALR2") || data.starts_with(b"ALP1"))
                && data.len()
                    <= (184344 + 8 + 8192 * 8 + 128 + 163840 + 204800 + 65536 + 131072 + 524288),
            "invalid roads.bin"
        );
        slot.extend((data.len() as u32).to_le_bytes());
        slot.extend(data);
    }
    slot.resize(
        16 + 4 + (184344 + 8 + 8192 * 8 + 128 + 163840 + 204800 + 65536 + 131072 + 524288),
        0xFE,
    );
    std::fs::write(dest, slot).unwrap();
}
