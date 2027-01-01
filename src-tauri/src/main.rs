mod commands;
mod error;

use lkdiag_pid::catalogue::Catalogue;
use std::sync::Mutex;
use tauri::{Manager, path::BaseDirectory};

pub struct AppState {
    /// Kept as a result, so the window can open and explain what is wrong.
    catalogue: Result<Mutex<Catalogue>, error::AppError>,
}

fn main() {
    tracing_subscriber::fmt().init();
    tauri::Builder::default()
        .setup(|app| {
            let path = app.path().resolve("pid_catalogue.sqlite", BaseDirectory::Resource)?;
            let catalogue = Catalogue::open(&path).map(Mutex::new).map_err(error::AppError::from);
            if let Err(e) = &catalogue {
                tracing::error!(code = e.code, "{}", e.message);
            }
            app.manage(AppState { catalogue });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::catalogue_info,
            commands::list_makes,
            commands::list_vehicles,
            commands::resolve_vehicle,
            commands::list_signals,
            commands::list_categories,
            commands::get_signal,
        ])
        .run(tauri::generate_context!())
        .expect("LKdiag could not start");
}
