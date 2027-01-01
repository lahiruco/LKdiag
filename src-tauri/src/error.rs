use lkdiag_pid::{catalogue::CatalogueError, engine::TransportError, live::WorkerGone, store::StoreError};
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

impl From<StoreError> for AppError {
    fn from(e: StoreError) -> Self {
        Self { code: e.code(), message: e.to_string() }
    }
}

impl From<TransportError> for AppError {
    fn from(e: TransportError) -> Self {
        Self { code: "adapter", message: e.to_string() }
    }
}

impl From<WorkerGone> for AppError {
    fn from(e: WorkerGone) -> Self {
        Self { code: "not_connected", message: e.to_string() }
    }
}
