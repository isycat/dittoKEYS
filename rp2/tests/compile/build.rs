use std::{env, fs, path::PathBuf};
fn main() {
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for name in ["rp2040", "rp2350"] {
        let path = format!("{name}.yaml");
        println!("cargo:rerun-if-changed={path}");
        let matrix = rp2_matrix::inputs(&fs::read_to_string(path).unwrap()).unwrap();
        fs::write(dir.join(format!("{name}.rs")), matrix).unwrap();
    }
}
