#![allow(dead_code)]
use lkdiag_pid::catalogue::Catalogue;
use std::path::PathBuf;

pub fn pack(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/lkdiag-pid-pack").join(p)
}

fn db_path() -> PathBuf {
    let p = pack("db/pid_catalogue.sqlite");
    assert!(p.is_file(), "Build the catalogue first: npm run catalogue");
    p
}

pub fn open() -> Catalogue {
    Catalogue::open(&db_path()).unwrap()
}

/// The database itself, for checks that go below the public API.
pub fn raw() -> rusqlite::Connection {
    rusqlite::Connection::open_with_flags(db_path(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}
