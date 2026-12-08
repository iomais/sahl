// طبقة البيانات المشتركة بين واجهة سطح المكتب القديمة (Slint) والجديدة (Tauri).
// مفيش أي حاجة للواجهة هنا: لا Slint ولا Tauri، بس قاعدة البيانات والقواعد.

use std::fs;

use serde::Serialize;

use crate::db::{db_has_data, load_db, open_db, save_db};
use crate::lists::{self, kind_from_str};
use crate::model::*;
use crate::paths::{db_path, legacy_json_path, settings_path};
use crate::settings::{load_settings, NamesFile};

pub struct Store {
    pub db: Db,
    pub settings: Settings,
    conn: rusqlite::Connection,
}

// ====================== أشكال البيانات للواجهة ======================

#[derive(Serialize, Clone)]
pub struct SubDto {
    pub index: usize,
    pub id: u32,
    pub name: String,
}

#[derive(Serialize, Clone)]
pub struct ItemDto {
    pub index: usize,
    pub id: u32,
    pub name: String,
    pub service: bool,
}

#[derive(Serialize, Clone)]
pub struct AccountDto {
    pub index: usize,
    pub id: u32,
    pub name: String,
    pub subs: Vec<SubDto>,
}

#[derive(Serialize, Clone)]
pub struct TreasuryDto {
    pub index: usize,
    pub id: u32,
    pub name: String,
}

#[derive(Serialize, Clone)]
pub struct PersonDto {
    pub index: usize,
    pub id: u32,
    pub name: String,
    pub supplier: bool,
    pub customer: bool,
    pub employee: bool,
}

#[derive(Serialize, Clone)]
pub struct ListsDto {
    pub items: Vec<ItemDto>,
    pub accounts: Vec<AccountDto>,
    pub treasuries: Vec<TreasuryDto>,
    pub persons: Vec<PersonDto>,
    pub db_path: String,
}

impl Store {
    /// يفتح قاعدة البيانات في مجلد البرنامج. لو مش قادرة تفتح أو تتكتب، بيرجع رسالة واضحة.
    pub fn open() -> Result<Self, String> {
        let path = db_path();
        let db_str = path.to_string_lossy().to_string();
        let conn = open_db(&db_str).map_err(|e| {
            format!(
                "تعذّر فتح قاعدة البيانات:\n{}\n\n{}\n\nاتأكد إن المجلد موجود وإن الملف مش مفتوح في برنامج تاني، وإن لك صلاحية كتابة فيه.",
                path.display(),
                e
            )
        })?;
        let mut db: Db = if db_has_data(&conn).unwrap_or(false) {
            load_db(&conn).unwrap_or_default()
        } else {
            // أول تشغيل بعد التحويل لـ SQLite: انقل بيانات JSON القديمة (لو موجودة)
            fs::read_to_string(legacy_json_path())
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default()
        };
        db.migrate();
        save_db(&conn, &db)
            .map_err(|e| format!("تعذّر حفظ قاعدة البيانات في:\n{}\n\n{}", path.display(), e))?;
        let settings = load_settings();
        Ok(Store { db, settings, conn })
    }

    pub fn persist(&self) -> Result<(), String> {
        save_db(&self.conn, &self.db)
            .map_err(|e| format!("تعذّر حفظ البيانات: {} — آخر تعديل لسه مش محفوظ على القرص", e))
    }

    pub fn save_settings(&self) -> Result<(), String> {
        let s = serde_json::to_string_pretty(&self.settings)
            .map_err(|e| format!("تعذّر تجهيز الإعدادات: {}", e))?;
        fs::write(settings_path(), s).map_err(|e| format!("تعذّر حفظ الإعدادات: {}", e))
    }

    pub fn lists(&self) -> ListsDto {
        ListsDto {
            items: self
                .db
                .items
                .iter()
                .enumerate()
                .map(|(index, n)| ItemDto {
                    index,
                    id: n.id,
                    name: n.name.clone(),
                    service: n.service,
                })
                .collect(),
            accounts: self
                .db
                .accounts
                .iter()
                .enumerate()
                .map(|(index, a)| AccountDto {
                    index,
                    id: a.id,
                    name: a.name.clone(),
                    subs: a
                        .subs
                        .iter()
                        .enumerate()
                        .map(|(index, s)| SubDto {
                            index,
                            id: s.id,
                            name: s.name.clone(),
                        })
                        .collect(),
                })
                .collect(),
            treasuries: self
                .db
                .treasuries
                .iter()
                .enumerate()
                .map(|(index, t)| TreasuryDto {
                    index,
                    id: t.id,
                    name: t.name.clone(),
                })
                .collect(),
            persons: self
                .db
                .persons
                .iter()
                .enumerate()
                .map(|(index, p)| PersonDto {
                    index,
                    id: p.id,
                    name: p.name.clone(),
                    supplier: p.supplier,
                    customer: p.customer,
                    employee: p.employee,
                })
                .collect(),
            db_path: db_path().display().to_string(),
        }
    }

    // ====================== التبويب الأول ======================

    pub fn add(&mut self, kind: &str, name: &str) -> Result<ListsDto, String> {
        let k = kind_from_str(kind)?;
        match k {
            lists::KIND_ITEMS => lists::add_named(&mut self.db.items, name, &mut self.db.next_item_id)?,
            lists::KIND_ACCOUNTS => {
                lists::add_named(&mut self.db.accounts, name, &mut self.db.next_account_id)?
            }
            lists::KIND_TREASURIES => {
                lists::add_named(&mut self.db.treasuries, name, &mut self.db.next_treasury_id)?
            }
            _ => lists::add_person(&mut self.db.persons, name)?,
        }
        self.persist()?;
        Ok(self.lists())
    }

    pub fn rename(&mut self, kind: &str, index: i32, name: &str) -> Result<ListsDto, String> {
        let k = kind_from_str(kind)?;
        lists::rename_in_list(&mut self.db, k, index, name)?;
        self.persist()?;
        Ok(self.lists())
    }

    pub fn reorder(&mut self, kind: &str, from: i32, to: i32) -> Result<ListsDto, String> {
        let k = kind_from_str(kind)?;
        lists::reorder_in_list(&mut self.db, k, from, to)?;
        self.persist()?;
        Ok(self.lists())
    }

    pub fn delete(&mut self, kind: &str, index: i32) -> Result<ListsDto, String> {
        let k = kind_from_str(kind)?;
        lists::delete_from_list(&mut self.db, k, index)?;
        self.persist()?;
        Ok(self.lists())
    }

    pub fn set_item(&mut self, id: u32, name: &str, service: bool) -> Result<ListsDto, String> {
        lists::save_item(&mut self.db, id, name, service)?;
        self.persist()?;
        Ok(self.lists())
    }

    pub fn set_person(
        &mut self,
        id: u32,
        name: &str,
        supplier: bool,
        customer: bool,
        employee: bool,
    ) -> Result<ListsDto, String> {
        lists::save_person(&mut self.db, id, name, supplier, customer, employee)?;
        self.persist()?;
        Ok(self.lists())
    }

    pub fn add_sub(&mut self, account_index: usize, name: &str) -> Result<ListsDto, String> {
        lists::add_sub(&mut self.db, account_index, name)?;
        self.persist()?;
        Ok(self.lists())
    }

    pub fn rename_sub(
        &mut self,
        account_index: usize,
        sub_index: i32,
        name: &str,
    ) -> Result<ListsDto, String> {
        lists::rename_sub(&mut self.db, account_index, sub_index, name)?;
        self.persist()?;
        Ok(self.lists())
    }

    pub fn reorder_sub(
        &mut self,
        account_index: usize,
        from: i32,
        to: i32,
    ) -> Result<ListsDto, String> {
        lists::reorder_sub(&mut self.db, account_index, from, to)?;
        self.persist()?;
        Ok(self.lists())
    }

    pub fn delete_sub(&mut self, account_index: usize, sub_index: i32) -> Result<ListsDto, String> {
        lists::delete_sub(&mut self.db, account_index, sub_index)?;
        self.persist()?;
        Ok(self.lists())
    }

    // ====================== الأسماء (تصدير) ======================

    pub fn export_names(&mut self) -> Result<NamesFile, String> {
        Ok(NamesFile {
            items: self
                .db
                .items
                .iter()
                .map(|n| NameItem {
                    name: n.name.clone(),
                    service: n.service,
                })
                .collect(),
            accounts: self
                .db
                .accounts
                .iter()
                .map(|a| NameAccount {
                    name: a.name.clone(),
                    subs: a.subs.iter().map(|s| s.name.clone()).collect(),
                    person_subs: vec![],
                })
                .collect(),
            treasuries: self.db.treasuries.iter().map(|t| t.name.clone()).collect(),
            persons: self
                .db
                .persons
                .iter()
                .map(|p| NamePerson {
                    name: p.name.clone(),
                    supplier: p.supplier,
                    customer: p.customer,
                    employee: p.employee,
                })
                .collect(),
        })
    }
}
