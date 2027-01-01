use lkdiag_pid::catalogue::CatalogueError;
use serde::Serialize;

/// What every command returns on failure: a stable code and a sentence for the user.
#[derive(Debug, Clone, Serialize)]
pub struct AppError {
    pub code: &'static str,
    pub message: String,
}

impl From<CatalogueError> for AppError {
    fn from(e: CatalogueError) -> Self {
        Self { code: e.code(), message: e.to_string() }
    }
}
