mod state;
mod scanner;
mod index;
mod searcher;
mod commands;

use state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            commands::scan,
            commands::search,
            commands::get_file,
            commands::open_file,
            commands::get_default_root,
            commands::get_settings,
            commands::set_excludes,
            commands::add_history,
            commands::clear_history,
            commands::replace,
            commands::write_text_file
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
