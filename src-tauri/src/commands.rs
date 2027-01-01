//! Commands for the frontend. `(async)` keeps the database work off the window's thread.
use crate::{AppState, error::AppError};
use lkdiag_pid::catalogue::*;
use std::sync::PoisonError;
use tauri::State;

pub type Reply<T> = std::result::Result<T, AppError>;

pub fn with<T>(state: &AppState, f: impl FnOnce(&Catalogue) -> Result<T>) -> Reply<T> {
    let catalogue = state.catalogue.as_ref().map_err(Clone::clone)?;
    // The catalogue is read-only, so a panic elsewhere cannot have left it half-changed.
    let catalogue = catalogue.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(f(&catalogue)?)
}

#[tauri::command(async)]
pub fn catalogue_info(state: State<AppState>) -> Reply<CatalogueInfo> {
    with(&state, Catalogue::info)
}

#[tauri::command(async)]
pub fn list_makes(state: State<AppState>) -> Reply<Vec<Make>> {
    with(&state, Catalogue::list_makes)
}

#[tauri::command(async)]
pub fn list_vehicles(state: State<AppState>, make: String) -> Reply<Vec<Vehicle>> {
    with(&state, |c| c.list_vehicles(&make))
}

#[tauri::command(async)]
pub fn resolve_vehicle(
    state: State<AppState>,
    slug: Option<String>,
    year: Option<i32>,
    include_shared: bool,
) -> Reply<Vec<ResolvedList>> {
    with(&state, |c| c.resolve_vehicle(slug.as_deref(), year, include_shared))
}

#[tauri::command(async)]
pub fn list_signals(state: State<AppState>, query: SignalQuery) -> Reply<SignalPage> {
    with(&state, |c| c.list_signals(&query))
}

#[tauri::command(async)]
pub fn list_categories(state: State<AppState>, query: SignalQuery) -> Reply<Vec<CategoryCount>> {
    with(&state, |c| c.list_categories(&query))
}

#[tauri::command(async)]
pub fn get_signal(state: State<AppState>, uid: String) -> Reply<SignalDetail> {
    with(&state, |c| c.get_signal(&uid))
}
