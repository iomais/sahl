#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// واجهة سطح المكتب الجديدة (Tauri): أوامر رقيقة فوق طبقة sahl_core.
// مفيش أي منطق بيانات هنا — كل حاجة في sahl_core.

use std::sync::Mutex;

use sahl_core::store::{ListsDto, Store};
use tauri::State;

struct AppState(Mutex<Store>);

fn lock(state: &State<AppState>) -> Result<std::sync::MutexGuard<'_, Store>, String> {
    state.0.lock().map_err(|_| "تعذّر الوصول للبيانات (قفل داخلي)".to_string())
}

#[tauri::command]
fn lists(state: State<AppState>) -> Result<ListsDto, String> {
    Ok(lock(&state)?.lists())
}

#[tauri::command]
fn add_entry(state: State<AppState>, kind: String, name: String) -> Result<ListsDto, String> {
    lock(&state)?.add(&kind, &name)
}

#[tauri::command]
fn rename_entry(
    state: State<AppState>,
    kind: String,
    index: i32,
    name: String,
) -> Result<ListsDto, String> {
    lock(&state)?.rename(&kind, index, &name)
}

#[tauri::command]
fn reorder_entry(
    state: State<AppState>,
    kind: String,
    from: i32,
    to: i32,
) -> Result<ListsDto, String> {
    lock(&state)?.reorder(&kind, from, to)
}

#[tauri::command]
fn delete_entry(state: State<AppState>, kind: String, index: i32) -> Result<ListsDto, String> {
    lock(&state)?.delete(&kind, index)
}

#[tauri::command]
fn save_item(
    state: State<AppState>,
    id: u32,
    name: String,
    service: bool,
) -> Result<ListsDto, String> {
    lock(&state)?.set_item(id, &name, service)
}

#[tauri::command]
fn save_person(
    state: State<AppState>,
    id: u32,
    name: String,
    supplier: bool,
    customer: bool,
    employee: bool,
) -> Result<ListsDto, String> {
    lock(&state)?.set_person(id, &name, supplier, customer, employee)
}

#[tauri::command]
fn add_sub(state: State<AppState>, account: usize, name: String) -> Result<ListsDto, String> {
    lock(&state)?.add_sub(account, &name)
}

#[tauri::command]
fn rename_sub(
    state: State<AppState>,
    account: usize,
    sub: i32,
    name: String,
) -> Result<ListsDto, String> {
    lock(&state)?.rename_sub(account, sub, &name)
}

#[tauri::command]
fn reorder_sub(
    state: State<AppState>,
    account: usize,
    from: i32,
    to: i32,
) -> Result<ListsDto, String> {
    lock(&state)?.reorder_sub(account, from, to)
}

#[tauri::command]
fn delete_sub(state: State<AppState>, account: usize, sub: i32) -> Result<ListsDto, String> {
    lock(&state)?.delete_sub(account, sub)
}

fn main() {
    let store = match Store::open() {
        Ok(s) => s,
        Err(e) => {
            // قاعدة البيانات مش قادرة تفتح/تتحفظ: نوقف ونقول السبب، مش نشتغل ونضيّع الشغل
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("تعذّر بدء البرنامج")
                .set_description(e.as_str())
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            std::process::exit(1);
        }
    };

    let result = tauri::Builder::default()
        .manage(AppState(Mutex::new(store)))
        .invoke_handler(tauri::generate_handler![
            lists, add_entry, rename_entry, reorder_entry, delete_entry, save_item, save_person,
            add_sub, rename_sub, reorder_sub, delete_sub
        ])
        .run(tauri::generate_context!());

    if let Err(e) = result {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("تعذّر تشغيل النافذة")
            .set_description(e.to_string())
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
    }
}
