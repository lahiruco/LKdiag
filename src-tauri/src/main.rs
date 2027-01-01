mod commands;
mod error;
mod live_commands;

use lkdiag_pid::{catalogue::Catalogue, store::Store};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, atomic::AtomicBool},
};
use tauri::{Manager, path::BaseDirectory};

pub struct AppState {
    /// Kept as a result, so the window can open and explain what is wrong.
    catalogue: Result<Mutex<Catalogue>, error::AppError>,
    store: Result<Arc<Mutex<Store>>, error::AppError>,
    store_path: PathBuf,
    demo_path: PathBuf,
    connection: Mutex<Option<live_commands::Connection>>,
    /// Set to end a running scan.
    stop_scan: Arc<AtomicBool>,
    last_scan: Mutex<Option<live_commands::LastScan>>,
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
            let data = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data)?;
            let store_path = data.join("lkdiag.sqlite");
            let store = Store::open(&store_path).map(|s| Arc::new(Mutex::new(s))).map_err(error::AppError::from);
            if let Err(e) = &store {
                tracing::error!(code = e.code, "{}", e.message);
            }
            let demo_path = app.path().resolve("demo-vehicle.json", BaseDirectory::Resource)?;
            app.manage(AppState {
                catalogue,
                store,
                store_path,
                demo_path,
                connection: Mutex::default(),
                stop_scan: Arc::default(),
                last_scan: Mutex::default(),
            });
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
            live_commands::list_ports,
            live_commands::connect,
            live_commands::disconnect,
            live_commands::voltage,
            live_commands::live_start,
            live_commands::live_update,
            live_commands::live_stop,
            live_commands::live_history,
            live_commands::allow_sessions,
            live_commands::log_start,
            live_commands::log_stop,
            live_commands::log_status,
            live_commands::log_list,
            live_commands::log_delete,
            live_commands::export_csv,
            live_commands::scan_start,
            live_commands::scan_stop,
            live_commands::scan_save,
            live_commands::watchlist_list,
            live_commands::watchlist_save,
            live_commands::watchlist_delete,
        ])
        .run(tauri::generate_context!())
        .expect("LKdiag could not start");
}
