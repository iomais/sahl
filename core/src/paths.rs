use std::path::PathBuf;

// قاعدة البيانات الأساسية (SQLite). ملف JSON القديم بيتقري مرة واحدة ويتنقل لها.
pub const DB_FILE: &str = "accounting.db";

pub const DATA_FILE: &str = "accounting_data.json";

pub const SETTINGS_FILE: &str = "accounting_settings.json";

// مجلد البرنامج = مجلد ملف التشغيل نفسه. المسارات بقت مبنية عليه، مش على مجلد التشغيل،
// عشان اختصار على سطح المكتب بـ"بدء التشغيل" مختلف ما يفتحش دفتر تاني فاضي.
pub fn app_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn db_path() -> PathBuf {
    app_dir().join(DB_FILE)
}

pub fn legacy_json_path() -> PathBuf {
    app_dir().join(DATA_FILE)
}

pub fn settings_path() -> PathBuf {
    app_dir().join(SETTINGS_FILE)
}

// الاسم المقترح لملف نسخة قاعدة البيانات
pub fn db_backup_name() -> String {
    format!("قاعدة بيانات المحاسبة {}.db", chrono::Local::now().format("%Y-%m-%d"))
}
