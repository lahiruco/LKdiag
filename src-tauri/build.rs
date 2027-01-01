fn main() {
    let db = std::path::Path::new("../data/lkdiag-pid-pack/db/pid_catalogue.sqlite");
    println!("cargo:rerun-if-changed={}", db.display());
    assert!(db.is_file(), "The PID catalogue is not built yet. Run: npm run catalogue");
    tauri_build::build()
}
