// طبقة البيانات المشتركة بين واجهة سطح المكتب القديمة (Slint) والجديدة (Tauri).
// مفيش أي حاجة للواجهة هنا: لا Slint ولا Tauri، بس قاعدة البيانات والقواعد.

use std::fs;

use serde::Serialize;

use crate::db::{db_has_data, load_db, open_db, save_db};
use crate::invoice::{available_for_sale, item_code, last_purchase_price, stock, InvSession, InvoiceView};
use crate::treasury::{
    delete_tx, ep_options, ep_parse, save_add, save_transfer, statement, tx_detail, EpOption, StmtRow,
    TxDto,
};
use crate::lists::{self, kind_from_str};
use crate::model::*;
use crate::paths::{db_path, legacy_json_path};
use crate::settings::{load_settings, NameAccount, NameItem, NamePerson, NamesFile, Settings};

pub struct Store {
    pub db: Db,
    pub settings: Settings,
    pub sess: InvSession,
    // التهيئة مسموحة بس بعد تصدير الأسماء وقاعدة البيانات (زي الواجهة القديمة)
    pub reset_names_done: bool,
    pub reset_db_done: bool,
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
        let settings = load_settings();
        // فتح جلسة الفواتير: بتضمن وجود مسودة شراء ومسودة بيع وظبط الافتراضيات
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let sess = InvSession::open(&mut db, &today);
        save_db(&conn, &db)
            .map_err(|e| format!("تعذّر حفظ قاعدة البيانات في:\n{}\n\n{}", path.display(), e))?;
        Ok(Store {
            db,
            settings,
            sess,
            reset_names_done: false,
            reset_db_done: false,
            conn,
        })
    }


    // نسخة من قاعدة البيانات في ملف تاني (VACUUM INTO = ملف نضيف ومضغوط)
    pub fn db_export(&mut self, path: &std::path::Path) -> Result<(), String> {
        // ممنوع التصدير فوق قاعدة البيانات الشغّالة نفسها
        if let (Ok(a), Ok(b)) = (fs::canonicalize(path), fs::canonicalize(db_path())) {
            if a == b {
                return Err("اختر ملفًا غير قاعدة البيانات الحالية".into());
            }
        }
        self.persist()?;
        if path.exists() {
            fs::remove_file(path).map_err(|e| format!("تعذّر استبدال الملف: {}", e))?;
        }
        let p = path.to_string_lossy().replace('\'', "''");
        self.conn
            .execute(&format!("VACUUM INTO '{}'", p), [])
            .map_err(|e| format!("تعذّر تصدير القاعدة: {}", e))?;
        self.reset_db_done = true;
        Ok(())
    }

    // استبدال كل البيانات ببيانات ملف تاني
    pub fn db_import(&mut self, path: &std::path::Path) -> Result<(), String> {
        let src = rusqlite::Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(|e| format!("تعذّر فتح الملف: {}", e))?;
        if !db_has_data(&src).unwrap_or(false) {
            return Err("الملف ليس قاعدة بيانات المحاسبة (أو فاضي)".into());
        }
        let mut db = load_db(&src).map_err(|e| format!("تعذّر قراءة الملف: {}", e))?;
        db.migrate();
        self.db = db;
        // جلسة الفواتير من الأول: مسودة شراء ومسودة بيع وظبط الافتراضيات
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        self.sess = InvSession::open(&mut self.db, &today);
        self.persist()?;
        Ok(())
    }

    pub fn persist(&self) -> Result<(), String> {
        save_db(&self.conn, &self.db)
            .map_err(|e| format!("تعذّر حفظ البيانات: {} — آخر تعديل لسه مش محفوظ على القرص", e))
    }

    pub fn save_settings(&self) -> Result<(), String> {
        crate::settings::save_settings_file(&self.settings)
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


    // استيراد الأسماء (المنطق في crate::settings::import_names)
    pub fn import_names(&mut self, file: &NamesFile) -> Result<String, String> {
        let msg = crate::settings::import_names(&mut self.db, file)?;
        self.persist()?;
        Ok(msg)
    }

    // تصدير الأسماء اتعمل: التهيئة بقت مسموحة من ناحية الأسماء
    pub fn names_exported(&mut self) {
        self.reset_names_done = true;
    }

    // تهيئة البرنامج: مسح كل البيانات والبدء من جديد
    pub fn db_reset(&mut self) -> Result<(), String> {
        if !(self.reset_names_done && self.reset_db_done) {
            return Err("صدّر ملف الأسماء وقاعدة البيانات أولاً".into());
        }
        let mut db = Db::default();
        db.migrate();
        self.db = db;
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        self.sess = InvSession::open(&mut self.db, &today);
        self.persist()?;
        self.reset_names_done = false;
        self.reset_db_done = false;
        Ok(())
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

// ====================== الفواتير (التبويب الثاني) ======================

#[derive(Serialize, Clone)]
pub struct ItemInfoDto {
    pub id: u32,
    pub name: String,
    pub service: bool,
    pub code: usize,
    pub stock: f64,
    pub available: f64,
    pub last_price: Option<f64>,
    pub price_text: String,
}

impl Store {
    pub fn inv_view(&self) -> InvoiceView {
        self.sess.view(&self.db)
    }

    pub fn item_info(&self, item: u32) -> Option<ItemInfoDto> {
        let it = self.db.items.iter().find(|i| i.id == item)?;
        let last = last_purchase_price(&self.db, item);
        Some(ItemInfoDto {
            id: it.id,
            name: it.name.clone(),
            service: it.service,
            code: item_code(&self.db, it.id),
            stock: stock(&self.db, it.id),
            available: available_for_sale(&self.db, it.id),
            last_price: last,
            price_text: last.map(crate::text::fmt_money).unwrap_or_default(),
        })
    }

    pub fn inv_set_header(
        &mut self,
        date: Option<String>,
        account: Option<Option<u32>>,
        sub: Option<Option<u32>>,
        treasury: Option<Option<u32>>,
        notes: Option<String>,
    ) -> Result<InvoiceView, String> {
        self.sess
            .set_header(&mut self.db, date, account, sub, treasury, notes)?;
        self.persist()?;
        Ok(self.sess.view(&self.db))
    }

    pub fn inv_add_line(&mut self, item: u32, qty: String, price: String) -> Result<InvoiceView, String> {
        self.sess.add_line(&mut self.db, item, &qty, &price)?;
        self.persist()?;
        Ok(self.sess.view(&self.db))
    }

    pub fn inv_edit_line(&mut self, row: usize, qty: String, price: String) -> Result<InvoiceView, String> {
        self.sess.apply_edit(&mut self.db, row, &qty, &price)?;
        self.persist()?;
        Ok(self.sess.view(&self.db))
    }

    pub fn inv_delete_line(&mut self, row: usize) -> Result<InvoiceView, String> {
        self.sess.delete_line(&mut self.db, row)?;
        self.persist()?;
        Ok(self.sess.view(&self.db))
    }

    pub fn inv_undo(&mut self) -> Result<InvoiceView, String> {
        self.sess.undo(&mut self.db)?;
        self.persist()?;
        Ok(self.sess.view(&self.db))
    }

    pub fn inv_save(&mut self) -> Result<InvoiceView, String> {
        self.sess.save(&mut self.db)?;
        self.persist()?;
        Ok(self.sess.view(&self.db))
    }

    pub fn inv_delete(&mut self) -> Result<InvoiceView, String> {
        self.sess.delete_invoice(&mut self.db)?;
        self.persist()?;
        Ok(self.sess.view(&self.db))
    }

    pub fn inv_go(&mut self, dir: i32) -> Result<InvoiceView, String> {
        self.sess.go(&self.db, dir);
        Ok(self.sess.view(&self.db))
    }

    pub fn inv_switch_kind(&mut self, kind: u8) -> Result<InvoiceView, String> {
        self.sess.switch_kind(&mut self.db, kind);
        self.persist()?;
        Ok(self.sess.view(&self.db))
    }
}

// ====================== كشف الخزينة ======================

#[derive(Serialize, Clone)]
pub struct StatementDto {
    pub rows: Vec<StmtRow>,
    pub summary: String,
    pub tid: u32,
    pub from: String,
    pub to: String,
    pub all_tr: u32,
    pub other_tr: u32,
}

impl Store {
    pub fn statement(&self, tid: u32, from: &str, to: &str) -> Result<StatementDto, String> {
        let f = crate::text::parse_date(from).ok_or("تاريخ البداية لازم يكون بالشكل 2026-11-11")?;
        let t = crate::text::parse_date(to).ok_or("تاريخ النهاية لازم يكون بالشكل 2026-11-11")?;
        if t < f {
            return Err("تاريخ النهاية قبل البداية".into());
        }
        let (rows, summary) = statement(&self.db, tid, f, t);
        Ok(StatementDto {
            rows,
            summary,
            tid,
            from: f.format("%Y-%m-%d").to_string(),
            to: t.format("%Y-%m-%d").to_string(),
            all_tr: ALL_TR,
            other_tr: OTHER_TR,
        })
    }
}

// ====================== حركات الخزينة: إضافة / تحويل / حذف ======================

#[derive(Serialize, Clone)]
pub struct TxDefaults {
    pub date: String,
    pub bank: String,
}

impl Store {
    pub fn tx_options(&self) -> Vec<EpOption> {
        ep_options(&self.db)
    }

    pub fn tx_detail(&self, no: u32) -> Option<TxDto> {
        tx_detail(&self.db, no)
    }

    pub fn tx_defaults(&self) -> TxDefaults {
        TxDefaults {
            date: self.sess.session_date.clone(),
            bank: crate::invoice::default_treasury(&self.db)
                .map(|id| crate::lists::name_of(&self.db.treasuries, Some(id)))
                .unwrap_or_default(),
        }
    }

    pub fn tx_save_add(
        &mut self,
        cur: Option<u32>,
        date: &str,
        amount: &str,
        notes: &str,
    ) -> Result<String, String> {
        let msg = save_add(&mut self.db, cur, date, amount, notes)?;
        self.persist()?;
        Ok(msg)
    }

    pub fn tx_save_transfer(
        &mut self,
        cur: Option<u32>,
        from: &str,
        to: &str,
        date: &str,
        amount: &str,
        notes: &str,
    ) -> Result<String, String> {
        let f = ep_parse(from).ok_or("اختر الجهة المحوَّل منها (خزينة أو حساب فرعي)")?;
        let t = ep_parse(to).ok_or("اختر الجهة المحوَّل إليها (خزينة أو حساب فرعي)")?;
        let msg = save_transfer(&mut self.db, cur, f, t, date, amount, notes)?;
        self.persist()?;
        Ok(msg)
    }

    pub fn tx_delete(&mut self, no: u32) -> Result<String, String> {
        delete_tx(&mut self.db, no)?;
        self.persist()?;
        Ok("تم حذف الحركة".to_string())
    }
}

// ====================== تقرير حركة المخزن ======================

#[derive(Serialize, Clone)]
pub struct StockViewDto {
    pub rows: Vec<crate::stock::StockRowDto>,
    pub summary: String,
    pub from: String,
    pub to: String,
}

impl Store {
    pub fn stock_view(&self, from: &str, to: &str) -> Result<StockViewDto, String> {
        let f = crate::text::parse_date(from).ok_or("تاريخ البداية غير صحيح")?;
        let t = crate::text::parse_date(to).ok_or("تاريخ النهاية غير صحيح")?;
        if f > t {
            return Err("تاريخ البداية بعد تاريخ النهاية".into());
        }
        let (rows, summary) = crate::stock::stock_view(&self.db, f, t);
        Ok(StockViewDto {
            rows,
            summary,
            from: f.format("%Y-%m-%d").to_string(),
            to: t.format("%Y-%m-%d").to_string(),
        })
    }
}

// ====================== المركز المالي (المطابقة) ======================

impl Store {
    pub fn recon_view(&self) -> crate::recon::ReconView {
        crate::recon::recon_view(&self.db)
    }

    pub fn recon_toggle(&mut self, index: usize) -> Result<crate::recon::ReconView, String> {
        crate::recon::toggle(&mut self.db, index)?;
        self.persist()?;
        Ok(crate::recon::recon_view(&self.db))
    }

    pub fn recon_set_name(&mut self, grp: u8, index: usize, name: &str) -> Result<crate::recon::ReconView, String> {
        crate::recon::set_name(&mut self.db, grp, index, name)?;
        self.persist()?;
        Ok(crate::recon::recon_view(&self.db))
    }

    pub fn recon_set_amount(&mut self, grp: u8, index: usize, amount: &str) -> Result<crate::recon::ReconView, String> {
        crate::recon::set_amount(&mut self.db, grp, index, amount)?;
        self.persist()?;
        Ok(crate::recon::recon_view(&self.db))
    }

    pub fn recon_set_field(&mut self, which: u8, value: &str) -> Result<crate::recon::ReconView, String> {
        crate::recon::set_field(&mut self.db, which, value)?;
        self.persist()?;
        Ok(crate::recon::recon_view(&self.db))
    }

    pub fn recon_add(&mut self, grp: u8) -> Result<crate::recon::ReconView, String> {
        crate::recon::add_item(&mut self.db, grp)?;
        self.persist()?;
        Ok(crate::recon::recon_view(&self.db))
    }

    pub fn recon_remove(&mut self, grp: u8, index: usize) -> Result<crate::recon::ReconView, String> {
        crate::recon::remove_item(&mut self.db, grp, index);
        self.persist()?;
        Ok(crate::recon::recon_view(&self.db))
    }
}
