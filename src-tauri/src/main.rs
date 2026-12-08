#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// واجهة سطح المكتب الجديدة (Tauri): أوامر رقيقة فوق طبقة sahl_core.
// مفيش أي منطق بيانات هنا — كل حاجة في sahl_core.

use std::sync::Mutex;

use sahl_core::invoice::InvoiceView;
use sahl_core::recon::ReconView;
use sahl_core::store::{ItemInfoDto, ListsDto, StatementDto, StockViewDto, Store, TxDefaults};
use sahl_core::treasury::{EpOption, TxDto};
use tauri::State;

struct AppState(Mutex<Store>);

fn lock<'a>(state: &'a State<'_, AppState>) -> Result<std::sync::MutexGuard<'a, Store>, String> {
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

// ---------- الفواتير ----------

#[tauri::command]
fn inv_view(state: State<AppState>) -> Result<InvoiceView, String> {
    Ok(lock(&state)?.inv_view())
}

#[tauri::command]
fn item_info(state: State<AppState>, item: u32) -> Result<Option<ItemInfoDto>, String> {
    Ok(lock(&state)?.item_info(item))
}

// الصفر معناه "مفيش اختيار" في الحساب الفرعي / الخزينة
#[tauri::command]
fn inv_set_header(
    state: State<AppState>,
    date: String,
    account: u32,
    sub: u32,
    treasury: u32,
    notes: String,
) -> Result<InvoiceView, String> {
    let acc = if account == 0 { Some(None) } else { Some(Some(account)) };
    let sb = if sub == 0 { Some(None) } else { Some(Some(sub)) };
    let tr = if treasury == 0 { Some(None) } else { Some(Some(treasury)) };
    let d = if date.trim().is_empty() { None } else { Some(date) };
    lock(&state)?.inv_set_header(d, acc, sb, tr, Some(notes))
}

#[tauri::command]
fn inv_add_line(
    state: State<AppState>,
    item: u32,
    qty: String,
    price: String,
) -> Result<InvoiceView, String> {
    lock(&state)?.inv_add_line(item, qty, price)
}

#[tauri::command]
fn inv_edit_line(
    state: State<AppState>,
    row: usize,
    qty: String,
    price: String,
) -> Result<InvoiceView, String> {
    lock(&state)?.inv_edit_line(row, qty, price)
}

#[tauri::command]
fn inv_delete_line(state: State<AppState>, row: usize) -> Result<InvoiceView, String> {
    lock(&state)?.inv_delete_line(row)
}

#[tauri::command]
fn inv_undo(state: State<AppState>) -> Result<InvoiceView, String> {
    lock(&state)?.inv_undo()
}

#[tauri::command]
fn inv_save(state: State<AppState>) -> Result<InvoiceView, String> {
    lock(&state)?.inv_save()
}

#[tauri::command]
fn inv_delete(state: State<AppState>) -> Result<InvoiceView, String> {
    lock(&state)?.inv_delete()
}

#[tauri::command]
fn inv_go(state: State<AppState>, dir: i32) -> Result<InvoiceView, String> {
    lock(&state)?.inv_go(dir)
}

#[tauri::command]
fn inv_switch_kind(state: State<AppState>, kind: u8) -> Result<InvoiceView, String> {
    lock(&state)?.inv_switch_kind(kind)
}

// ---------- كشف الخزينة ----------

#[tauri::command]
fn statement(
    state: State<AppState>,
    tid: u32,
    from: String,
    to: String,
) -> Result<StatementDto, String> {
    lock(&state)?.statement(tid, &from, &to)
}

// ---------- حركات الخزينة ----------

#[tauri::command]
fn tx_options(state: State<AppState>) -> Result<Vec<EpOption>, String> {
    Ok(lock(&state)?.tx_options())
}

#[tauri::command]
fn tx_detail(state: State<AppState>, no: u32) -> Result<Option<TxDto>, String> {
    Ok(lock(&state)?.tx_detail(no))
}

#[tauri::command]
fn tx_defaults(state: State<AppState>) -> Result<TxDefaults, String> {
    Ok(lock(&state)?.tx_defaults())
}

#[tauri::command]
fn tx_save_add(
    state: State<AppState>,
    cur: Option<u32>,
    date: String,
    amount: String,
    notes: String,
) -> Result<String, String> {
    lock(&state)?.tx_save_add(cur, &date, &amount, &notes)
}

#[tauri::command]
fn tx_save_transfer(
    state: State<AppState>,
    cur: Option<u32>,
    from: String,
    to: String,
    date: String,
    amount: String,
    notes: String,
) -> Result<String, String> {
    lock(&state)?.tx_save_transfer(cur, &from, &to, &date, &amount, &notes)
}

#[tauri::command]
fn tx_delete(state: State<AppState>, no: u32) -> Result<String, String> {
    lock(&state)?.tx_delete(no)
}

// ---------- حركة المخزن ----------

#[tauri::command]
fn stock_view(state: State<AppState>, from: String, to: String) -> Result<StockViewDto, String> {
    lock(&state)?.stock_view(&from, &to)
}


// ---------- المركز المالي ----------

#[tauri::command]
fn recon_view(state: State<AppState>) -> Result<ReconView, String> {
    Ok(lock(&state)?.recon_view())
}

#[tauri::command]
fn recon_toggle(state: State<AppState>, index: usize) -> Result<ReconView, String> {
    lock(&state)?.recon_toggle(index)
}

#[tauri::command]
fn recon_set_name(state: State<AppState>, grp: u8, index: usize, name: String) -> Result<ReconView, String> {
    lock(&state)?.recon_set_name(grp, index, &name)
}

#[tauri::command]
fn recon_set_amount(state: State<AppState>, grp: u8, index: usize, amount: String) -> Result<ReconView, String> {
    lock(&state)?.recon_set_amount(grp, index, &amount)
}

#[tauri::command]
fn recon_set_field(state: State<AppState>, which: u8, value: String) -> Result<ReconView, String> {
    lock(&state)?.recon_set_field(which, &value)
}

#[tauri::command]
fn recon_add(state: State<AppState>, grp: u8) -> Result<ReconView, String> {
    lock(&state)?.recon_add(grp)
}

#[tauri::command]
fn recon_remove(state: State<AppState>, grp: u8, index: usize) -> Result<ReconView, String> {
    lock(&state)?.recon_remove(grp, index)
}

// ---------- تصدير Excel ----------

// بنختار مكان الحفظ الأول (بدون ما نمسك البيانات)، وبعدين نصدّر
fn ask_save(name: &str) -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .set_title("تصدير إلى Excel")
        .set_file_name(name)
        .add_filter("Excel", &["xlsx"])
        .save_file()
}

#[tauri::command]
fn export_stock_xlsx(state: State<AppState>, from: String, to: String) -> Result<String, String> {
    let name = sahl_core::xlsx::stock_file_name(&from, &to)?;
    let Some(path) = ask_save(&name) else {
        return Ok(String::new()); // المستخدم ألغى
    };
    let s = lock(&state)?;
    sahl_core::xlsx::export_stock(&s.db, &from, &to, &path)?;
    Ok(format!("تم حفظ الملف: {}", path.display()))
}

#[tauri::command]
fn export_statement_xlsx(
    state: State<AppState>,
    tid: u32,
    from: String,
    to: String,
) -> Result<String, String> {
    let name = {
        let s = lock(&state)?;
        sahl_core::xlsx::statement_file_name(&s.db, tid, &from, &to)?
    };
    let Some(path) = ask_save(&name) else {
        return Ok(String::new());
    };
    let s = lock(&state)?;
    sahl_core::xlsx::export_statement(&s.db, tid, &from, &to, &path)?;
    Ok(format!("تم حفظ الملف: {}", path.display()))
}

// ---------- نسخة احتياطية من قاعدة البيانات ----------

#[tauri::command]
fn db_export(state: State<AppState>) -> Result<String, String> {
    let Some(path) = rfd::FileDialog::new()
        .set_title("تصدير قاعدة البيانات")
        .set_file_name(sahl_core::paths::db_backup_name())
        .add_filter("SQLite", &["db", "sqlite", "sqlite3"])
        .save_file()
    else {
        return Ok(String::new()); // المستخدم ألغى
    };
    let mut s = lock(&state)?;
    s.db_export(&path)?;
    Ok(format!("تم تصدير قاعدة البيانات إلى: {}", path.display()))
}

#[tauri::command]
fn db_import(state: State<AppState>) -> Result<String, String> {
    let Some(path) = rfd::FileDialog::new()
        .set_title("استيراد قاعدة بيانات")
        .add_filter("SQLite", &["db", "sqlite", "sqlite3"])
        .pick_file()
    else {
        return Ok(String::new());
    };
    let sure = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("استيراد قاعدة بيانات")
        .set_description("سيتم استبدال كل البيانات الحالية ببيانات الملف المختار. هل تريد المتابعة؟")
        .set_buttons(rfd::MessageButtons::YesNo)
        .show();
    if sure != rfd::MessageDialogResult::Yes {
        return Ok(String::new());
    }
    let mut s = lock(&state)?;
    s.db_import(&path)?;
    Ok(format!("تم استيراد قاعدة البيانات من: {}", path.display()))
}

// ---------- الإعدادات: ملف الأسماء والتهيئة ----------

#[tauri::command]
fn names_export(state: State<AppState>) -> Result<String, String> {
    let Some(path) = rfd::FileDialog::new()
        .set_title("تصدير الأسماء")
        .set_file_name("أسماء الأصناف والحسابات والخزائن.json")
        .add_filter("JSON", &["json"])
        .save_file()
    else {
        return Ok(String::new());
    };
    let file = {
        let mut s = lock(&state)?;
        let f = s.export_names()?;
        s.names_exported();
        f
    };
    let text =
        serde_json::to_string_pretty(&file).map_err(|e| format!("تعذّر تجهيز الملف: {}", e))?;
    std::fs::write(&path, text).map_err(|e| format!("تعذّر حفظ الملف: {}", e))?;
    Ok(format!(
        "تم تصدير {} صنف و{} حساب و{} خزينة و{} شخص إلى: {}",
        file.items.len(),
        file.accounts.len(),
        file.treasuries.len(),
        file.persons.len(),
        path.display()
    ))
}

#[tauri::command]
fn names_import(state: State<AppState>) -> Result<String, String> {
    let Some(path) = rfd::FileDialog::new()
        .set_title("استيراد الأسماء")
        .add_filter("JSON", &["json"])
        .pick_file()
    else {
        return Ok(String::new());
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("تعذّر قراءة الملف: {}", e))?;
    let file: sahl_core::settings::NamesFile = serde_json::from_str(&text)
        .map_err(|_| "الملف ليس بصيغة الأسماء المتوقعة (JSON)".to_string())?;
    let mut s = lock(&state)?;
    s.import_names(&file)
}

// حالة التهيئة: هل الأسماء وقاعدة البيانات اتصدّروا؟
#[tauri::command]
fn reset_state(state: State<AppState>) -> Result<Vec<bool>, String> {
    let s = lock(&state)?;
    Ok(vec![s.reset_names_done, s.reset_db_done])
}

#[tauri::command]
fn db_reset(state: State<AppState>) -> Result<String, String> {
    let sure = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("تهيئة البرنامج")
        .set_description(
            "سيتم مسح كل الأصناف والحسابات والخزائن والفواتير والحركات والبدء من جديد. هل أنت متأكد؟",
        )
        .set_buttons(rfd::MessageButtons::YesNo)
        .show();
    if sure != rfd::MessageDialogResult::Yes {
        return Ok(String::new());
    }
    let mut s = lock(&state)?;
    s.db_reset()?;
    Ok("تمت التهيئة: البرنامج يبدأ الآن من جديد".to_string())
}

// ---------- تحديث البرنامج: حزمة ملفات جاهزة (مفيش Rust ولا build على جهازه) ----------

#[tauri::command]
fn update_run(app: tauri::AppHandle, state: State<AppState>) -> Result<String, String> {
    let Some(zip) = rfd::FileDialog::new()
        .set_title("ملف التحديث")
        .add_filter("حزمة التحديث", &["zip"])
        .pick_file()
    else {
        return Ok(String::new()); // المستخدم ألغى
    };

    let app_dir = sahl_core::update::exe_dir().ok_or("تعذّر تحديد مجلد البرنامج")?;
    let exe_name = std::env::current_exe()
        .ok()
        .and_then(|e| e.file_name().map(|n| n.to_string_lossy().to_string()))
        .ok_or("تعذّر تحديد ملف التشغيل")?;

    let staging = std::env::temp_dir().join("sahl_update_staging");
    let pkg = sahl_core::update::read_package(&zip, &staging)?;
    let files = sahl_core::update::plan_package(&app_dir, &pkg)?;

    let mut list = String::new();
    for (_, rel) in files.iter().take(20) {
        list.push_str("- ");
        list.push_str(rel);
        list.push('\n');
    }
    if files.len() > 20 {
        list.push_str(&format!("... و{} ملف كمان\n", files.len() - 20));
    }
    let ver = if pkg.version.is_empty() {
        String::new()
    } else {
        format!("الإصدار الجديد: {}\n\n", pkg.version)
    };
    let sure = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Info)
        .set_title("تحديث البرنامج")
        .set_description(format!(
            "{}الملفات اللي هتتغير ({}):\n\n{}\nالبرنامج هيقفل ويفتح تاني لوحده. لو حصلت مشكلة بيرجع كل حاجة زي ما كانت.\n\nهل تريد المتابعة؟",
            ver,
            files.len(),
            list
        ))
        .set_buttons(rfd::MessageButtons::YesNo)
        .show();
    if sure != rfd::MessageDialogResult::Yes {
        return Ok(String::new());
    }

    // نسيب البيانات قبل ما نستبدل ملف التشغيل
    drop(lock(&state)?);
    let backup = sahl_core::update::apply_package(&app_dir, &files, &exe_name)?;

    // تشغيل النسخة الجديدة، وبعدين نقفل القديمة
    match std::process::Command::new(app_dir.join(&exe_name)).spawn() {
        Ok(_) => {
            sahl_core::update::cleanup(&backup);
            app.exit(0);
            Ok(String::new())
        }
        Err(e) => {
            let _ = backup.rollback();
            Err(format!(
                "الملفات اتغيرت بس تعذّر تشغيل النسخة الجديدة، فرجعت كل حاجة زي ما كانت: {}",
                e
            ))
        }
    }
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
            add_sub, rename_sub, reorder_sub, delete_sub,
            inv_view, item_info, inv_set_header, inv_add_line, inv_edit_line, inv_delete_line,
            inv_undo, inv_save, inv_delete, inv_go, inv_switch_kind,
            statement, tx_options, tx_detail, tx_defaults, tx_save_add, tx_save_transfer, tx_delete,
            stock_view, recon_view, recon_toggle, recon_set_name, recon_set_amount,
            recon_set_field, recon_add, recon_remove,
            export_stock_xlsx, export_statement_xlsx, db_export, db_import,
            names_export, names_import, reset_state, db_reset, update_run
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
