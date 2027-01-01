//! Read-only access to `pid_catalogue.sqlite`.
mod models;
mod queries;

pub use models::*;

use crate::decode::YearFilter;
use rusqlite::{Connection, OpenFlags, functions::FunctionFlags};
use std::path::Path;

/// The schema this build understands.
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum CatalogueError {
    #[error("The PID catalogue was not found at {0}.")]
    Missing(String),
    #[error(
        "This PID catalogue has format version {found}, but this LKdiag reads version {SCHEMA_VERSION}. Update LKdiag."
    )]
    Version { found: String },
    #[error("No vehicle with the key \"{0}\" is in the catalogue.")]
    UnknownVehicle(String),
    #[error("This definition is no longer in the catalogue.")]
    UnknownSignal,
    #[error("LKdiag cannot reach this module yet.")]
    NoTransport,
    #[error("The PID catalogue could not be read: {0}")]
    Db(#[from] rusqlite::Error),
}

impl CatalogueError {
    /// A stable code for the frontend.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Missing(_) => "catalogue_missing",
            Self::Version { .. } => "catalogue_version",
            Self::UnknownVehicle(_) => "unknown_vehicle",
            Self::UnknownSignal => "unknown_signal",
            Self::NoTransport => "no_transport",
            Self::Db(_) => "catalogue_read",
        }
    }
}

pub type Result<T> = std::result::Result<T, CatalogueError>;

pub struct Catalogue {
    db: Connection,
}

impl Catalogue {
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Err(CatalogueError::Missing(path.display().to_string()));
        }
        // `immutable` lets SQLite skip locking: the file never changes while the app runs.
        let uri = format!("file:{}?mode=ro&immutable=1", uri_path(path));
        let db = Connection::open_with_flags(uri, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)?;
        // Reads through memory instead of one system call per page.
        db.pragma_update(None, "mmap_size", 256 * 1024 * 1024)?;
        let found: String = db.query_row("SELECT value FROM meta WHERE key='schema_version'", [], |r| r.get(0))?;
        if found.split('.').next().and_then(|v| v.parse().ok()) != Some(SCHEMA_VERSION) {
            return Err(CatalogueError::Version { found });
        }
        db.create_scalar_function(
            "year_match",
            2,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            |ctx| {
                let filter: YearFilter = serde_json::from_str(ctx.get_raw(0).as_str()?)
                    .map_err(|e| rusqlite::Error::UserFunctionError(Box::new(e)))?;
                Ok(filter.matches(ctx.get(1)?))
            },
        )?;
        Ok(Self { db })
    }
}

fn uri_path(path: &Path) -> String {
    path.to_string_lossy().replace('%', "%25").replace('?', "%3f").replace('#', "%23")
}
