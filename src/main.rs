#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use chrono::{Datelike, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use rust_xlsxwriter::{Color, Format, FormatAlign, FormatBorder, Workbook, XlsxError};
use slint::{ModelRc, SharedString, VecModel, Weak};
use rusqlite::{params, Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::{cell::RefCell, collections::{HashMap, HashSet}, fs, rc::Rc};

slint::include_modules!();

// قاعدة البيانات الأساسية (SQLite). ملف JSON القديم بيتقري مرة واحدة ويتنقل لها.
const DB_FILE: &str = "accounting.db";
const DATA_FILE: &str = "accounting_data.json";
const SETTINGS_FILE: &str = "accounting_settings.json";
// تأثير فاتورة الشراء على رصيد الخزينة في الكشف:
// -1.0 = الشراء ينقص رصيد الخزينة (الرصيد = السابق + وارد - منصرف)، وده المناسب بعد إضافة الإضافات والتحويلات
//  1.0 = الشراء يزيد الرصيد (الوضع القديم)
const PURCHASE_SIGN: f64 = -1.0;
// أسماء الخزينة اللي بتتحسب "البنك"
const BANK_NAMES: [&str; 2] = ["خزينة البنك", "البنك"];
// أصناف خدمية (بدون كمية) بتتعلّم تلقائيًا وبتتستبعد من تقرير المخزن
const SERVICE_NAMES: [&str; 2] = ["خدمات", "خدمة"];
const DEFAULT_TREASURY: &str = "درج النقدية";
// معرّف خاص في كشف الخزينة معناه "الكل" (كل الخزائن)
const ALL_TR: u32 = 0;
// معرّف خاص في كشف الخزينة معناه "أخرى" (طرف الشخص في تحويلات خزينة↔شخص، وتحويلات الأشخاص لو مفيش "درج نقدية")
const OTHER_TR: u32 = u32::MAX;
const MONTHS: [&str; 12] = [
    "يناير", "فبراير", "مارس", "أبريل", "مايو", "يونيو",
    "يوليو", "أغسطس", "سبتمبر", "أكتوبر", "نوفمبر", "ديسمبر",
];

// ====================== البيانات ======================

#[derive(Clone, Serialize, Deserialize)]
struct Named {
    id: u32, // معرّف داخلي ثابت (لا يتغير مع السحب). الرقم المعروض = الترتيب في القائمة
    name: String,
    #[serde(default)]
    service: bool, // للأصناف فقط: صنف خدمي (بدون كمية) يُستبعد من تقرير المخزن
    #[serde(default)]
    last_price: Option<f64>, // آخر سعر شراء (لكل الأصناف ما عدا الخدمية) لملء السعر تلقائي في فاتورة الشراء
    #[serde(default)]
    subs: Vec<Named>, // للحسابات فقط: الحسابات الفرعية (معرّفها فريد داخل الحساب الأساسي)
}

#[derive(Clone, Serialize, Deserialize)]
struct Line {
    item: u32, // المعرّف الثابت للصنف
    qty: f64,
    price: f64,
}

#[derive(Clone, Serialize, Deserialize)]
struct Invoice {
    #[serde(default)]
    kind: u8, // 0 فاتورة شراء، 1 فاتورة بيع
    no: u32,
    date: String,
    account: Option<u32>,  // المعرّف الثابت للحساب
    #[serde(default)]
    sub: Option<u32>,      // المعرّف الثابت للحساب الفرعي (داخل الحساب الأساسي)
    treasury: Option<u32>, // المعرّف الثابت للخزينة
    notes: String,
    lines: Vec<Line>,
    saved: bool,
}

// إضافة للبنك (from = None) أو تحويل بين خزينتين
#[derive(Clone, Serialize, Deserialize)]
struct TreasuryTx {
    no: u32,
    date: String,
    from: Option<u32>,
    to: u32,
    amount: f64,
    notes: String,
}

// شخص (مورد / عميل / موظف) — ممكن تجتمع أكتر من صفة
#[derive(Clone, Serialize, Deserialize)]
struct Person {
    id: u32,
    name: String,
    #[serde(default)]
    employee: bool,
    #[serde(default)]
    supplier: bool,
    #[serde(default)]
    customer: bool,
}

// تحويل يكون أحد طرفيه (أو كلاهما) حسابًا فرعيًا: حساب فرعي ← حساب فرعي، خزينة ← حساب فرعي، حساب فرعي ← خزينة
// الحساب الفرعي = حساب رئيسي + حساب فرعي. لو from_tr / to_tr موجود فالطرف خزينة (وحقول الحساب = 0)
#[derive(Clone, Serialize, Deserialize)]
struct PersonTx {
    no: u32,
    date: String,
    from_acc: u32,
    from_sub: u32,
    to_acc: u32,
    to_sub: u32,
    #[serde(default)]
    from_tr: Option<u32>,
    #[serde(default)]
    to_tr: Option<u32>,
    amount: f64,
    notes: String,
}

// طرف التحويل في نافذة التحويل: خزينة، أو حساب فرعي (حساب رئيسي + حساب فرعي)
#[derive(Clone, Copy, PartialEq)]
enum Ep {
    Tr(u32),
    Per(u32, u32),
}

// عنصر في القائمة الرئيسية لنافذة اختيار طرف التحويل: خزينة، أو حساب رئيسي له حسابات فرعية (موضعه في القائمة)
#[derive(Clone, Copy)]
enum TreeEntry {
    Tr(usize),
    Acc(usize),
}

impl PersonTx {
    fn from_ep(&self) -> Ep {
        match self.from_tr {
            Some(t) => Ep::Tr(t),
            None => Ep::Per(self.from_acc, self.from_sub),
        }
    }
    fn to_ep(&self) -> Ep {
        match self.to_tr {
            Some(t) => Ep::Tr(t),
            None => Ep::Per(self.to_acc, self.to_sub),
        }
    }
}

// بند في المطابقة (بنك فعلي أو بند إضافي): اسم + مبلغ (ممكن يكون بالسالب)
#[derive(Clone, Default, Serialize, Deserialize)]
struct ReconItem {
    name: String,
    amount: f64,
}

// المطابقة: اللي معاك فعليًا + المستحقات = اللي البرنامج بيقول إنه موجود، والصافي لازم يكون صفر
#[derive(Clone, Default, Serialize, Deserialize)]
struct Recon {
    #[serde(default)]
    extras: Vec<ReconItem>, // بنود إضافية داخل المستحقات (مصاريف، توفير...)
    #[serde(default)]
    banks: Vec<ReconItem>, // البنوك الفعلية (تفصيل)
    #[serde(default)]
    cash: f64, // النقدية في اليد
    #[serde(default)]
    prog_bank: f64, // بنك البرنامج
    #[serde(default)]
    prog_cash: f64, // نقدية البرنامج
    #[serde(default)]
    off: Vec<(u32, u32)>, // حسابات فرعية (حساب، فرعي) مستبعدة من المطابقة. الأصل: كلها داخلة
}

#[derive(Default, Serialize, Deserialize)]
struct Db {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    persons: Vec<Person>,
    #[serde(default)]
    person_tx: Vec<PersonTx>,
    #[serde(default)]
    transactions: Vec<TreasuryTx>,
    #[serde(default)]
    main_account: Option<u32>, // الحساب الرئيس: الافتراضي في الفواتير
    #[serde(default)]
    recon: Recon,
    // عدادات تصاعدية لا يعاد استخدامها بعد حذف آخر عنصر، حتى لا تتصادم مع سجلات التراجع.
    #[serde(default)]
    next_item_id: u32,
    #[serde(default)]
    next_account_id: u32,
    #[serde(default)]
    next_treasury_id: u32,
    items: Vec<Named>,
    accounts: Vec<Named>,
    treasuries: Vec<Named>,
    invoices: Vec<Invoice>,
}

// ====================== SQLite ======================

fn init_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT);
         CREATE TABLE IF NOT EXISTS items (
             pos INTEGER NOT NULL, id INTEGER PRIMARY KEY, name TEXT NOT NULL,
             service INTEGER NOT NULL DEFAULT 0, last_price REAL);
         CREATE TABLE IF NOT EXISTS accounts (
             pos INTEGER NOT NULL, id INTEGER PRIMARY KEY, name TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS sub_accounts (
             account_id INTEGER NOT NULL, pos INTEGER NOT NULL, id INTEGER NOT NULL, name TEXT NOT NULL,
             PRIMARY KEY (account_id, id));
         CREATE TABLE IF NOT EXISTS treasuries (
             pos INTEGER NOT NULL, id INTEGER PRIMARY KEY, name TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS invoices (
             pos INTEGER PRIMARY KEY, kind INTEGER NOT NULL, no INTEGER NOT NULL, date TEXT NOT NULL,
             account INTEGER, sub INTEGER, treasury INTEGER, notes TEXT NOT NULL DEFAULT '',
             saved INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS invoice_lines (
             inv_pos INTEGER NOT NULL, pos INTEGER NOT NULL, item INTEGER NOT NULL,
             qty REAL NOT NULL, price REAL NOT NULL, PRIMARY KEY (inv_pos, pos));
         CREATE TABLE IF NOT EXISTS treasury_tx (
             no INTEGER PRIMARY KEY, date TEXT NOT NULL, from_id INTEGER, to_id INTEGER NOT NULL,
             amount REAL NOT NULL, notes TEXT NOT NULL DEFAULT '');
         CREATE TABLE IF NOT EXISTS persons (
             pos INTEGER NOT NULL, id INTEGER PRIMARY KEY, name TEXT NOT NULL,
             employee INTEGER NOT NULL DEFAULT 0, supplier INTEGER NOT NULL DEFAULT 0, customer INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS person_tx (
             no INTEGER PRIMARY KEY, date TEXT NOT NULL, from_acc INTEGER NOT NULL, from_sub INTEGER NOT NULL,
             to_acc INTEGER NOT NULL, to_sub INTEGER NOT NULL, amount REAL NOT NULL, notes TEXT NOT NULL DEFAULT '',
             from_tr INTEGER, to_tr INTEGER);",
    )?;
    // قواعد قديمة: أضف طرف الخزينة لتحويلات الأشخاص
    let _ = conn.execute("ALTER TABLE person_tx ADD COLUMN from_tr INTEGER", []);
    let _ = conn.execute("ALTER TABLE person_tx ADD COLUMN to_tr INTEGER", []);
    Ok(())
}

fn open_db(path: &str) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    init_schema(&conn)?;
    Ok(conn)
}

// فيه بيانات محفوظة؟ (بنكتب version في meta مع كل حفظ)
fn db_has_data(conn: &Connection) -> rusqlite::Result<bool> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM meta", [], |r| r.get(0))?;
    Ok(n > 0)
}

// بيكتب كل البيانات في معاملة واحدة (يا كلها يا ولا حاجة)
fn save_db(conn: &Connection, db: &Db) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    for t in [
        "meta", "items", "accounts", "sub_accounts", "treasuries", "invoices", "invoice_lines", "treasury_tx",
        "persons", "person_tx",
    ] {
        tx.execute(&format!("DELETE FROM {}", t), [])?;
    }
    tx.execute("INSERT INTO meta (key, value) VALUES ('version', ?1)", params![db.version.to_string()])?;
    if let Some(m) = db.main_account {
        tx.execute("INSERT INTO meta (key, value) VALUES ('main_account', ?1)", params![m.to_string()])?;
    }
    if let Ok(j) = serde_json::to_string(&db.recon) {
        tx.execute("INSERT INTO meta (key, value) VALUES ('recon', ?1)", params![j])?;
    }
    tx.execute("INSERT INTO meta (key, value) VALUES ('next_item_id', ?1)", params![db.next_item_id.to_string()])?;
    tx.execute("INSERT INTO meta (key, value) VALUES ('next_account_id', ?1)", params![db.next_account_id.to_string()])?;
    tx.execute("INSERT INTO meta (key, value) VALUES ('next_treasury_id', ?1)", params![db.next_treasury_id.to_string()])?;
    {
        let mut st = tx.prepare("INSERT INTO items (pos, id, name, service, last_price) VALUES (?1, ?2, ?3, ?4, ?5)")?;
        for (p, n) in db.items.iter().enumerate() {
            st.execute(params![p as i64, n.id, n.name, n.service, n.last_price])?;
        }
        let mut sa = tx.prepare("INSERT INTO accounts (pos, id, name) VALUES (?1, ?2, ?3)")?;
        let mut ss = tx.prepare("INSERT INTO sub_accounts (account_id, pos, id, name) VALUES (?1, ?2, ?3, ?4)")?;
        for (p, a) in db.accounts.iter().enumerate() {
            sa.execute(params![p as i64, a.id, a.name])?;
            for (q, s) in a.subs.iter().enumerate() {
                ss.execute(params![a.id, q as i64, s.id, s.name])?;
            }
        }
        let mut stt = tx.prepare("INSERT INTO treasuries (pos, id, name) VALUES (?1, ?2, ?3)")?;
        for (p, n) in db.treasuries.iter().enumerate() {
            stt.execute(params![p as i64, n.id, n.name])?;
        }
        let mut si = tx.prepare(
            "INSERT INTO invoices (pos, kind, no, date, account, sub, treasury, notes, saved)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?;
        let mut sl = tx.prepare("INSERT INTO invoice_lines (inv_pos, pos, item, qty, price) VALUES (?1, ?2, ?3, ?4, ?5)")?;
        for (p, i) in db.invoices.iter().enumerate() {
            si.execute(params![p as i64, i.kind, i.no, i.date, i.account, i.sub, i.treasury, i.notes, i.saved])?;
            for (q, l) in i.lines.iter().enumerate() {
                sl.execute(params![p as i64, q as i64, l.item, l.qty, l.price])?;
            }
        }
        let mut sx = tx.prepare(
            "INSERT INTO treasury_tx (no, date, from_id, to_id, amount, notes) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for t in &db.transactions {
            sx.execute(params![t.no, t.date, t.from, t.to, t.amount, t.notes])?;
        }
        let mut sp = tx.prepare(
            "INSERT INTO persons (pos, id, name, employee, supplier, customer) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for (p, x) in db.persons.iter().enumerate() {
            sp.execute(params![p as i64, x.id, x.name, x.employee, x.supplier, x.customer])?;
        }
        let mut spt = tx.prepare(
            "INSERT INTO person_tx (no, date, from_acc, from_sub, to_acc, to_sub, amount, notes, from_tr, to_tr)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )?;
        for t in &db.person_tx {
            spt.execute(params![t.no, t.date, t.from_acc, t.from_sub, t.to_acc, t.to_sub, t.amount, t.notes, t.from_tr, t.to_tr])?;
        }
    }
    tx.commit()
}

fn row_named(r: &rusqlite::Row<'_>) -> rusqlite::Result<Named> {
    Ok(Named { id: r.get(0)?, name: r.get(1)?, service: false, last_price: None, subs: vec![] })
}

fn load_db(conn: &Connection) -> rusqlite::Result<Db> {
    let mut db = Db::default();
    let meta = |k: &str| -> Option<String> {
        conn.query_row("SELECT value FROM meta WHERE key = ?1", params![k], |r| r.get::<_, String>(0))
            .ok()
    };
    db.version = meta("version").and_then(|v| v.parse().ok()).unwrap_or(0);
    db.main_account = meta("main_account").and_then(|v| v.parse().ok());
    db.recon = meta("recon").and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    db.next_item_id = meta("next_item_id").and_then(|v| v.parse().ok()).unwrap_or(0);
    db.next_account_id = meta("next_account_id").and_then(|v| v.parse().ok()).unwrap_or(0);
    db.next_treasury_id = meta("next_treasury_id").and_then(|v| v.parse().ok()).unwrap_or(0);

    db.items = conn
        .prepare("SELECT id, name, service, last_price FROM items ORDER BY pos")?
        .query_map([], |r| {
            Ok(Named {
                id: r.get(0)?,
                name: r.get(1)?,
                service: r.get(2)?,
                last_price: r.get(3)?,
                subs: vec![],
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut accs = conn
        .prepare("SELECT id, name FROM accounts ORDER BY pos")?
        .query_map([], row_named)?
        .collect::<Result<Vec<_>, _>>()?;
    {
        let mut ss = conn.prepare("SELECT id, name FROM sub_accounts WHERE account_id = ?1 ORDER BY pos")?;
        for a in &mut accs {
            a.subs = ss.query_map(params![a.id], row_named)?.collect::<Result<Vec<_>, _>>()?;
        }
    }
    db.accounts = accs;

    db.treasuries = conn
        .prepare("SELECT id, name FROM treasuries ORDER BY pos")?
        .query_map([], row_named)?
        .collect::<Result<Vec<_>, _>>()?;

    let heads = conn
        .prepare("SELECT pos, kind, no, date, account, sub, treasury, notes, saved FROM invoices ORDER BY pos")?
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                Invoice {
                    kind: r.get(1)?,
                    no: r.get(2)?,
                    date: r.get(3)?,
                    account: r.get(4)?,
                    sub: r.get(5)?,
                    treasury: r.get(6)?,
                    notes: r.get(7)?,
                    lines: vec![],
                    saved: r.get(8)?,
                },
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    {
        let mut sl = conn.prepare("SELECT item, qty, price FROM invoice_lines WHERE inv_pos = ?1 ORDER BY pos")?;
        for (pos, mut inv) in heads {
            inv.lines = sl
                .query_map(params![pos], |r| Ok(Line { item: r.get(0)?, qty: r.get(1)?, price: r.get(2)? }))?
                .collect::<Result<Vec<_>, _>>()?;
            db.invoices.push(inv);
        }
    }

    db.transactions = conn
        .prepare("SELECT no, date, from_id, to_id, amount, notes FROM treasury_tx ORDER BY no")?
        .query_map([], |r| {
            Ok(TreasuryTx {
                no: r.get(0)?,
                date: r.get(1)?,
                from: r.get(2)?,
                to: r.get(3)?,
                amount: r.get(4)?,
                notes: r.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    db.persons = conn
        .prepare("SELECT id, name, employee, supplier, customer FROM persons ORDER BY pos")
        .and_then(|mut st| -> rusqlite::Result<Vec<Person>> {
            let v = st
                .query_map([], |r| {
                    Ok(Person { id: r.get(0)?, name: r.get(1)?, employee: r.get(2)?, supplier: r.get(3)?, customer: r.get(4)? })
                })?
                .collect::<Result<Vec<_>, _>>();
            v
        })
        .unwrap_or_default();
    db.person_tx = conn
        .prepare("SELECT no, date, from_acc, from_sub, to_acc, to_sub, amount, notes, from_tr, to_tr FROM person_tx ORDER BY no")
        // ملفات قديمة (قبل تحويل الخزينة ↔ الشخص) مفيهاش عمودي from_tr وto_tr
        .or_else(|_| {
            conn.prepare("SELECT no, date, from_acc, from_sub, to_acc, to_sub, amount, notes, NULL, NULL FROM person_tx ORDER BY no")
        })
        .and_then(|mut st| -> rusqlite::Result<Vec<PersonTx>> {
            let v = st
                .query_map([], |r| {
                    Ok(PersonTx {
                        no: r.get(0)?,
                        date: r.get(1)?,
                        from_acc: r.get(2)?,
                        from_sub: r.get(3)?,
                        to_acc: r.get(4)?,
                        to_sub: r.get(5)?,
                        from_tr: r.get(8)?,
                        to_tr: r.get(9)?,
                        amount: r.get(6)?,
                        notes: r.get(7)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>();
            v
        })
        .unwrap_or_default();
    Ok(db)
}

// ====================== الإعدادات ======================

// أماكن التصدير/الاستيراد اللي البرنامج بيفتكرها
#[derive(Default, Clone, Serialize, Deserialize)]
struct Settings {
    #[serde(default)]
    export_dir: Option<String>,
    #[serde(default)]
    import_dir: Option<String>,
}

fn load_settings() -> Settings {
    fs::read_to_string(SETTINGS_FILE)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

// ملف أسماء الأصناف والحسابات والخزائن (JSON)
#[derive(Default, Serialize, Deserialize)]
struct NamesFile {
    #[serde(default)]
    items: Vec<NameItem>,
    #[serde(default)]
    accounts: Vec<NameAccount>,
    #[serde(default)]
    treasuries: Vec<String>,
    #[serde(default)]
    persons: Vec<NamePerson>,
}

#[derive(Serialize, Deserialize)]
struct NamePerson {
    name: String,
    #[serde(default)]
    employee: bool,
    #[serde(default)]
    supplier: bool,
    #[serde(default)]
    customer: bool,
}

// صيغة قديمة (قبل إلغاء ربط الأشخاص): بتتقري وبتتحول لحسابات فرعية عادية
#[derive(Serialize, Deserialize)]
struct NamePersonSub {
    name: String,
}

#[derive(Serialize, Deserialize)]
struct NameItem {
    name: String,
    #[serde(default)]
    service: bool,
}

#[derive(Serialize, Deserialize)]
struct NameAccount {
    name: String,
    #[serde(default)]
    subs: Vec<String>,
    #[serde(default, skip_serializing)]
    person_subs: Vec<NamePersonSub>,
}

impl Db {
    // الملفات القديمة كانت بتخزّن موضع العنصر، دلوقتي بنخزّن معرّفه الثابت
    fn migrate(&mut self) {
        if self.version < 2 {
            let items: Vec<u32> = self.items.iter().map(|n| n.id).collect();
            let accs: Vec<u32> = self.accounts.iter().map(|n| n.id).collect();
            let trs: Vec<u32> = self.treasuries.iter().map(|n| n.id).collect();
            for inv in &mut self.invoices {
                inv.lines.retain_mut(|l| match items.get(l.item as usize) {
                    Some(&id) => {
                        l.item = id;
                        true
                    }
                    None => false,
                });
                inv.account = inv.account.and_then(|i| accs.get(i as usize).copied());
                inv.treasury = inv.treasury.and_then(|i| trs.get(i as usize).copied());
            }
        }
        if self.version < 3 {
            for it in &mut self.items {
                if SERVICE_NAMES.iter().any(|n| *n == it.name.trim()) {
                    it.service = true;
                }
            }
        }
        if self.version < 4 {
            // حسابات وخزائن افتراضية (المستخدم يقدر يعدّلها أو يحذفها)
            if !self.accounts.iter().any(|a| a.name.trim() == "الرئيس") {
                let _ = add_named(&mut self.accounts, "الرئيس", &mut self.next_account_id);
            }
            if !self.treasuries.iter().any(|t| t.name.trim() == DEFAULT_TREASURY) {
                let _ = add_named(&mut self.treasuries, DEFAULT_TREASURY, &mut self.next_treasury_id);
            }
            if !self.treasuries.iter().any(|t| BANK_NAMES.iter().any(|n| *n == t.name.trim())) {
                let _ = add_named(&mut self.treasuries, "البنك", &mut self.next_treasury_id);
            }
        }
        if self.version < 5 && self.main_account.is_none() {
            self.main_account = self
                .accounts
                .iter()
                .find(|a| a.name.trim() == "الرئيس")
                .map(|a| a.id);
        }
        if self.version < 7 {
            // أرقام الحركات صارت فريدة بين حركات الخزينة والتحويلات مع الأشخاص
            let mut next = self.transactions.iter().map(|t| t.no).max().unwrap_or(0);
            self.person_tx.sort_by_key(|t| t.no);
            for t in &mut self.person_tx {
                next += 1;
                t.no = next;
            }
        }
        // قواعد البيانات القديمة لا تحتوي على عدادات؛ ابدأ بعد أكبر معرّف موجود.
        // بعد ذلك تظل العدادات محفوظة حتى لو حُذف آخر عنصر من القائمة.
        if self.next_item_id == 0 {
            self.next_item_id = self.items.iter().map(|n| n.id).max().unwrap_or(0).saturating_add(1).max(1);
        }
        if self.next_account_id == 0 {
            self.next_account_id = self.accounts.iter().map(|n| n.id).max().unwrap_or(0).saturating_add(1).max(1);
        }
        if self.next_treasury_id == 0 {
            self.next_treasury_id = self.treasuries.iter().map(|n| n.id).max().unwrap_or(0).saturating_add(1).max(1);
        }
        self.version = 8;
    }
}

// صف في تقرير حركة المخزن
struct StockRow {
    uid: u32,
    code: usize,
    name: String,
    opening: f64,
    sales: f64,
    purchases: f64,
    balance: f64,
}

// صف في كشف الخزينة
struct Stmt {
    serial: usize,
    movement: String,
    date: String,
    income: Option<f64>,
    outgo: Option<f64>,
    balance: Option<f64>, // None في كشف فواتير صنف
    account: String,
    notes: String,
    inv: i32, // موضع الفاتورة (-1 للرصيد السابق)
    tx: i32,  // رقم حركة الخزينة (إضافة/تحويل)، -1 لو مش حركة خزينة
}

struct App {
    db: Db,
    conn: Connection,   // قاعدة SQLite
    settings: Settings, // مجلدات التصدير/الاستيراد المحفوظة
    sinfo: String,      // رسالة نجاح في نافذة الإعدادات
    reset_names_done: bool, // نافذة التهيئة: تم تصدير ملف الأسماء
    reset_db_done: bool,    // نافذة التهيئة: تم تصدير قاعدة البيانات
    cur: usize,           // الفاتورة الحالية
    session_date: String, // التاريخ الافتراضي طول الجلسة
    sel_item: Option<u32>, // المعرّف الثابت للصنف المختار
    clear_inputs: bool,
    selected: i32, // الصف المحدد في الجدول
    // نافذة التعديل
    edit_row: Option<usize>,
    edit_fill: bool,
    edit_focus_price: bool,
    // كشف الخزينة
    tr_treasury: Option<u32>,
    tr_from: NaiveDate,
    tr_to: NaiveDate,
    tr_applied: Option<(u32, NaiveDate, NaiveDate)>,
    tr_from_sync: bool, // لتحديث خانتي التاريخ من البرنامج
    tr_to_sync: bool,
    tr_item: Option<u32>, // لو مفعّل: كشف فواتير صنف معيّن بدل كشف الخزينة
    // تقرير حركة المخزن
    st_from: NaiveDate,
    st_to: NaiveDate,
    st_applied: Option<(NaiveDate, NaiveDate)>,
    st_from_sync: bool,
    st_to_sync: bool,
    info: String,  // رسالة نجاح (مثلاً بعد التصدير)
    // نافذة الإضافة / التحويل
    tf_from: Option<Ep>, // طرف التحويل: خزينة أو شخص
    tf_to: Option<Ep>,
    add_date: NaiveDate,
    tf_date: NaiveDate,
    add_date_sync: bool,
    tf_date_sync: bool,
    dlg_clear: bool,
    add_cur: Option<u32>, // رقم حركة الإضافة المحمّلة للتعديل (None = إضافة جديدة)
    tf_cur: Option<u32>,  // رقم حركة التحويل المحمّلة للتعديل
    add_amount_set: Option<String>,
    add_notes_set: Option<String>,
    tf_amount_set: Option<String>,
    tf_notes_set: Option<String>,
    dlg_focus: i32, // الخانة اللي يتحط فيها المؤشر عند فتح النافذة
    undo: Vec<(u8, u32, Vec<Line>)>, // سجل التراجع: نوع + رقم الفاتورة + أصنافها قبل الخطوة
    kind: u8,                        // نوع الفواتير المعروضة: 0 شراء، 1 بيع
    last_cur: [usize; 2],            // آخر فاتورة اتفتحت لكل نوع
    want_tab: Option<i32>,           // تبويب نطلب من الشاشة تفتحه
    item_dlg_uid: Option<u32>,       // الصنف المفتوحة نافذته
    item_dlg_fill: bool,
    st_info: String,
    price_auto: bool,           // السعر في الخانة اتملى تلقائي (آخر سعر شراء لصنف خدمي)
    price_fill: Option<String>, // نص نطلب من الشاشة تكتبه في خانة السعر
    acc_dlg_uid: Option<u32>,   // الحساب المفتوحة نافذته
    acc_dlg_fill: bool,
    // التقويم
    cal_target: i32, // 0 تاريخ الفاتورة، 1 من، 2 إلى
    cal_year: i32,
    cal_month: u32,
    // نافذة الاختيار
    picker_kind: i32, // 0 صنف، 1 حساب، 2 خزينة
    picker_query: String,
    picker_matches: Vec<usize>,
    // نافذة اختيار طرف التحويل (خزائن + حسابات رئيسية ننتقل منها للموردين)
    picker_level: i32,           // 0 القائمة الرئيسية، 1 داخل حساب رئيسي (الموردين)
    picker_acc: Option<u32>,     // الحساب الرئيسي المفتوح
    picker_sub_query: String,    // بحث داخل الحساب الرئيسي المفتوح
    picker_tree: Vec<TreeEntry>, // عناصر القائمة الرئيسية المعروضة
    picker_sub_matches: Vec<usize>, // مواضع الحسابات الفرعية المعروضة داخل الحساب المفتوح
    // الأشخاص
    person_dlg_uid: Option<u32>,
    person_dlg_fill: bool,
    inv_w: f32,    // عرض منطقة الـ tags في الفاتورة
}

// ====================== أدوات مساعدة ======================

fn norm_digits(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| match c {
            '٠'..='٩' => char::from_digit(c as u32 - '٠' as u32, 10).unwrap(),
            '۰'..='۹' => char::from_digit(c as u32 - '۰' as u32, 10).unwrap(),
            _ => c,
        })
        .collect()
}

// يقبل الأرقام العربية، وفواصل الآلاف (1,000,000)، والفاصلة العشرية (. أو ٫)
fn parse_num(s: &str) -> Option<f64> {
    let t: String = norm_digits(s)
        .chars()
        .filter(|c| !matches!(c, ',' | '٬' | '،'))
        .map(|c| if c == '٫' { '.' } else { c })
        .collect();
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

// تنسيق خانة مبلغ يقبل السالب (علامة - في أولها)
fn fmt_signed_input(s: &str) -> String {
    let t = norm_digits(s);
    let neg = t.trim_start().starts_with(|c: char| c == '-' || c == '−');
    let body = fmt_input(&t);
    if neg {
        format!("-{}", body)
    } else {
        body
    }
}

fn recon_row(kind: i32, grp: i32, idx: i32, label: &str, value: String, checked: bool, strong: bool, tone: i32) -> ReconRow {
    ReconRow {
        kind,
        grp,
        idx,
        label: label.into(),
        value: value.into(),
        checked,
        strong,
        tone,
    }
}

// تحديث صفوف المطابقة: لو الهيكل زي ما هو بنحدّث الصفوف المحسوبة بس (عشان خانات الإدخال ما تتعملش من جديد
// ويضيع المؤشر)، وغير كده بنرجّع موديل جديد
fn sync_rows(cur: ModelRc<ReconRow>, new: Vec<ReconRow>) -> Option<ModelRc<ReconRow>> {
    let same = slint::Model::row_count(&cur) == new.len()
        && new.iter().enumerate().all(|(i, n)| {
            slint::Model::row_data(&cur, i).map_or(false, |c| c.kind == n.kind && c.grp == n.grp && c.idx == n.idx)
        });
    if !same {
        return Some(model(new));
    }
    for (i, n) in new.into_iter().enumerate() {
        if n.kind != 0 && n.kind != 3 {
            continue;
        }
        let changed = slint::Model::row_data(&cur, i)
            .map_or(true, |c| c.value != n.value || c.label != n.label || c.checked != n.checked || c.tone != n.tone);
        if changed {
            slint::Model::set_row_data(&cur, i, n);
        }
    }
    None
}

fn parse_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(&norm_digits(s), "%Y-%m-%d").ok()
}

fn group_int(digits: &str) -> String {
    let n = digits.chars().count();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (n - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

// الكمية: حتى 3 أرقام عشرية بدون أصفار زائدة، مع فواصل الآلاف
fn fmt_qty(x: f64) -> String {
    let s = format!("{:.3}", x.abs());
    let (i, f) = s.split_once('.').unwrap();
    let f = f.trim_end_matches('0');
    let sign = if x < -0.0005 { "-" } else { "" };
    if f.is_empty() {
        format!("{}{}", sign, group_int(i))
    } else {
        format!("{}{}.{}", sign, group_int(i), f)
    }
}

// المبالغ: بنخفي ".00" (الصفرين) لو الرقم صحيح، ونفضّل الكسور لو موجودة
fn fmt_money(x: f64) -> String {
    let s = format!("{:.2}", x.abs());
    let (i, f) = s.split_once('.').unwrap();
    let sign = if x < -0.005 { "-" } else { "" };
    if f == "00" {
        format!("{}{}", sign, group_int(i))
    } else {
        format!("{}{}.{}", sign, group_int(i), f)
    }
}

// تنسيق أثناء الكتابة: 1000000 -> 1,000,000
fn fmt_input(s: &str) -> String {
    let t = norm_digits(s);
    let mut int = String::new();
    let mut frac = String::new();
    let mut seen_dot = false;
    for c in t.chars() {
        match c {
            '0'..='9' => {
                if seen_dot {
                    frac.push(c)
                } else {
                    int.push(c)
                }
            }
            '.' | '٫' if !seen_dot => seen_dot = true,
            _ => {}
        }
    }
    let mut i = int.trim_start_matches('0').to_string();
    if i.is_empty() && (!int.is_empty() || seen_dot) {
        i = "0".to_string();
    }
    let mut out = group_int(&i);
    if seen_dot {
        out.push('.');
        out.push_str(&frac);
    }
    out
}

// حقول الأرقام: مفيش حروف. 1 = أرقام صحيحة فقط (الأكواد)، 2 = تاريخ (أرقام و -)
fn digits_only(s: &str) -> String {
    norm_digits(s).chars().filter(|c| c.is_ascii_digit()).collect()
}

fn date_chars(s: &str) -> String {
    norm_digits(s)
        .chars()
        .filter_map(|c| match c {
            '0'..='9' | '-' => Some(c),
            '/' => Some('-'),
            _ => None,
        })
        .collect()
}

// ترتيب الوسوم في أسطر (بنبدأ من اليمين): كل وسم بياخد مكانه، وبننزل لسطر جديد لما العرض يخلص
// area = عرض منطقة الوسوم (نفس عرض جدول الحسابات الفرعية)، والارتفاع الراجع للمنطقة كلها
fn flow_tags(items: Vec<(i32, String)>, extra: f32, area: f32) -> (Vec<TagView>, f32) {
    const H: f32 = 34.0;
    const GAP: f32 = 8.0;
    let area = area.max(120.0);
    let (mut off, mut row) = (0.0f32, 0u32);
    let mut out = Vec::new();
    for (id, text) in items {
        // العرض = مساحة النص + هامش صغير + مكان زر × / مربع الاختيار (extra)
        let w = (text.chars().count() as f32 * 8.0 + 26.0 + extra).clamp(48.0, area.min(300.0));
        if off > 0.0 && off + w > area {
            off = 0.0;
            row += 1;
        }
        out.push(TagView { id, text: text.into(), off, y: row as f32 * (H + GAP), w, on: false, active: false });
        off += w + GAP;
    }
    let h = if out.is_empty() { 0.0 } else { (row + 1) as f32 * H + row as f32 * GAP };
    (out, h)
}

fn set_inv_tags(ui: &MainWindow, a: &App) {
    let (t, h) = a.inv_tags();
    ui.set_inv_tags(model(t));
    ui.set_inv_tags_h(h);
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn strs(v: impl Iterator<Item = String>) -> ModelRc<SharedString> {
    model(v.map(SharedString::from).collect())
}

fn add_named(list: &mut Vec<Named>, name: &str, next_id: &mut u32) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("اكتب الاسم أولاً".into());
    }
    if list.iter().any(|n| n.name == name) {
        return Err("الاسم موجود بالفعل".into());
    }
    let minimum = list.iter().map(|n| n.id).max().unwrap_or(0).saturating_add(1).max(1);
    let id = (*next_id).max(minimum);
    *next_id = id.checked_add(1).ok_or("وصل عدد المعرّفات للحد الأقصى")?;
    let service = SERVICE_NAMES.iter().any(|n| *n == name);
    list.push(Named { id, name: name.to_string(), service, last_price: None, subs: vec![] });
    Ok(())
}

fn add_person(list: &mut Vec<Person>, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("اكتب الاسم أولاً".into());
    }
    if list.iter().any(|p| p.name == name) {
        return Err("الاسم موجود بالفعل".into());
    }
    let id = list.iter().map(|p| p.id).max().unwrap_or(0) + 1;
    list.push(Person { id, name: name.to_string(), employee: false, supplier: false, customer: false });
    Ok(())
}

// موضع الحساب الفرعي رقم idx (لو داخل النطاق)
fn reg_pos(subs: &[Named], idx: i32) -> Option<usize> {
    if idx < 0 || idx as usize >= subs.len() {
        None
    } else {
        Some(idx as usize)
    }
}

// الرقم المكتوب = ترتيب العنصر في القائمة (1 = أول عنصر)
fn find_by_code(list: &[Named], text: &str) -> Option<u32> {
    parse_num(text)
        .filter(|v| v.fract() == 0.0 && *v >= 1.0)
        .and_then(|v| list.get(v as usize - 1))
        .map(|n| n.id)
}

fn pos_of(list: &[Named], uid: Option<u32>) -> Option<usize> {
    uid.and_then(|u| list.iter().position(|n| n.id == u))
}

fn name_of(list: &[Named], uid: Option<u32>) -> String {
    pos_of(list, uid).map_or(String::new(), |p| list[p].name.clone())
}

fn code_of(list: &[Named], uid: Option<u32>) -> String {
    pos_of(list, uid).map_or(String::new(), |p| (p + 1).to_string())
}

// اسم الحساب للعرض: "الحساب" أو "الحساب / الفرعي"
fn account_text(list: &[Named], acc: Option<u32>, sub: Option<u32>) -> String {
    let Some(a) = acc.and_then(|u| list.iter().find(|n| n.id == u)) else {
        return String::new();
    };
    match sub.and_then(|s| a.subs.iter().find(|n| n.id == s)) {
        Some(s) => format!("{} / {}", a.name, s.name),
        None => a.name.clone(),
    }
}

fn numbered(list: &[Named]) -> ModelRc<SharedString> {
    strs(list.iter().enumerate().map(|(i, n)| format!("{} - {}", i + 1, n.name)))
}

fn write_stock_xlsx(
    path: &std::path::Path,
    from: NaiveDate,
    to: NaiveDate,
    rows: &[StockRow],
) -> Result<(), XlsxError> {
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name("حركة المخزن")?;
    ws.set_right_to_left(true);

    let title = Format::new().set_bold().set_font_size(16.0);
    let bold = Format::new().set_bold();
    let head = Format::new()
        .set_bold()
        .set_background_color(Color::RGB(0xDDE8E2))
        .set_border(FormatBorder::Thin)
        .set_align(FormatAlign::Center);
    let cell = Format::new().set_border(FormatBorder::Thin).set_align(FormatAlign::Center);
    let cell_txt = Format::new().set_border(FormatBorder::Thin);
    let num = Format::new()
        .set_border(FormatBorder::Thin)
        .set_align(FormatAlign::Center)
        .set_num_format("#,##0.00");
    let tot = Format::new()
        .set_bold()
        .set_background_color(Color::RGB(0xEEF3F0))
        .set_border(FormatBorder::Thin)
        .set_align(FormatAlign::Center);
    // صف المجموع: من غير الصفرين بعد النقطة لو الرقم صحيح
    let tot_int = Format::new()
        .set_bold()
        .set_background_color(Color::RGB(0xEEF3F0))
        .set_border(FormatBorder::Thin)
        .set_align(FormatAlign::Center)
        .set_num_format("#,##0");
    let tot_dec = Format::new()
        .set_bold()
        .set_background_color(Color::RGB(0xEEF3F0))
        .set_border(FormatBorder::Thin)
        .set_align(FormatAlign::Center)
        .set_num_format("#,##0.00");

    let a2 = format!("التاريخ:  {} - {}", from.format("%d/%m/%Y"), to.format("%d/%m/%Y"));
    ws.write_string_with_format(0, 0, "تقرير حركة مخزن", &title)?;
    ws.write_string_with_format(1, 0, &a2, &bold)?;

    // الصف 4: العناوين (أول عمود عنوانه فاضي)
    ws.write_blank(3, 0, &head)?;
    let heads = ["رقم الصنف", "اسم الصنف", "رصيد سابق", "بيع", "شراء", "الرصيد"];
    for (c, h) in heads.iter().enumerate() {
        ws.write_string_with_format(3, (c + 1) as u16, *h, &head)?;
    }

    let (mut s_open, mut s_sales, mut s_buy, mut s_bal) = (0.0, 0.0, 0.0, 0.0);
    for (k, r) in rows.iter().enumerate() {
        let row = (4 + k) as u32;
        ws.write_number_with_format(row, 0, (k + 1) as f64, &cell)?;
        ws.write_number_with_format(row, 1, r.code as f64, &cell)?;
        ws.write_string_with_format(row, 2, &r.name, &cell_txt)?;
        ws.write_number_with_format(row, 3, r.opening, &num)?;
        ws.write_number_with_format(row, 4, r.sales, &num)?;
        ws.write_number_with_format(row, 5, r.purchases, &num)?;
        ws.write_number_with_format(row, 6, r.balance, &num)?;
        s_open += r.opening;
        s_sales += r.sales;
        s_buy += r.purchases;
        s_bal += r.balance;
    }

    // صف المجموع
    let tr = (4 + rows.len()) as u32;
    ws.write_blank(tr, 0, &tot)?;
    ws.write_blank(tr, 1, &tot)?;
    ws.write_string_with_format(tr, 2, "الإجمالي", &tot)?;
    for (c, v) in [s_open, s_sales, s_buy, s_bal].iter().enumerate() {
        let f = if (v - v.round()).abs() < 0.005 { &tot_int } else { &tot_dec };
        ws.write_number_with_format(tr, (3 + c) as u16, *v, f)?;
    }

    for (c, w) in [6.0, 12.0, 34.0, 16.0, 14.0, 14.0, 16.0].iter().enumerate() {
        ws.set_column_width(c as u16, *w)?;
    }
    wb.save(path)
}

fn stmt_views(rows: &[Stmt]) -> Vec<StmtView> {
    rows.iter()
        .map(|r| StmtView {
            serial: r.serial.to_string().into(),
            movement: r.movement.clone().into(),
            date: r.date.clone().into(),
            income: r.income.map_or(String::new(), fmt_money).into(),
            outgo: r.outgo.map_or(String::new(), fmt_money).into(),
            balance: r.balance.map_or(String::new(), fmt_money).into(),
            account: r.account.clone().into(),
            notes: r.notes.clone().into(),
            inv: r.inv,
            tx: r.tx,
        })
        .collect()
}

fn write_xlsx(
    path: &std::path::Path,
    subtitle: &str,
    from: NaiveDate,
    to: NaiveDate,
    rows: &[Stmt],
) -> Result<(), XlsxError> {
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name("حركة الخزينة")?;
    ws.set_right_to_left(true);

    let title = Format::new().set_bold().set_font_size(16.0);
    let bold = Format::new().set_bold();
    let head = Format::new()
        .set_bold()
        .set_background_color(Color::RGB(0xDDE8E2))
        .set_border(FormatBorder::Thin)
        .set_align(FormatAlign::Center);
    let cell = Format::new().set_border(FormatBorder::Thin).set_align(FormatAlign::Center);
    let cell_txt = Format::new().set_border(FormatBorder::Thin);
    let num = Format::new()
        .set_border(FormatBorder::Thin)
        .set_align(FormatAlign::Center)
        .set_num_format("#,##0.00");
    let tot = Format::new()
        .set_bold()
        .set_background_color(Color::RGB(0xEEF3F0))
        .set_border(FormatBorder::Thin)
        .set_align(FormatAlign::Center);
    let tot_num = Format::new()
        .set_bold()
        .set_background_color(Color::RGB(0xEEF3F0))
        .set_border(FormatBorder::Thin)
        .set_align(FormatAlign::Center)
        .set_num_format("#,##0.00");

    // A1 / A2 / A3 (والصف 4 فاضي)
    let a2 = subtitle.to_string();
    let a3 = format!("التاريخ:  {} - {}", from.format("%d/%m/%Y"), to.format("%d/%m/%Y"));
    ws.write_string_with_format(0, 0, "حركة الخزينة", &title)?;
    ws.write_string_with_format(1, 0, &a2, &bold)?;
    ws.write_string_with_format(2, 0, &a3, &bold)?;

    // الصف 5: العناوين
    let heads = ["م", "الحركة", "التاريخ", "وارد", "منصرف", "الرصيد", "الحساب", "ملاحظات"];
    for (c, h) in heads.iter().enumerate() {
        ws.write_string_with_format(4, c as u16, *h, &head)?;
    }

    // البيانات
    let (mut sum_in, mut sum_out) = (0.0, 0.0);
    for (k, r) in rows.iter().enumerate() {
        let row = (5 + k) as u32;
        ws.write_number_with_format(row, 0, r.serial as f64, &cell)?;
        ws.write_string_with_format(row, 1, &r.movement, &cell_txt)?;
        ws.write_string_with_format(row, 2, &r.date, &cell)?;
        match r.income {
            Some(v) => {
                sum_in += v;
                ws.write_number_with_format(row, 3, v, &num)?;
            }
            None => {
                ws.write_blank(row, 3, &cell)?;
            }
        }
        match r.outgo {
            Some(v) => {
                sum_out += v;
                ws.write_number_with_format(row, 4, v, &num)?;
            }
            None => {
                ws.write_blank(row, 4, &cell)?;
            }
        }
        match r.balance {
            Some(v) => {
                ws.write_number_with_format(row, 5, v, &num)?;
            }
            None => {
                ws.write_blank(row, 5, &cell)?;
            }
        }
        ws.write_string_with_format(row, 6, &r.account, &cell_txt)?;
        ws.write_string_with_format(row, 7, &r.notes, &cell_txt)?;
    }

    // صف الإجمالي تحت الأعمدة (الرصيد = إجمالي وارد - إجمالي منصرف)
    let sum_bal = sum_in - sum_out;
    let tr = (5 + rows.len()) as u32;
    ws.write_blank(tr, 0, &tot)?;
    ws.write_string_with_format(tr, 1, "الإجمالي", &tot)?;
    ws.write_blank(tr, 2, &tot)?;
    ws.write_number_with_format(tr, 3, sum_in, &tot_num)?;
    ws.write_number_with_format(tr, 4, sum_out, &tot_num)?;
    ws.write_number_with_format(tr, 5, sum_bal, &tot_num)?;
    ws.write_blank(tr, 6, &tot)?;
    ws.write_blank(tr, 7, &tot)?;

    for (c, w) in [6.0, 24.0, 13.0, 16.0, 16.0, 16.0, 24.0, 40.0].iter().enumerate() {
        ws.set_column_width(c as u16, *w)?;
    }
    wb.save(path)
}

fn cal_cells(y: i32, m: u32) -> Vec<i32> {
    let first = NaiveDate::from_ymd_opt(y, m, 1).unwrap();
    let next = (if m == 12 {
        NaiveDate::from_ymd_opt(y + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(y, m + 1, 1)
    })
    .unwrap();
    let days = (next - first).num_days() as usize;
    // الأسبوع يبدأ بالسبت
    let off = ((first.weekday().num_days_from_monday() + 2) % 7) as usize;
    (0..42usize)
        .map(|i| if i >= off && i < off + days { (i - off + 1) as i32 } else { 0 })
        .collect()
}

// ====================== منطق البرنامج ======================

impl App {
    fn new() -> Self {
        let conn = open_db(DB_FILE)
            .or_else(|_| open_db(":memory:"))
            .expect("تعذّر فتح قاعدة البيانات");
        let mut db: Db = if db_has_data(&conn).unwrap_or(false) {
            load_db(&conn).unwrap_or_default()
        } else {
            // أول تشغيل بعد التحويل لـ SQLite: انقل بيانات JSON القديمة (لو موجودة)
            fs::read_to_string(DATA_FILE)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default()
        };
        db.migrate();
        let _ = save_db(&conn, &db);
        let today = Local::now().date_naive();
        let mut app = App {
            db,
            conn,
            settings: load_settings(),
            sinfo: String::new(),
            reset_names_done: false,
            reset_db_done: false,
            cur: 0,
            session_date: today.format("%Y-%m-%d").to_string(),
            sel_item: None,
            clear_inputs: false,
            selected: -1,
            edit_row: None,
            edit_fill: false,
            edit_focus_price: false,
            tr_treasury: None,
            tr_from: today,
            tr_to: today,
            tr_applied: None,
            tr_from_sync: true,
            tr_to_sync: true,
            tr_item: None,
            st_from: today,
            st_to: today,
            st_applied: None,
            st_from_sync: true,
            st_to_sync: true,
            info: String::new(),
            tf_from: None,
            tf_to: None,
            add_date: today,
            tf_date: today,
            add_date_sync: false,
            tf_date_sync: false,
            dlg_clear: false,
            add_cur: None,
            tf_cur: None,
            add_amount_set: None,
            add_notes_set: None,
            tf_amount_set: None,
            tf_notes_set: None,
            dlg_focus: 0,
            undo: Vec::new(),
            kind: 0,
            last_cur: [0, 0],
            want_tab: None,
            item_dlg_uid: None,
            item_dlg_fill: false,
            st_info: String::new(),
            price_auto: false,
            price_fill: None,
            acc_dlg_uid: None,
            acc_dlg_fill: false,
            cal_target: 0,
            cal_year: today.year(),
            cal_month: today.month(),
            picker_kind: 0,
            picker_query: String::new(),
            picker_matches: vec![],
            picker_level: 0,
            picker_acc: None,
            picker_sub_query: String::new(),
            picker_tree: vec![],
            picker_sub_matches: vec![],
            person_dlg_uid: None,
            person_dlg_fill: false,
            inv_w: 400.0,
        };
        app.tr_treasury = app.default_treasury();
        app.ensure_draft(0);
        app.ensure_draft(1);
        app.cur = app.last_of_kind(0);
        app.last_cur = [app.cur, app.last_of_kind(1)];
        app
    }

    // ---- أنواع الفواتير (شراء / بيع) ----
    fn kind_indices(&self, kind: u8) -> Vec<usize> {
        self.db
            .invoices
            .iter()
            .enumerate()
            .filter(|(_, i)| i.kind == kind)
            .map(|(p, _)| p)
            .collect()
    }

    fn last_of_kind(&self, kind: u8) -> usize {
        self.kind_indices(kind).last().copied().unwrap_or(0)
    }

    fn ensure_draft(&mut self, kind: u8) {
        if !self.db.invoices.iter().any(|i| i.kind == kind && !i.saved) {
            self.push_draft_kind(kind);
        }
    }

    fn switch_kind(&mut self, k: i32) -> Result<(), String> {
        let k = if k == 1 { 1u8 } else { 0u8 };
        if k == self.kind {
            return Ok(());
        }
        self.last_cur[self.kind as usize] = self.cur;
        self.kind = k;
        let lc = self.last_cur[k as usize];
        self.cur = if lc < self.db.invoices.len() && self.db.invoices[lc].kind == k {
            lc
        } else {
            self.last_of_kind(k)
        };
        self.selected = -1;
        self.sel_item = None;
        Ok(())
    }

    fn persist(&self) {
        let _ = save_db(&self.conn, &self.db);
    }

    // ---- الإعدادات: تصدير / استيراد ----
    fn save_settings(&self) {
        if let Ok(s) = serde_json::to_string_pretty(&self.settings) {
            let _ = fs::write(SETTINGS_FILE, s);
        }
    }

    // نافذة حفظ بتبدأ من آخر مجلد تصدير، وبتفتكر المجلد الجديد
    fn pick_save(&mut self, title: &str, name: &str, filter: &str, exts: &[&str]) -> Option<PathBuf> {
        let mut d = rfd::FileDialog::new().set_title(title).add_filter(filter, exts).set_file_name(name);
        if let Some(dir) = &self.settings.export_dir {
            if Path::new(dir).is_dir() {
                d = d.set_directory(dir);
            }
        }
        let path = d.save_file()?;
        if let Some(parent) = path.parent() {
            self.settings.export_dir = Some(parent.to_string_lossy().to_string());
            self.save_settings();
        }
        Some(path)
    }

    // نافذة فتح بتبدأ من آخر مجلد استيراد، وبتفتكر المجلد الجديد
    fn pick_open(&mut self, title: &str, filter: &str, exts: &[&str]) -> Option<PathBuf> {
        let mut d = rfd::FileDialog::new().set_title(title).add_filter(filter, exts);
        if let Some(dir) = &self.settings.import_dir {
            if Path::new(dir).is_dir() {
                d = d.set_directory(dir);
            }
        }
        let path = d.pick_file()?;
        if let Some(parent) = path.parent() {
            self.settings.import_dir = Some(parent.to_string_lossy().to_string());
            self.save_settings();
        }
        Some(path)
    }

    fn export_names(&mut self) -> Result<(), String> {
        let file = NamesFile {
            items: self
                .db
                .items
                .iter()
                .map(|n| NameItem { name: n.name.clone(), service: n.service })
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
                .map(|p| NamePerson { name: p.name.clone(), employee: p.employee, supplier: p.supplier, customer: p.customer })
                .collect(),
        };
        let Some(path) = self.pick_save(
            "تصدير الأسماء",
            "أسماء الأصناف والحسابات والخزائن.json",
            "JSON",
            &["json"],
        ) else {
            return Ok(());
        };
        let text = serde_json::to_string_pretty(&file).map_err(|e| format!("تعذّر تجهيز الملف: {}", e))?;
        fs::write(&path, text).map_err(|e| format!("تعذّر حفظ الملف: {}", e))?;
        self.sinfo = format!(
            "تم تصدير {} صنف و{} حساب و{} خزينة و{} شخص إلى: {}",
            file.items.len(),
            file.accounts.len(),
            file.treasuries.len(),
            file.persons.len(),
            path.display()
        );
        self.reset_names_done = true;
        Ok(())
    }

    // الاستيراد بيضيف الأسماء الناقصة بس (مبيمسحش ولا بيكرر)
    fn import_names(&mut self) -> Result<(), String> {
        let Some(path) = self.pick_open("استيراد الأسماء", "JSON", &["json"]) else {
            return Ok(());
        };
        let text = fs::read_to_string(&path).map_err(|e| format!("تعذّر قراءة الملف: {}", e))?;
        let file: NamesFile =
            serde_json::from_str(&text).map_err(|_| "الملف ليس بصيغة الأسماء المتوقعة (JSON)".to_string())?;
        let (mut ni, mut na, mut ns, mut nt, mut np) = (0, 0, 0, 0, 0);
        for pe in &file.persons {
            let n = pe.name.trim();
            if n.is_empty() {
                continue;
            }
            if let Some(x) = self.db.persons.iter_mut().find(|x| x.name == n) {
                x.employee |= pe.employee;
                x.supplier |= pe.supplier;
                x.customer |= pe.customer;
            } else if add_person(&mut self.db.persons, n).is_ok() {
                if let Some(x) = self.db.persons.last_mut() {
                    x.employee = pe.employee;
                    x.supplier = pe.supplier;
                    x.customer = pe.customer;
                }
                np += 1;
            }
        }
        for it in &file.items {
            let n = it.name.trim();
            if n.is_empty() || self.db.items.iter().any(|x| x.name.trim() == n) {
                continue;
            }
            if add_named(&mut self.db.items, n, &mut self.db.next_item_id).is_ok() {
                if let Some(last) = self.db.items.last_mut() {
                    last.service = it.service;
                }
                ni += 1;
            }
        }
        for acc in &file.accounts {
            let n = acc.name.trim();
            if n.is_empty() {
                continue;
            }
            let pos = match self.db.accounts.iter().position(|x| x.name.trim() == n) {
                Some(p) => p,
                None => {
                    if add_named(&mut self.db.accounts, n, &mut self.db.next_account_id).is_err() {
                        continue;
                    }
                    na += 1;
                    self.db.accounts.len() - 1
                }
            };
            for s in acc.subs.iter().cloned().chain(acc.person_subs.iter().map(|p| p.name.clone())) {
                let sn = s.trim();
                if sn.is_empty() || self.db.accounts[pos].subs.iter().any(|x| x.name.trim() == sn) {
                    continue;
                }
                let mut next_sub_id = self.db.accounts[pos].subs.iter().map(|x| x.id).max().unwrap_or(0).saturating_add(1).max(1);
                if add_named(&mut self.db.accounts[pos].subs, sn, &mut next_sub_id).is_ok() {
                    ns += 1;
                }
            }
        }
        for t in &file.treasuries {
            let n = t.trim();
            if n.is_empty() || self.db.treasuries.iter().any(|x| x.name.trim() == n) {
                continue;
            }
            if add_named(&mut self.db.treasuries, n, &mut self.db.next_treasury_id).is_ok() {
                nt += 1;
            }
        }
        self.sinfo = format!(
            "تمت إضافة {} صنف و{} حساب و{} حساب فرعي و{} خزينة و{} شخص (الموجود مسبقًا لم يتكرر)",
            ni, na, ns, nt, np
        );
        Ok(())
    }

    fn export_db(&mut self) -> Result<(), String> {
        let name = format!("قاعدة بيانات المحاسبة {}.db", Local::now().format("%Y-%m-%d"));
        let Some(path) = self.pick_save("تصدير قاعدة البيانات", &name, "SQLite", &["db", "sqlite", "sqlite3"]) else {
            return Ok(());
        };
        // ممنوع التصدير فوق قاعدة البيانات الشغّالة نفسها
        if let (Ok(a), Ok(b)) = (fs::canonicalize(&path), fs::canonicalize(DB_FILE)) {
            if a == b {
                return Err("اختر ملفًا غير قاعدة البيانات الحالية".into());
            }
        }
        self.persist();
        if path.exists() {
            fs::remove_file(&path).map_err(|e| format!("تعذّر استبدال الملف: {}", e))?;
        }
        let p = path.to_string_lossy().replace('\'', "''");
        self.conn
            .execute(&format!("VACUUM INTO '{}'", p), [])
            .map_err(|e| format!("تعذّر تصدير القاعدة: {}", e))?;
        self.sinfo = format!("تم تصدير قاعدة البيانات إلى: {}", path.display());
        self.reset_db_done = true;
        Ok(())
    }

    // فتح نافذة التهيئة: لازم التصدير يتعمل من جديد
    fn open_reset(&mut self) -> Result<(), String> {
        self.reset_names_done = false;
        self.reset_db_done = false;
        Ok(())
    }

    // تهيئة البرنامج: مسح كل البيانات والبدء من جديد (بعد تصدير الملفين وتأكيد)
    fn reset_all(&mut self) -> Result<(), String> {
        if !(self.reset_names_done && self.reset_db_done) {
            return Err("صدّر ملف الأسماء وقاعدة البيانات أولاً".into());
        }
        let sure = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Warning)
            .set_title("تهيئة البرنامج")
            .set_description("سيتم مسح كل الأصناف والحسابات والخزائن والفواتير والحركات والبدء من جديد. هل أنت متأكد؟")
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if sure != rfd::MessageDialogResult::Yes {
            return Ok(());
        }
        let mut db = Db::default();
        db.migrate();
        self.db = db;
        self.after_db_replaced();
        self.reset_names_done = false;
        self.reset_db_done = false;
        self.sinfo = "تمت التهيئة: البرنامج يبدأ الآن من جديد".to_string();
        Ok(())
    }

    fn import_db(&mut self) -> Result<(), String> {
        let Some(path) = self.pick_open("استيراد قاعدة بيانات", "SQLite", &["db", "sqlite", "sqlite3"]) else {
            return Ok(());
        };
        let sure = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Warning)
            .set_title("استيراد قاعدة بيانات")
            .set_description("سيتم استبدال كل البيانات الحالية ببيانات الملف المختار. هل تريد المتابعة؟")
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if sure != rfd::MessageDialogResult::Yes {
            return Ok(());
        }
        let src = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| format!("تعذّر فتح الملف: {}", e))?;
        if !db_has_data(&src).unwrap_or(false) {
            return Err("الملف ليس قاعدة بيانات المحاسبة (أو فاضي)".into());
        }
        let mut db = load_db(&src).map_err(|e| format!("تعذّر قراءة الملف: {}", e))?;
        db.migrate();
        self.db = db;
        self.after_db_replaced();
        self.sinfo = format!("تم استيراد قاعدة البيانات من: {}", path.display());
        Ok(())
    }

    // بعد استبدال البيانات: صفّر كل حاجة كانت بتشير لبيانات قديمة
    fn after_db_replaced(&mut self) {
        self.undo.clear();
        self.sel_item = None;
        self.selected = -1;
        self.edit_row = None;
        self.add_cur = None;
        self.tf_cur = None;
        self.item_dlg_uid = None;
        self.acc_dlg_uid = None;
        self.tr_treasury = self.default_treasury();
        self.tr_applied = None;
        self.tr_item = None;
        self.st_applied = None;
        self.info.clear();
        self.ensure_draft(0);
        self.ensure_draft(1);
        self.last_cur = [self.last_of_kind(0), self.last_of_kind(1)];
        self.cur = self.last_cur[self.kind as usize];
        self.price_auto = false;
        self.person_dlg_uid = None;
    }

    // الحساب الافتراضي في الفواتير (لو لسه موجود)
    fn default_account(&self) -> Option<u32> {
        self.db
            .main_account
            .filter(|u| self.db.accounts.iter().any(|a| a.id == *u))
    }

    fn default_treasury(&self) -> Option<u32> {
        self.db.treasuries.iter().find(|t| t.name.trim() == DEFAULT_TREASURY).map(|t| t.id)
    }

    fn push_draft_kind(&mut self, kind: u8) {
        let no = self
            .db
            .invoices
            .iter()
            .filter(|i| i.kind == kind)
            .map(|i| i.no)
            .max()
            .unwrap_or(0)
            + 1;
        let treasury = self.default_treasury();
        self.db.invoices.push(Invoice {
            kind,
            no,
            date: self.session_date.clone(),
            account: self.default_account(),
            sub: None,
            treasury,
            notes: String::new(),
            lines: vec![],
            saved: false,
        });
    }

    // لو "درج النقدية" اتضافت بعد ما الفاتورة اتفتحت
    fn fix_defaults(&mut self) {
        let d = self.default_treasury();
        if self.tr_treasury.is_none() {
            self.tr_treasury = d;
        }
        let da = self.default_account();
        let inv = &mut self.db.invoices[self.cur];
        if !inv.saved && inv.treasury.is_none() {
            inv.treasury = d;
        }
        // الفاتورة الجديدة الفاضية بتاخد حساب "الرئيس" إلا لو اتغيّر
        if !inv.saved && inv.account.is_none() && inv.lines.is_empty() {
            inv.account = da;
        }
    }

    // المتاح من الصنف = كل المشتريات - كل المبيعات
    fn stock(&self, item: u32) -> f64 {
        self.db
            .invoices
            .iter()
            .flat_map(|i| i.lines.iter().map(move |l| (i.kind, l)))
            .filter(|(_, l)| l.item == item)
            .map(|(k, l)| if k == 1 { -l.qty } else { l.qty })
            .sum()
    }

    fn inv(&mut self) -> &mut Invoice {
        &mut self.db.invoices[self.cur]
    }

    // ---- التراجع (إضافة / تعديل / حذف صنف) ----
    fn snapshot(&mut self) {
        let inv = &self.db.invoices[self.cur];
        self.undo.push((inv.kind, inv.no, inv.lines.clone()));
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
    }

    fn undo_last(&mut self) -> Result<(), String> {
        let (kind, no) = (self.db.invoices[self.cur].kind, self.db.invoices[self.cur].no);
        let pos = self
            .undo
            .iter()
            .rposition(|(k, n, _)| *k == kind && *n == no)
            .ok_or("لا توجد خطوة للتراجع عنها")?;
        {
            let inv = &self.db.invoices[self.cur];
            if kind == 0 && inv.saved {
                let mut diff: HashMap<u32, f64> = HashMap::new();
                for l in &inv.lines {
                    *diff.entry(l.item).or_insert(0.0) += l.qty;
                }
                for l in &self.undo[pos].2 {
                    *diff.entry(l.item).or_insert(0.0) -= l.qty;
                }
                for (item, d) in diff {
                    self.check_purchase_reduction(item, d)?;
                }
            }
        }
        let (_, _, lines) = self.undo.remove(pos);
        self.inv().lines = lines;
        self.selected = -1;
        Ok(())
    }

    // ---- المخزون وآخر سعر شراء ----
    // المتاح للبيع = مشتريات محفوظة - كل المبيعات (المحفوظة والمسودات)
    fn available_for_sale(&self, item: u32) -> f64 {
        self.db
            .invoices
            .iter()
            .flat_map(|i| i.lines.iter().map(move |l| (i, l)))
            .filter(|(_, l)| l.item == item)
            .map(|(i, l)| {
                if i.kind == 1 {
                    -l.qty
                } else if i.saved {
                    l.qty
                } else {
                    0.0
                }
            })
            .sum()
    }

    // لا بيع لصنف له كمية من غير رصيد كافي في المخزن (الأصناف الخدمية مستثناة)
    fn check_sale_stock(&self, item: u32, qty: f64, already: f64) -> Result<(), String> {
        let Some(it) = self.db.items.iter().find(|i| i.id == item) else {
            return Err("الصنف غير موجود".into());
        };
        if it.service {
            return Ok(());
        }
        let avail = self.available_for_sale(item) + already;
        if qty > avail + 1e-9 {
            return Err(format!(
                "لا يمكن بيع هذه الكمية من «{}»، المتاح في المخزن: {}",
                it.name,
                fmt_qty(avail.max(0.0))
            ));
        }
        Ok(())
    }

    // لا يجوز تقليل مشتريات محفوظة (حذف فاتورة / صنف أو تقليل كمية) لو ده هيخلّي رصيد الصنف سالب
    fn check_purchase_reduction(&self, item: u32, reduce: f64) -> Result<(), String> {
        let Some(it) = self.db.items.iter().find(|i| i.id == item) else {
            return Ok(());
        };
        if it.service || reduce <= 1e-9 {
            return Ok(());
        }
        let avail = self.available_for_sale(item);
        if reduce > avail + 1e-9 {
            return Err(format!(
                "لا يمكن تنفيذ ذلك: سيصبح رصيد «{}» سالبًا (المتاح في المخزن: {})",
                it.name,
                fmt_qty(avail.max(0.0))
            ));
        }
        Ok(())
    }

    fn remember_price(&mut self, item: u32, price: f64) {
        if let Some(it) = self.db.items.iter_mut().find(|i| i.id == item) {
            // الأصناف الخدمية (بدون كمية) مبنحفظش لها سعر
            if !it.service {
                it.last_price = Some(price);
            }
        }
    }

    // آخر سعر شراء للصنف: المحفوظ، وإلا من أحدث فاتورة شراء
    fn last_purchase_price(&self, uid: u32) -> Option<f64> {
        let it = self.db.items.iter().find(|i| i.id == uid)?;
        if it.service {
            return None;
        }
        if it.last_price.is_some() {
            return it.last_price;
        }
        self.db
            .invoices
            .iter()
            .filter(|i| i.kind == 0)
            .filter_map(|i| {
                let d = parse_date(&i.date)?;
                let l = i.lines.iter().rev().find(|l| l.item == uid)?;
                Some(((d, i.no), l.price))
            })
            .max_by_key(|(k, _)| *k)
            .map(|(_, p)| p)
    }

    // الملء التلقائي لخانة السعر في فاتورة الشراء (كل الأصناف ما عدا الخدمية).
    // بترجّع النص اللي يتكتب (أو فاضي للمسح)، أو None لو مفيش تغيير.
    fn auto_price_update(&mut self) -> Option<String> {
        if self.db.invoices[self.cur].kind != 0 {
            return None;
        }
        let fill = self
            .sel_item
            .filter(|u| self.db.items.iter().any(|i| i.id == *u && !i.service))
            .and_then(|u| self.last_purchase_price(u));
        match fill {
            Some(p) => {
                self.price_auto = true;
                Some(fmt_money(p))
            }
            None if self.price_auto => {
                self.price_auto = false;
                Some(String::new())
            }
            None => None,
        }
    }

    // ---- الأصناف في الفاتورة ----
    fn add_line(&mut self, qty: &str, price: &str) -> Result<(), String> {
        let item = self.sel_item.ok_or("اختر الصنف أولاً (بالرقم أو من القائمة)")?;
        let qty = parse_num(qty).filter(|q| *q > 0.0).ok_or("الكمية غير صحيحة")?;
        let price = parse_num(price).filter(|p| *p >= 0.0).ok_or("السعر غير صحيح")?;
        let kind = self.db.invoices[self.cur].kind;
        if kind == 1 {
            self.check_sale_stock(item, qty, 0.0)?;
        }
        self.snapshot();
        self.inv().lines.push(Line { item, qty, price });
        if kind == 0 {
            self.remember_price(item, price);
        }
        self.price_auto = false;
        self.sel_item = None;
        self.selected = -1;
        self.clear_inputs = true;
        Ok(())
    }

    fn select_row(&mut self, row: i32) -> Result<(), String> {
        self.selected = row;
        Ok(())
    }

    fn open_edit(&mut self, row: i32, price: bool) -> Result<(), String> {
        let n = self.db.invoices[self.cur].lines.len();
        if row < 0 || row as usize >= n {
            return Err("اختر صنفًا من الجدول أولاً".into());
        }
        self.selected = row;
        self.edit_row = Some(row as usize);
        self.edit_fill = true;
        self.edit_focus_price = price;
        Ok(())
    }

    fn apply_edit(&mut self, qty: &str, price: &str) -> Result<(), String> {
        let row = self.edit_row.ok_or("لا يوجد صنف للتعديل")?;
        let q = parse_num(qty).filter(|q| *q > 0.0).ok_or("الكمية غير صحيحة")?;
        let p = parse_num(price).filter(|p| *p >= 0.0).ok_or("السعر غير صحيح")?;
        if row >= self.db.invoices[self.cur].lines.len() {
            return Err("الصنف غير موجود".into());
        }
        let (old_item, old_qty, kind) = {
            let inv = &self.db.invoices[self.cur];
            (inv.lines[row].item, inv.lines[row].qty, inv.kind)
        };
        if kind == 1 {
            self.check_sale_stock(old_item, q, old_qty)?;
        }
        if kind == 0 && self.db.invoices[self.cur].saved && old_qty > q {
            self.check_purchase_reduction(old_item, old_qty - q)?;
        }
        self.snapshot();
        let inv = self.inv();
        let line = inv.lines.get_mut(row).ok_or("الصنف غير موجود")?;
        line.qty = q;
        line.price = p;
        if kind == 0 {
            self.remember_price(old_item, p);
        }
        self.edit_row = None;
        Ok(())
    }

    fn delete_line(&mut self) -> Result<(), String> {
        let row = self.selected;
        let n = self.db.invoices[self.cur].lines.len();
        if row < 0 || row as usize >= n {
            return Err("اختر صنفًا من الجدول أولاً".into());
        }
        {
            let inv = &self.db.invoices[self.cur];
            if inv.kind == 0 && inv.saved {
                let l = &inv.lines[row as usize];
                self.check_purchase_reduction(l.item, l.qty)?;
            }
        }
        self.snapshot();
        self.inv().lines.remove(row as usize);
        self.selected = -1;
        Ok(())
    }

    // ---- الفواتير ----
    fn delete_invoice(&mut self) -> Result<(), String> {
        {
            let inv = &self.db.invoices[self.cur];
            if inv.kind == 0 && inv.saved {
                let mut per: HashMap<u32, f64> = HashMap::new();
                for l in &inv.lines {
                    *per.entry(l.item).or_insert(0.0) += l.qty;
                }
                for (item, q) in per {
                    self.check_purchase_reduction(item, q)?;
                }
            }
        }
        let (kind, no) = (self.db.invoices[self.cur].kind, self.db.invoices[self.cur].no);
        self.undo.retain(|(k, n, _)| !(*k == kind && *n == no));
        let pos = self
            .kind_indices(kind)
            .iter()
            .position(|&i| i == self.cur)
            .unwrap_or(0);
        let removed = self.cur;
        self.db.invoices.remove(removed);
        let other = (1 - kind) as usize;
        if self.last_cur[other] > removed {
            self.last_cur[other] -= 1;
        }
        self.ensure_draft(kind);
        // بعد الحذف نرجع دايمًا لوضع الإدخال (آخر فاتورة غير محفوظة من نفس النوع)
        let _ = pos;
        self.cur = self
            .kind_indices(kind)
            .into_iter()
            .rev()
            .find(|&i| !self.db.invoices[i].saved)
            .unwrap_or_else(|| self.last_of_kind(kind));
        self.selected = -1;
        self.sel_item = None;
        Ok(())
    }

    fn save_invoice(&mut self) -> Result<(), String> {
        let inv = &self.db.invoices[self.cur];
        if inv.lines.is_empty() {
            return Err("الفاتورة فاضية".into());
        }
        if inv.account.is_none() {
            return Err("اختر الحساب".into());
        }
        if inv.treasury.is_none() {
            return Err("اختر الخزينة".into());
        }
        self.inv().saved = true;
        let kind = self.kind;
        self.ensure_draft(kind);
        self.cur = self.last_of_kind(kind);
        self.selected = -1;
        self.sel_item = None;
        Ok(())
    }

    fn go(&mut self, kind: i32) -> Result<(), String> {
        let idxs = self.kind_indices(self.kind);
        let pos = idxs.iter().position(|&i| i == self.cur).unwrap_or(0);
        let last = idxs.len() - 1;
        let np = match kind {
            0 => 0,
            1 => pos.saturating_sub(1),
            2 => (pos + 1).min(last),
            _ => last,
        };
        self.cur = idxs[np];
        self.selected = -1;
        self.sel_item = None;
        Ok(())
    }

    // ---- التاريخ والتقويم ----
    fn set_date(&mut self, d: NaiveDate) {
        let s = d.format("%Y-%m-%d").to_string();
        self.session_date = s.clone(); // يفضل افتراضي لحد ما تغيّره
        self.inv().date = s;
    }

    fn open_calendar(&mut self, target: i32, text: &str) -> Result<(), String> {
        let fallback = match target {
            1 => self.tr_from,
            2 => self.tr_to,
            3 => self.add_date,
            4 => self.tf_date,
            5 => self.st_from,
            6 => self.st_to,
            _ => Local::now().date_naive(),
        };
        let d = parse_date(text).unwrap_or(fallback);
        self.cal_target = target;
        match target {
            1 => self.tr_from = d,
            2 => self.tr_to = d,
            3 => self.add_date = d,
            4 => self.tf_date = d,
            5 => self.st_from = d,
            6 => self.st_to = d,
            _ => {}
        }
        self.cal_year = d.year();
        self.cal_month = d.month();
        Ok(())
    }

    // يطبّق التاريخ المختار من التقويم على الخانة المطلوبة
    fn apply_cal_date(&mut self, d: NaiveDate) {
        match self.cal_target {
            1 => {
                self.tr_from = d;
                self.tr_from_sync = true;
            }
            2 => {
                self.tr_to = d;
                self.tr_to_sync = true;
            }
            5 => {
                self.st_from = d;
                self.st_from_sync = true;
            }
            6 => {
                self.st_to = d;
                self.st_to_sync = true;
            }
            3 => {
                self.add_date = d;
                self.add_date_sync = true;
            }
            4 => {
                self.tf_date = d;
                self.tf_date_sync = true;
            }
            _ => self.set_date(d),
        }
    }

    fn cal_nav(&mut self, delta: i32) -> Result<(), String> {
        let total = self.cal_year * 12 + (self.cal_month as i32 - 1) + delta;
        self.cal_year = total.div_euclid(12).clamp(1900, 2200);
        self.cal_month = (total.rem_euclid(12) + 1) as u32;
        Ok(())
    }

    fn pick_date(&mut self, day: i32) -> Result<(), String> {
        let d = NaiveDate::from_ymd_opt(self.cal_year, self.cal_month, day as u32).ok_or("تاريخ غير صحيح")?;
        self.apply_cal_date(d);
        Ok(())
    }

    fn pick_today(&mut self) -> Result<(), String> {
        let d = Local::now().date_naive();
        self.cal_year = d.year();
        self.cal_month = d.month();
        self.apply_cal_date(d);
        Ok(())
    }

    // ---- كشف الخزينة ----
    fn show_statement(&mut self, from: &str, to: &str) -> Result<(), String> {
        let tid = self.tr_treasury.ok_or("اختر الخزينة أولاً")?;
        let f = parse_date(from).ok_or("تاريخ البداية غير صحيح")?;
        let t = parse_date(to).ok_or("تاريخ النهاية غير صحيح")?;
        if f > t {
            return Err("تاريخ البداية بعد تاريخ النهاية".into());
        }
        self.tr_from = f;
        self.tr_to = t;
        self.tr_applied = Some((tid, f, t));
        self.tr_item = None;
        self.info.clear();
        Ok(())
    }

    fn bank_treasury(&self) -> Option<u32> {
        self.db
            .treasuries
            .iter()
            .find(|t| BANK_NAMES.iter().any(|n| *n == t.name.trim()))
            .map(|t| t.id)
    }

    // بيانات الكشف (للعرض وللتصدير): فواتير + إضافات + تحويلات
    fn statement_data(&self, tid: u32, from: NaiveDate, to: NaiveDate) -> Vec<Stmt> {
        let all = tid == ALL_TR;
        struct Ev {
            date: NaiveDate,
            kind: u8, // 0 حركة خزينة، 1 فاتورة
            no: u32,
            movement: String,
            income: Option<f64>,
            outgo: Option<f64>,
            delta: f64,
            account: String,
            notes: String,
            inv: i32,
            tx: i32,
        }
        let mut evs: Vec<Ev> = Vec::new();

        for (pos, inv) in self.db.invoices.iter().enumerate() {
            if !(inv.saved && (all || inv.treasury == Some(tid))) {
                continue;
            }
            let Some(d) = parse_date(&inv.date) else { continue };
            let t: f64 = inv.lines.iter().map(|l| l.qty * l.price).sum();
            let sale = inv.kind == 1;
            evs.push(Ev {
                date: d,
                kind: 1 + inv.kind,
                no: inv.no,
                movement: {
                    let base = format!("{} رقم {}", if sale { "فاتورة بيع" } else { "فاتورة شراء" }, inv.no);
                    if all {
                        format!("{} ({})", base, name_of(&self.db.treasuries, inv.treasury))
                    } else {
                        base
                    }
                },
                income: if sale { Some(t) } else { None },
                outgo: if sale { None } else { Some(t) },
                delta: if sale { -PURCHASE_SIGN * t } else { PURCHASE_SIGN * t },
                account: account_text(&self.db.accounts, inv.account, inv.sub),
                notes: inv.notes.clone(),
                inv: pos as i32,
                tx: -1,
            });
        }

        for tx in &self.db.transactions {
            let Some(d) = parse_date(&tx.date) else { continue };
            let txno = tx.no as i32;
            if all {
                match tx.from {
                    None => evs.push(Ev {
                        date: d,
                        kind: 0,
                        no: tx.no,
                        movement: "إضافة".to_string(),
                        income: Some(tx.amount),
                        outgo: None,
                        delta: tx.amount,
                        account: String::new(),
                        notes: tx.notes.clone(),
                        inv: -1,
                        tx: txno,
                    }),
                    // التحويل بين الخزائن بيظهر في سطرين منفصلين: منصرف من المصدر، ووارد إلى الهدف
                    Some(f) => {
                        evs.push(Ev {
                            date: d,
                            kind: 0,
                            no: tx.no,
                            movement: format!("تحويل صادر من {}", name_of(&self.db.treasuries, Some(f))),
                            income: None,
                            outgo: Some(tx.amount),
                            delta: -tx.amount,
                            account: String::new(),
                            notes: tx.notes.clone(),
                            inv: -1,
                            tx: txno,
                        });
                        evs.push(Ev {
                            date: d,
                            kind: 0,
                            no: tx.no,
                            movement: format!("تحويل وارد إلى {}", name_of(&self.db.treasuries, Some(tx.to))),
                            income: Some(tx.amount),
                            outgo: None,
                            delta: tx.amount,
                            account: String::new(),
                            notes: tx.notes.clone(),
                            inv: -1,
                            tx: txno,
                        });
                    }
                }
            } else if tx.to == tid {
                let movement = match tx.from {
                    None => "إضافة".to_string(),
                    Some(f) => format!("تحويل من {}", name_of(&self.db.treasuries, Some(f))),
                };
                evs.push(Ev {
                    date: d,
                    kind: 0,
                    no: tx.no,
                    movement,
                    income: Some(tx.amount),
                    outgo: None,
                    delta: tx.amount,
                    account: String::new(),
                    notes: tx.notes.clone(),
                    inv: -1,
                    tx: txno,
                });
            } else if tx.from == Some(tid) {
                evs.push(Ev {
                    date: d,
                    kind: 0,
                    no: tx.no,
                    movement: format!("تحويل إلى {}", name_of(&self.db.treasuries, Some(tx.to))),
                    income: None,
                    outgo: Some(tx.amount),
                    delta: -tx.amount,
                    account: String::new(),
                    notes: tx.notes.clone(),
                    inv: -1,
                    tx: txno,
                });
            }
        }
        // تحويلات شخص ← شخص تظهر بطرفيها في "الكل" (وصافي الطرفين صفر)،
        // وتظهر في كشف "درج النقدية" أو "أخرى" حسب وجود الدرج.
        // تحويلات خزينة ↔ شخص: يظهر طرف الخزينة في كشف الخزينة و"الكل"،
        // أما طرف الشخص فيظهر في "أخرى" فقط حتى لا يتكرر المبلغ في "الكل".
        let drawer = self.default_treasury();
        for t in &self.db.person_tx {
            let Some(d) = parse_date(&t.date) else { continue };
            let (fe, te) = (t.from_ep(), t.to_ep());
            let per_to_per = matches!((fe, te), (Ep::Per(..), Ep::Per(..)));
            for (ep, out) in [(fe, true), (te, false)] {
                let counterpart = if out { te } else { fe };
                let cp_text = self.ep_text(Some(counterpart));
                let (show, movement, account) = match ep {
                    Ep::Tr(x) => {
                        let name = name_of(&self.db.treasuries, Some(x));
                        let mv = if all {
                            if out { format!("تحويل صادر من {}", name) } else { format!("تحويل وارد إلى {}", name) }
                        } else if out {
                            format!("تحويل إلى {}", cp_text)
                        } else {
                            format!("تحويل من {}", cp_text)
                        };
                        let acc = if matches!(counterpart, Ep::Per(..)) { cp_text.clone() } else { String::new() };
                        (all || tid == x, mv, acc)
                    }
                    Ep::Per(..) => {
                        let name = self.ep_text(Some(ep));
                        let mv = if out { format!("تحويل صادر من {}", name) } else { format!("تحويل وارد إلى {}", name) };
                        let on_this = if per_to_per {
                            match drawer {
                                Some(dw) => tid == dw,
                                None => tid == OTHER_TR,
                            }
                        } else {
                            tid == OTHER_TR
                        };
                        ((all && per_to_per) || on_this, mv, name)
                    }
                };
                if !show {
                    continue;
                }
                evs.push(Ev {
                    date: d,
                    kind: 0,
                    no: t.no,
                    movement,
                    income: if out { None } else { Some(t.amount) },
                    outgo: if out { Some(t.amount) } else { None },
                    delta: if out { -t.amount } else { t.amount },
                    account,
                    notes: t.notes.clone(),
                    inv: -1,
                    tx: t.no as i32,
                });
            }
        }
        evs.sort_by_key(|e| (e.date, e.kind, e.no));

        // الرصيد الختامي لليوم اللي قبل تاريخ البداية
        let opening: f64 = evs.iter().filter(|e| e.date < from).map(|e| e.delta).sum();
        let prev_day = from.pred_opt().unwrap_or(from);

        let mut rows = vec![Stmt {
            serial: 1,
            movement: "رصيد سابق".to_string(),
            date: prev_day.format("%Y-%m-%d").to_string(),
            income: if opening >= 0.0 { Some(opening) } else { None },
            outgo: if opening < 0.0 { Some(-opening) } else { None },
            balance: Some(opening),
            account: String::new(),
            notes: String::new(),
            inv: -1,
            tx: -1,
        }];

        let mut balance = opening;
        for e in evs.into_iter().filter(|e| e.date >= from && e.date <= to) {
            balance += e.delta;
            rows.push(Stmt {
                serial: rows.len() + 1,
                movement: e.movement,
                date: e.date.format("%Y-%m-%d").to_string(),
                income: e.income,
                outgo: e.outgo,
                balance: Some(balance),
                account: e.account,
                notes: e.notes,
                inv: e.inv,
                tx: e.tx,
            });
        }
        rows
    }

    // ---- إضافة للبنك / تحويل بين الخزائن ----
    fn open_transfer(&mut self) -> Result<(), String> {
        self.tf_from = self.bank_treasury().map(Ep::Tr);
        self.tf_to = self.default_treasury().map(Ep::Tr);
        let d = parse_date(&self.session_date).unwrap_or_else(|| Local::now().date_naive());
        self.add_date = d;
        self.tf_date = d;
        self.add_date_sync = true;
        self.tf_date_sync = true;
        self.dlg_clear = true;
        self.add_cur = None;
        self.tf_cur = None;
        self.dlg_focus = 0;
        Ok(())
    }

    // ---- تصفّح وتعديل وحذف حركات الإضافة / التحويل ----
    // المنطقة: 0 = إضافة (from == None)، 1 = تحويل (بين خزينتين، أو بين خزينة وشخص، أو بين شخصين)
    fn region_records(&self, region: u8) -> Vec<(NaiveDate, u32)> {
        let mut v: Vec<(NaiveDate, u32)> = self
            .db
            .transactions
            .iter()
            .filter(|t| t.from.is_none() == (region == 0))
            .filter_map(|t| parse_date(&t.date).map(|d| (d, t.no)))
            .collect();
        if region == 1 {
            v.extend(self.db.person_tx.iter().filter_map(|t| parse_date(&t.date).map(|d| (d, t.no))));
        }
        v.sort();
        v
    }

    fn reset_region(&mut self, region: u8) {
        let d = parse_date(&self.session_date).unwrap_or_else(|| Local::now().date_naive());
        if region == 0 {
            self.add_cur = None;
            self.add_date = d;
            self.add_date_sync = true;
            self.add_amount_set = Some(String::new());
            self.add_notes_set = Some(String::new());
        } else {
            self.tf_cur = None;
            self.tf_from = self.bank_treasury().map(Ep::Tr);
            self.tf_to = self.default_treasury().map(Ep::Tr);
            self.tf_date = d;
            self.tf_date_sync = true;
            self.tf_amount_set = Some(String::new());
            self.tf_notes_set = Some(String::new());
        }
    }

    // يحمّل حركة في خانات منطقتها (وبيتحول الزر لـ "تحديث")
    fn load_tx(&mut self, no: u32) -> Result<(), String> {
        // تحويل فيه شخص (أرقام الحركات فريدة بين الجدولين)
        if let Some(t) = self.db.person_tx.iter().find(|t| t.no == no).cloned() {
            self.tf_cur = Some(no);
            self.tf_from = Some(t.from_ep());
            self.tf_to = Some(t.to_ep());
            self.tf_date = parse_date(&t.date).unwrap_or_else(|| Local::now().date_naive());
            self.tf_date_sync = true;
            self.tf_amount_set = Some(fmt_money(t.amount));
            self.tf_notes_set = Some(t.notes.clone());
            return Ok(());
        }
        let tx = self
            .db
            .transactions
            .iter()
            .find(|t| t.no == no)
            .cloned()
            .ok_or("الحركة غير موجودة")?;
        let d = parse_date(&tx.date).unwrap_or_else(|| Local::now().date_naive());
        if tx.from.is_none() {
            self.add_cur = Some(no);
            self.add_date = d;
            self.add_date_sync = true;
            self.add_amount_set = Some(fmt_money(tx.amount));
            self.add_notes_set = Some(tx.notes.clone());
        } else {
            self.tf_cur = Some(no);
            self.tf_from = tx.from.map(Ep::Tr);
            self.tf_to = Some(Ep::Tr(tx.to));
            self.tf_date = d;
            self.tf_date_sync = true;
            self.tf_amount_set = Some(fmt_money(tx.amount));
            self.tf_notes_set = Some(tx.notes.clone());
        }
        Ok(())
    }

    // ضغطة على صف حركة خزينة في الكشف: افتح النافذة على الحركة وحط المؤشر في الخانة المضغوطة
    fn open_tx(&mut self, no: i32, col: i32) -> Result<(), String> {
        self.open_transfer()?;
        let no = no as u32;
        self.load_tx(no)?;
        // العمود: 5 = التاريخ، 0 = ملاحظات، أي عمود تاني = المبلغ
        let f = match col {
            5 => 0,
            0 => 2,
            _ => 1,
        };
        self.dlg_focus = if self.add_cur == Some(no) { 1 + f } else { 4 + f };
        Ok(())
    }

    // تنقل بين الحركات المسجّلة فقط (dir: -1 الأقدم، +1 الأحدث)
    fn nav_tx(&mut self, region: u8, dir: i32, date_text: &str) -> Result<(), String> {
        let list = self.region_records(region);
        let cur = if region == 0 { self.add_cur } else { self.tf_cur };
        let pos = cur.and_then(|no| list.iter().position(|(_, n)| *n == no));
        match pos {
            Some(p) => {
                let np = p as i32 + dir.signum();
                if np < 0 {
                    return Err("لا توجد حركات أقدم".into());
                }
                if np as usize >= list.len() {
                    // بعد آخر حركة: ارجع لإدخال حركة جديدة
                    self.reset_region(region);
                    return Ok(());
                }
                self.load_tx(list[np as usize].1)
            }
            None => {
                let d = parse_date(date_text)
                    .unwrap_or_else(|| parse_date(&self.session_date).unwrap_or_else(|| Local::now().date_naive()));
                let target = if dir < 0 {
                    list.iter().rev().find(|(x, _)| *x <= d)
                } else {
                    list.iter().find(|(x, _)| *x >= d)
                };
                match target {
                    Some(&(_, no)) => self.load_tx(no),
                    None => Err(if dir < 0 {
                        "لا توجد حركات مسجّلة قبل هذا التاريخ".to_string()
                    } else {
                        "لا توجد حركات مسجّلة بعد هذا التاريخ".to_string()
                    }),
                }
            }
        }
    }

    fn delete_tx(&mut self, region: u8) -> Result<(), String> {
        let cur = if region == 0 { self.add_cur } else { self.tf_cur };
        let no = cur.ok_or("لا توجد حركة محمّلة للحذف")?;
        self.db.transactions.retain(|t| t.no != no);
        if region == 1 {
            self.db.person_tx.retain(|t| t.no != no);
        }
        self.reset_region(region);
        self.info = "تم حذف الحركة".to_string();
        Ok(())
    }

    // رقم فريد بين حركات الخزينة وتحويلات الأشخاص
    fn next_tx_no(&self) -> u32 {
        let a = self.db.transactions.iter().map(|t| t.no).max().unwrap_or(0);
        let b = self.db.person_tx.iter().map(|t| t.no).max().unwrap_or(0);
        a.max(b) + 1
    }

    // اسم طرف التحويل للعرض: اسم الخزينة، أو "الحساب / الشخص"
    fn ep_text(&self, ep: Option<Ep>) -> String {
        match ep {
            Some(Ep::Tr(t)) => name_of(&self.db.treasuries, Some(t)),
            Some(Ep::Per(a, s)) => account_text(&self.db.accounts, Some(a), Some(s)),
            None => String::new(),
        }
    }

    // الطرف صالح؟ الخزينة موجودة، أو الحساب الفرعي موجود داخل حسابه الرئيسي
    fn ep_check(&self, ep: Ep) -> Result<(), String> {
        match ep {
            Ep::Tr(t) => {
                if self.db.treasuries.iter().any(|x| x.id == t) {
                    Ok(())
                } else {
                    Err("الخزينة غير موجودة".into())
                }
            }
            Ep::Per(a, s) => {
                let ok = self
                    .db
                    .accounts
                    .iter()
                    .find(|x| x.id == a)
                    .and_then(|x| x.subs.iter().find(|y| y.id == s))
                    .is_some();
                if ok {
                    Ok(())
                } else {
                    Err("الحساب الفرعي المختار غير موجود".into())
                }
            }
        }
    }

    fn submit_add(&mut self, date: &str, amount: &str, notes: &str) -> Result<(), String> {
        let bank = self
            .bank_treasury()
            .ok_or("لا توجد خزينة باسم «خزينة البنك». أضفها أولاً من تبويب الأصناف والحسابات والخزائن")?;
        let d = parse_date(date).ok_or("التاريخ غير صحيح (مثال: 2026-11-12)")?;
        let amt = parse_num(amount).filter(|a| *a > 0.0).ok_or("اكتب مبلغًا صحيحًا أكبر من صفر")?;
        let cur = self.add_cur;
        if let Some(t) = self.db.transactions.iter_mut().find(|t| Some(t.no) == cur) {
            t.date = d.format("%Y-%m-%d").to_string();
            t.amount = amt;
            t.notes = notes.trim().to_string();
            self.info = "تم تحديث الحركة".to_string();
            return Ok(());
        }
        let no = self.next_tx_no();
        self.db.transactions.push(TreasuryTx {
            no,
            date: d.format("%Y-%m-%d").to_string(),
            from: None,
            to: bank,
            amount: amt,
            notes: notes.trim().to_string(),
        });
        self.info = format!(
            "تمت إضافة {} إلى {}",
            fmt_money(amt),
            name_of(&self.db.treasuries, Some(bank))
        );
        Ok(())
    }

    fn submit_transfer(&mut self, date: &str, amount: &str, notes: &str) -> Result<(), String> {
        let from = self.tf_from.ok_or("اختر الجهة المحوَّل منها (خزينة أو حساب فرعي)")?;
        let to = self.tf_to.ok_or("اختر الجهة المحوَّل إليها (خزينة أو حساب فرعي)")?;
        if from == to {
            return Err("الجهتان متطابقتان، اختر جهتين مختلفتين".into());
        }
        self.ep_check(from)?;
        self.ep_check(to)?;
        let d = parse_date(date).ok_or("التاريخ غير صحيح (مثال: 2026-11-12)")?;
        let amt = parse_num(amount).filter(|a| *a > 0.0).ok_or("اكتب مبلغًا صحيحًا أكبر من صفر")?;
        let ds = d.format("%Y-%m-%d").to_string();
        let notes = notes.trim().to_string();
        let cur = self.tf_cur;
        // التعديل: نشيل الحركة القديمة (ممكن تكون في الجدول التاني لو نوع الأطراف اتغيّر) ونحفظها بنفس رقمها
        let no = match cur {
            Some(n) => {
                self.db.transactions.retain(|t| t.no != n);
                self.db.person_tx.retain(|t| t.no != n);
                n
            }
            None => self.next_tx_no(),
        };
        match (from, to) {
            (Ep::Tr(f), Ep::Tr(t)) => self.db.transactions.push(TreasuryTx {
                no,
                date: ds,
                from: Some(f),
                to: t,
                amount: amt,
                notes,
            }),
            _ => {
                let (fa, fs, ftr) = match from {
                    Ep::Tr(t) => (0, 0, Some(t)),
                    Ep::Per(a, s) => (a, s, None),
                };
                let (ta, ts, ttr) = match to {
                    Ep::Tr(t) => (0, 0, Some(t)),
                    Ep::Per(a, s) => (a, s, None),
                };
                self.db.person_tx.push(PersonTx {
                    no,
                    date: ds,
                    from_acc: fa,
                    from_sub: fs,
                    to_acc: ta,
                    to_sub: ts,
                    from_tr: ftr,
                    to_tr: ttr,
                    amount: amt,
                    notes,
                });
            }
        }
        self.info = if cur.is_some() {
            "تم تحديث الحركة".to_string()
        } else {
            format!(
                "تم تحويل {} من {} إلى {}",
                fmt_money(amt),
                self.ep_text(Some(from)),
                self.ep_text(Some(to))
            )
        };
        Ok(())
    }

    fn statement(&self, tid: u32, from: NaiveDate, to: NaiveDate) -> (Vec<StmtView>, String) {
        let rows = self.statement_data(tid, from, to);
        let balance = rows.last().and_then(|r| r.balance).unwrap_or(0.0);
        let summary = format!(
            "عدد الحركات: {}   |   الرصيد الختامي: {}",
            rows.len() - 1,
            fmt_money(balance)
        );
        (stmt_views(&rows), summary)
    }

    // كل الفواتير (المحفوظة) اللي فيها الصنف في الفترة، من أي خزينة
    fn item_statement(&self, uid: u32, from: NaiveDate, to: NaiveDate) -> (Vec<Stmt>, String) {
        let name = name_of(&self.db.items, Some(uid));
        let mut list: Vec<(NaiveDate, usize)> = self
            .db
            .invoices
            .iter()
            .enumerate()
            .filter(|(_, i)| i.saved && i.lines.iter().any(|l| l.item == uid))
            .filter_map(|(p, i)| parse_date(&i.date).map(|d| (d, p)))
            .filter(|(d, _)| *d >= from && *d <= to)
            .collect();
        list.sort_by_key(|&(d, p)| (d, self.db.invoices[p].kind, self.db.invoices[p].no));

        let mut total_qty = 0.0;
        let rows: Vec<Stmt> = list
            .iter()
            .enumerate()
            .map(|(k, &(d, p))| {
                let inv = &self.db.invoices[p];
                let total: f64 = inv.lines.iter().map(|l| l.qty * l.price).sum();
                let mine: Vec<&Line> = inv.lines.iter().filter(|l| l.item == uid).collect();
                let sale = inv.kind == 1;
                let q: f64 = mine.iter().map(|l| l.qty).sum();
                total_qty += if sale { -q } else { q };
                let parts: Vec<String> = mine
                    .iter()
                    .map(|l| format!("{} × {}", fmt_qty(l.qty), fmt_money(l.price)))
                    .collect();
                let mut notes = format!("الكمية × السعر: {}", parts.join(" ، "));
                if !inv.notes.trim().is_empty() {
                    notes.push_str(" | ");
                    notes.push_str(inv.notes.trim());
                }
                Stmt {
                    serial: k + 1,
                    movement: format!("{} رقم {}", if sale { "فاتورة بيع" } else { "فاتورة شراء" }, inv.no),
                    date: d.format("%Y-%m-%d").to_string(),
                    income: if sale { Some(total) } else { None },
                    outgo: if sale { None } else { Some(total) },
                    balance: None,
                    account: account_text(&self.db.accounts, inv.account, inv.sub),
                    notes,
                    inv: p as i32,
                    tx: -1,
                }
            })
            .collect();
        let summary = format!(
            "الصنف: {}   |   عدد الفواتير: {}   |   صافي الكمية (شراء − بيع): {}",
            name,
            rows.len(),
            fmt_qty(total_qty)
        );
        (rows, summary)
    }

    fn current_view(&self) -> (Vec<StmtView>, String) {
        let Some((tid, f, t)) = self.tr_applied else {
            return (vec![], String::new());
        };
        match self.tr_item {
            Some(uid) => {
                let (rows, summary) = self.item_statement(uid, f, t);
                (stmt_views(&rows), summary)
            }
            None => self.statement(tid, f, t),
        }
    }

    // ---- تقرير حركة المخزن ----
    fn show_stock(&mut self, from: &str, to: &str) -> Result<(), String> {
        let f = parse_date(from).ok_or("تاريخ البداية غير صحيح")?;
        let t = parse_date(to).ok_or("تاريخ النهاية غير صحيح")?;
        if f > t {
            return Err("تاريخ البداية بعد تاريخ النهاية".into());
        }
        self.st_from = f;
        self.st_to = t;
        self.st_applied = Some((f, t));
        Ok(())
    }

    // الأصناف بترتيب تبويب الأصناف، من غير الأصناف الخدمية
    fn stock_rows_raw(&self) -> Vec<StockRow> {
        let Some((from, to)) = self.st_applied else {
            return vec![];
        };
        // لكل صنف: (رصيد سابق، شراء الفترة، بيع الفترة) من الفواتير المحفوظة
        let mut sums: HashMap<u32, (f64, f64, f64)> = HashMap::new();
        for inv in self.db.invoices.iter().filter(|i| i.saved) {
            let Some(d) = parse_date(&inv.date) else { continue };
            if d > to {
                continue;
            }
            let sale = inv.kind == 1;
            for l in &inv.lines {
                let e = sums.entry(l.item).or_insert((0.0, 0.0, 0.0));
                if d < from {
                    if sale {
                        e.0 -= l.qty;
                    } else {
                        e.0 += l.qty;
                    }
                } else if sale {
                    e.2 += l.qty;
                } else {
                    e.1 += l.qty;
                }
            }
        }
        self.db
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| !it.service)
            .map(|(pos, it)| {
                let (opening, purchases, sales) = sums.get(&it.id).copied().unwrap_or((0.0, 0.0, 0.0));
                StockRow {
                    uid: it.id,
                    code: pos + 1,
                    name: it.name.clone(),
                    opening,
                    sales,
                    purchases,
                    balance: opening + purchases - sales,
                }
            })
            .collect()
    }

    fn stock_view(&self) -> (Vec<StockView>, String) {
        if self.st_applied.is_none() {
            return (vec![], String::new());
        }
        let rows = self.stock_rows_raw();
        let n = rows.len();
        let views = rows
            .iter()
            .map(|r| StockView {
                code: r.code.to_string().into(),
                name: r.name.clone().into(),
                opening: fmt_qty(r.opening).into(),
                sales: fmt_qty(r.sales).into(),
                purchases: fmt_qty(r.purchases).into(),
                balance: fmt_qty(r.balance).into(),
                uid: r.uid as i32,
            })
            .collect();
        (views, format!("عدد الأصناف: {}", n))
    }

    fn export_stock(&mut self) -> Result<(), String> {
        let (f, t) = self.st_applied.ok_or("اعرض التقرير أولاً ثم صدّره")?;
        let rows = self.stock_rows_raw();
        let default_name = format!(
            "تقرير حركة المخزن - {} إلى {}.xlsx",
            f.format("%Y-%m-%d"),
            t.format("%Y-%m-%d")
        );
        let Some(path) = self.pick_save("تصدير إلى Excel", &default_name, "Excel", &["xlsx"]) else {
            return Ok(());
        };
        write_stock_xlsx(&path, f, t, &rows).map_err(|e| format!("تعذّر حفظ الملف: {}", e))?;
        self.st_info = format!("تم حفظ الملف: {}", path.display());
        Ok(())
    }

    // ---- نافذة تعديل الصنف (من التبويب الأول) ----
    fn open_item_dialog(&mut self, idx: i32) -> Result<(), String> {
        let it = self.db.items.get(idx as usize).ok_or("الصنف غير موجود")?;
        self.item_dlg_uid = Some(it.id);
        self.item_dlg_fill = true;
        Ok(())
    }

    fn save_item(&mut self, name: &str, service: bool) -> Result<(), String> {
        let uid = self.item_dlg_uid.ok_or("لا يوجد صنف مفتوح")?;
        let pos = self.db.items.iter().position(|i| i.id == uid).ok_or("الصنف غير موجود")?;
        let n = name.trim();
        if n.is_empty() {
            return Err("اسم الصنف لا يمكن أن يكون فارغًا".into());
        }
        if self.db.items.iter().enumerate().any(|(i, x)| i != pos && x.name == n) {
            return Err("الاسم موجود بالفعل".into());
        }
        self.db.items[pos].name = n.to_string();
        self.db.items[pos].service = service;
        if service {
            self.db.items[pos].last_price = None; // الصنف الخدمي مبنحفظش له سعر
        }
        Ok(())
    }

    fn delete_item_dialog(&mut self) -> Result<(), String> {
        let uid = self.item_dlg_uid.ok_or("لا يوجد صنف مفتوح")?;
        let pos = self.db.items.iter().position(|i| i.id == uid).ok_or("الصنف غير موجود")?;
        self.delete_from_list(0, pos as i32)?;
        self.item_dlg_uid = None;
        Ok(())
    }

    // ---- نافذة تعديل الحساب والحسابات الفرعية ----
    fn acc_pos(&self) -> Result<usize, String> {
        let uid = self.acc_dlg_uid.ok_or("لا يوجد حساب مفتوح")?;
        let pos = self.db.accounts.iter().position(|a| a.id == uid).ok_or("الحساب غير موجود")?;
        Ok(pos)
    }

    fn open_account_dialog(&mut self, idx: i32) -> Result<(), String> {
        let a = self.db.accounts.get(idx as usize).ok_or("الحساب غير موجود")?;
        self.acc_dlg_uid = Some(a.id);
        self.acc_dlg_fill = true;
        Ok(())
    }

    fn save_account(&mut self, name: &str) -> Result<(), String> {
        let pos = self.acc_pos()?;
        self.rename_in_list(1, pos as i32, name)
    }

    fn delete_account_dialog(&mut self) -> Result<(), String> {
        let pos = self.acc_pos()?;
        self.delete_from_list(1, pos as i32)?;
        self.acc_dlg_uid = None;
        Ok(())
    }

    fn add_sub(&mut self, name: &str) -> Result<(), String> {
        let pos = self.acc_pos()?;
        let mut next_sub_id = self.db.accounts[pos].subs.iter().map(|x| x.id).max().unwrap_or(0).saturating_add(1).max(1);
        add_named(&mut self.db.accounts[pos].subs, name, &mut next_sub_id)
    }

    fn rename_sub(&mut self, idx: i32, text: &str) -> Result<(), String> {
        let pos = self.acc_pos()?;
        let subs = &mut self.db.accounts[pos].subs;
        let Some(real) = reg_pos(subs, idx) else {
            return Ok(());
        };
        let name = text.trim();
        if name.is_empty() {
            return Err("الاسم لا يمكن أن يكون فارغًا".into());
        }
        if subs.iter().enumerate().any(|(i, n)| i != real && n.name == name) {
            return Err("الاسم موجود بالفعل".into());
        }
        subs[real].name = name.to_string();
        Ok(())
    }

    fn reorder_sub(&mut self, from: i32, to: i32) -> Result<(), String> {
        let pos = self.acc_pos()?;
        let subs = &mut self.db.accounts[pos].subs;
        let (Some(fp), Some(tp)) = (reg_pos(subs, from), reg_pos(subs, to)) else {
            return Ok(());
        };
        if fp == tp {
            return Ok(());
        }
        let x = subs.remove(fp);
        subs.insert(tp, x);
        Ok(())
    }

    fn delete_sub(&mut self, idx: i32) -> Result<(), String> {
        let pos = self.acc_pos()?;
        let acc_id = self.db.accounts[pos].id;
        let Some(real) = reg_pos(&self.db.accounts[pos].subs, idx) else {
            return Ok(());
        };
        let sub = &self.db.accounts[pos].subs[real];
        let (sid, name) = (sub.id, sub.name.clone());
        if self.sub_used(acc_id, sid) {
            return Err(format!("لا يمكن حذف «{}» لأنه مستخدم في فواتير أو تحويلات", name));
        }
        for inv in &mut self.db.invoices {
            if inv.account == Some(acc_id) && inv.sub == Some(sid) {
                inv.sub = None;
            }
        }
        self.db.accounts[pos].subs.remove(real);
        Ok(())
    }

    // دبل كليك على صنف: افتح تبويب الخزينة بنفس الفترة وبفواتير الصنف
    fn open_stock_item(&mut self, uid: i32) -> Result<(), String> {
        let (f, t) = self.st_applied.ok_or("اعرض التقرير أولاً")?;
        let uid = uid as u32;
        if !self.db.items.iter().any(|i| i.id == uid) {
            return Err("الصنف غير موجود".into());
        }
        self.tr_item = Some(uid);
        self.tr_from = f;
        self.tr_to = t;
        self.tr_from_sync = true;
        self.tr_to_sync = true;
        self.tr_applied = Some((self.tr_treasury.unwrap_or(0), f, t));
        self.info.clear();
        Ok(())
    }

    fn goto_invoice(&mut self, i: i32) -> Result<(), String> {
        if i < 0 || i as usize >= self.db.invoices.len() {
            return Err("الفاتورة غير موجودة".into());
        }
        let k = self.db.invoices[i as usize].kind;
        if k != self.kind {
            self.last_cur[self.kind as usize] = self.cur;
            self.kind = k;
        }
        self.cur = i as usize;
        self.selected = -1;
        self.sel_item = None;
        self.want_tab = Some(if k == 1 { 4 } else { 1 });
        Ok(())
    }

    fn export_statement(&mut self) -> Result<(), String> {
        let (tid, f, t) = self.tr_applied.ok_or("اعرض الكشف أولاً ثم صدّره")?;
        let (rows, subtitle, tname) = match self.tr_item {
            Some(uid) => {
                let n = name_of(&self.db.items, Some(uid));
                (self.item_statement(uid, f, t).0, format!("الصنف: {}", n), n)
            }
            None => {
                let n = if tid == ALL_TR {
                    "الكل".to_string()
                } else if tid == OTHER_TR {
                    "أخرى".to_string()
                } else {
                    name_of(&self.db.treasuries, Some(tid))
                };
                (self.statement_data(tid, f, t), format!("الخزينة: {}", n), n)
            }
        };
        let default_name = format!(
            "حركة الخزينة - {} - {} إلى {}.xlsx",
            tname,
            f.format("%Y-%m-%d"),
            t.format("%Y-%m-%d")
        );
        let safe: String = default_name
            .chars()
            .map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c })
            .collect();
        let Some(path) = self.pick_save("تصدير إلى Excel", &safe, "Excel", &["xlsx"]) else {
            return Ok(()); // المستخدم ألغى
        };
        write_xlsx(&path, &subtitle, f, t, &rows).map_err(|e| format!("تعذّر حفظ الملف: {}", e))?;
        self.info = format!("تم حفظ الملف: {}", path.display());
        Ok(())
    }


    // ---- المطابقة ----
    // كل الحسابات الفرعية بترتيب العرض: (معرّف الحساب، معرّف الفرعي)
    fn recon_subs(&self) -> Vec<(u32, u32)> {
        self.db
            .accounts
            .iter()
            .flat_map(|a| a.subs.iter().map(move |s| (a.id, s.id)))
            .collect()
    }

    // رصيد الحساب الفرعي = اللي دخله من تحويلات − اللي خرج منه (موجب = فلوس معاه، يعني مستحق لينا)
    fn sub_balance(&self, acc: u32, sub: u32) -> f64 {
        let ep = Ep::Per(acc, sub);
        self.db
            .person_tx
            .iter()
            .map(|t| {
                let mut d = 0.0;
                if t.to_ep() == ep {
                    d += t.amount;
                }
                if t.from_ep() == ep {
                    d -= t.amount;
                }
                d
            })
            .sum()
    }

    // (المستحقات، البنك الفعلي، الإجمالي، إجمالي البرنامج، الصافي)
    fn recon_totals(&self) -> (f64, f64, f64, f64, f64) {
        let r = &self.db.recon;
        let subs: f64 = self
            .recon_subs()
            .into_iter()
            .filter(|k| !r.off.contains(k))
            .map(|(a, s)| self.sub_balance(a, s))
            .sum();
        let dues = subs + r.extras.iter().map(|x| x.amount).sum::<f64>();
        let bank: f64 = r.banks.iter().map(|x| x.amount).sum();
        let total = bank + r.cash + dues;
        let prog = r.prog_bank + r.prog_cash;
        (dues, bank, total, prog, total - prog)
    }

    fn recon_rows(&self) -> (Vec<ReconRow>, Vec<ReconRow>) {
        let r = &self.db.recon;
        let (dues, bank, total, prog, net) = self.recon_totals();
        let amt = |x: f64| if x.abs() < 0.005 { String::new() } else { fmt_money(x) };

        let mut d: Vec<ReconRow> = Vec::new();
        d.push(recon_row(4, 0, 0, "الحسابات الفرعية (علّم اللي يدخل في المطابقة)", String::new(), false, false, 0));
        let mut k = 0;
        for a in &self.db.accounts {
            for s in &a.subs {
                let on = !r.off.contains(&(a.id, s.id));
                d.push(recon_row(
                    3,
                    0,
                    k,
                    &account_text(&self.db.accounts, Some(a.id), Some(s.id)),
                    fmt_money(self.sub_balance(a.id, s.id)),
                    on,
                    false,
                    0,
                ));
                k += 1;
            }
        }
        d.push(recon_row(4, 0, 0, "بنود أخرى (المبلغ بالسالب لو عليك)", String::new(), false, false, 0));
        for (i, x) in r.extras.iter().enumerate() {
            d.push(recon_row(2, 1, i as i32, &x.name, amt(x.amount), false, false, 0));
        }
        d.push(recon_row(5, 1, 0, "＋ إضافة بند", String::new(), false, false, 0));
        d.push(recon_row(0, 0, 0, "إجمالي المستحقات", fmt_money(dues), false, true, 0));

        let mut v: Vec<ReconRow> = Vec::new();
        v.push(recon_row(4, 0, 0, "البنوك الفعلية (تفصيل)", String::new(), false, false, 0));
        for (i, x) in r.banks.iter().enumerate() {
            v.push(recon_row(2, 2, i as i32, &x.name, amt(x.amount), false, false, 0));
        }
        v.push(recon_row(5, 2, 0, "＋ إضافة بنك", String::new(), false, false, 0));
        v.push(recon_row(0, 0, 1, "البنك الفعلي", fmt_money(bank), false, false, 0));
        v.push(recon_row(1, 3, 0, "النقدية في اليد", amt(r.cash), false, false, 0));
        v.push(recon_row(0, 0, 2, "المستحقات", fmt_money(dues), false, false, 0));
        v.push(recon_row(0, 0, 3, "الإجمالي", fmt_money(total), false, true, 0));
        v.push(recon_row(1, 4, 0, "بنك البرنامج", amt(r.prog_bank), false, false, 0));
        v.push(recon_row(1, 5, 0, "نقدية البرنامج", amt(r.prog_cash), false, false, 0));
        v.push(recon_row(0, 0, 4, "إجمالي البرنامج", fmt_money(prog), false, true, 0));
        let ok = net.abs() < 0.005;
        v.push(recon_row(
            0,
            0,
            5,
            if ok { "الصافي (لازم = 0) — ✔ مطابق" } else { "الصافي (لازم = 0) — ⚠ يوجد فرق" },
            fmt_money(if ok { 0.0 } else { net }),
            false,
            true,
            if ok { 1 } else { 2 },
        ));
        (d, v)
    }

    fn recon_toggle(&mut self, idx: i32) -> Result<(), String> {
        let subs = self.recon_subs();
        let Some(&key) = usize::try_from(idx).ok().and_then(|i| subs.get(i)) else {
            return Ok(());
        };
        let off = &mut self.db.recon.off;
        if let Some(p) = off.iter().position(|&x| x == key) {
            off.remove(p);
        } else {
            off.push(key);
        }
        Ok(())
    }

    fn recon_list_mut(&mut self, grp: i32) -> Option<&mut Vec<ReconItem>> {
        match grp {
            1 => Some(&mut self.db.recon.extras),
            2 => Some(&mut self.db.recon.banks),
            _ => None,
        }
    }

    fn recon_set_name(&mut self, grp: i32, idx: i32, t: &str) -> Result<(), String> {
        if let Some(it) = self.recon_list_mut(grp).and_then(|l| usize::try_from(idx).ok().and_then(move |i| l.get_mut(i))) {
            it.name = t.trim().to_string();
        }
        Ok(())
    }

    fn recon_set_amount(&mut self, grp: i32, idx: i32, t: &str) -> Result<(), String> {
        let tt = t.trim();
        let v = if tt.is_empty() || tt == "-" {
            0.0
        } else {
            parse_num(tt).ok_or_else(|| "المبلغ غير صالح".to_string())?
        };
        match grp {
            1 | 2 => {
                if let Some(it) = self.recon_list_mut(grp).and_then(|l| usize::try_from(idx).ok().and_then(move |i| l.get_mut(i))) {
                    it.amount = v;
                }
            }
            3 => self.db.recon.cash = v,
            4 => self.db.recon.prog_bank = v,
            5 => self.db.recon.prog_cash = v,
            _ => {}
        }
        Ok(())
    }

    fn recon_add(&mut self, grp: i32) -> Result<(), String> {
        if let Some(l) = self.recon_list_mut(grp) {
            l.push(ReconItem::default());
        }
        Ok(())
    }

    fn recon_remove(&mut self, grp: i32, idx: i32) -> Result<(), String> {
        if let Some(l) = self.recon_list_mut(grp) {
            if let Ok(i) = usize::try_from(idx) {
                if i < l.len() {
                    l.remove(i);
                }
            }
        }
        Ok(())
    }

    // ---- الأشخاص ----
    fn person_pos(&self) -> Result<usize, String> {
        let uid = self.person_dlg_uid.ok_or("لا يوجد شخص مفتوح")?;
        self.db.persons.iter().position(|p| p.id == uid).ok_or_else(|| "الشخص غير موجود".to_string())
    }

    fn open_person_dialog(&mut self, idx: i32) -> Result<(), String> {
        let p = self.db.persons.get(idx as usize).ok_or("الشخص غير موجود")?;
        self.person_dlg_uid = Some(p.id);
        self.person_dlg_fill = true;
        Ok(())
    }

    fn save_person(&mut self, name: &str, supplier: bool, customer: bool, employee: bool) -> Result<(), String> {
        let pos = self.person_pos()?;
        let n = name.trim();
        if n.is_empty() {
            return Err("اسم الشخص لا يمكن أن يكون فارغًا".into());
        }
        if self.db.persons.iter().enumerate().any(|(i, x)| i != pos && x.name == n) {
            return Err("الاسم موجود بالفعل".into());
        }
        let p = &mut self.db.persons[pos];
        p.name = n.to_string();
        p.supplier = supplier;
        p.customer = customer;
        p.employee = employee;
        Ok(())
    }

    fn delete_person_dialog(&mut self) -> Result<(), String> {
        let pos = self.person_pos()?;
        self.delete_person_at(pos as i32)?;
        self.person_dlg_uid = None;
        Ok(())
    }

    // الحساب الفرعي مستخدم في فواتير أو تحويلات بين أشخاص؟
    fn sub_used(&self, acc: u32, sid: u32) -> bool {
        self.db
            .invoices
            .iter()
            .any(|inv| inv.account == Some(acc) && inv.sub == Some(sid) && (inv.saved || !inv.lines.is_empty()))
            || self
                .db
                .person_tx
                .iter()
                .any(|t| (t.from_acc == acc && t.from_sub == sid) || (t.to_acc == acc && t.to_sub == sid))
    }

    fn delete_person_at(&mut self, idx: i32) -> Result<(), String> {
        if idx < 0 || idx as usize >= self.db.persons.len() {
            return Ok(());
        }
        self.db.persons.remove(idx as usize);
        Ok(())
    }

    // ---- tags الحسابات الفرعية داخل الفاتورة ----
    fn inv_tags(&self) -> (Vec<TagView>, f32) {
        let inv = &self.db.invoices[self.cur];
        let Some(acc) = inv.account.and_then(|u| self.db.accounts.iter().find(|a| a.id == u)) else {
            return (vec![], 0.0);
        };
        let items: Vec<(i32, String)> = acc.subs.iter().enumerate().map(|(i, s)| (i as i32, s.name.clone())).collect();
        let (mut t, h) = flow_tags(items, 26.0, self.inv_w);
        for (tv, s) in t.iter_mut().zip(acc.subs.iter()) {
            tv.on = inv.sub == Some(s.id);
        }
        (t, h)
    }

    // اختيار / إلغاء اختيار حساب فرعي في الفاتورة (idx = ترتيبه داخل الحساب)
    fn toggle_sub(&mut self, idx: i32) -> Result<(), String> {
        let sid = {
            let inv = &self.db.invoices[self.cur];
            let acc = inv
                .account
                .and_then(|u| self.db.accounts.iter().find(|a| a.id == u))
                .ok_or("اختر الحساب أولاً")?;
            acc.subs.get(idx.max(0) as usize).ok_or("الحساب الفرعي غير موجود")?.id
        };
        let inv = self.inv();
        inv.sub = if inv.sub == Some(sid) { None } else { Some(sid) };
        Ok(())
    }

    fn sub_name(&self, acc: Option<u32>, sub: Option<u32>) -> String {
        acc.and_then(|u| self.db.accounts.iter().find(|a| a.id == u))
            .and_then(|a| a.subs.iter().find(|s| Some(s.id) == sub))
            .map(|s| s.name.clone())
            .unwrap_or_default()
    }

    // ---- نافذة الاختيار ----
    fn picker_list(&self) -> Vec<(usize, String)> {
        // 6 = الحساب الفرعي للحساب الحالي في الفاتورة (0 = الحساب الأساسي فقط، وبعده الفرعيات بموضع+1)
        if self.picker_kind == 6 {
            let q = norm_digits(&self.picker_query).to_lowercase();
            let acc = self
                .db
                .invoices
                .get(self.cur)
                .and_then(|i| i.account)
                .and_then(|u| self.db.accounts.iter().find(|a| a.id == u));
            let mut v = vec![(0usize, "بدون حساب فرعي (الحساب الأساسي فقط)".to_string())];
            if let Some(a) = acc {
                for (i, s) in a.subs.iter().enumerate() {
                    v.push((i + 1, format!("{} - {}", i + 1, s.name)));
                }
            }
            return v
                .into_iter()
                .filter(|(_, s)| q.is_empty() || s.to_lowercase().contains(&q))
                .collect();
        }
        // 3 = خزينة كشف الخزينة: أول بند "الكل" (0)، وبعده الخزائن بموضع+1، وآخر بند "أخرى" (للحركات بين الأشخاص)
        if self.picker_kind == 3 {
            let q = norm_digits(&self.picker_query).to_lowercase();
            let mut v = vec![(0usize, "الكل".to_string())];
            for (i, n) in self.db.treasuries.iter().enumerate() {
                v.push((i + 1, format!("{} - {}", i + 1, n.name)));
            }
            v.push((self.db.treasuries.len() + 1, "أخرى".to_string()));
            return v
                .into_iter()
                .filter(|(_, s)| q.is_empty() || s.to_lowercase().contains(&q))
                .collect();
        }
        let list = match self.picker_kind {
            0 => &self.db.items,
            1 => &self.db.accounts,
            _ => &self.db.treasuries,
        };
        let q = norm_digits(&self.picker_query).to_lowercase();
        list.iter()
            .enumerate()
            .map(|(i, n)| (i, format!("{} - {}", i + 1, n.name)))
            .filter(|(_, s)| q.is_empty() || s.to_lowercase().contains(&q))
            .collect()
    }

    // نافذة اختيار طرف التحويل (4 من، 5 إلى):
    // (القائمة الرئيسية: الخزائن ثم الحسابات الرئيسية اللي فيها موردين، الموردين داخل الحساب المفتوح)
    fn tree_lists(&self) -> (Vec<(TreeEntry, String)>, Vec<(usize, String)>) {
        let q = norm_digits(&self.picker_query).to_lowercase();
        let mut main: Vec<(TreeEntry, String)> = self
            .db
            .treasuries
            .iter()
            .enumerate()
            .map(|(i, t)| (TreeEntry::Tr(i), format!("{} - {}", i + 1, t.name)))
            .collect();
        for (i, a) in self.db.accounts.iter().enumerate() {
            if !a.subs.is_empty() {
                main.push((TreeEntry::Acc(i), format!("{} - {}", i + 1, a.name)));
            }
        }
        main.retain(|(_, s)| q.is_empty() || s.to_lowercase().contains(&q));
        let qs = norm_digits(&self.picker_sub_query).to_lowercase();
        let subs: Vec<(usize, String)> = match self.picker_acc.and_then(|u| self.db.accounts.iter().find(|a| a.id == u)) {
            Some(a) => a
                .subs
                .iter()
                .enumerate()
                .map(|(i, s)| (i, format!("{} - {}", i + 1, s.name)))
                .filter(|(_, s)| qs.is_empty() || s.to_lowercase().contains(&qs))
                .collect(),
            None => vec![],
        };
        (main, subs)
    }

    fn open_picker(&mut self, kind: i32) -> Result<(), String> {
        self.picker_kind = kind;
        self.picker_query.clear();
        self.picker_sub_query.clear();
        self.picker_level = 0;
        self.picker_acc = None;
        Ok(())
    }

    fn picker_search(&mut self, q: &str) -> Result<(), String> {
        if self.picker_level == 1 && matches!(self.picker_kind, 4 | 5) {
            self.picker_sub_query = q.to_string();
        } else {
            self.picker_query = q.to_string();
        }
        Ok(())
    }

    // ضغطة على حساب رئيسي له موردين: ندخل عليهم من غير ما النافذة تتقفل
    fn picker_enter(&mut self, i: i32) -> Result<(), String> {
        if let Some(TreeEntry::Acc(p)) = self.picker_tree.get(i.max(0) as usize).copied() {
            self.picker_acc = self.db.accounts.get(p).map(|a| a.id);
            self.picker_sub_query.clear();
            self.picker_level = 1;
        }
        Ok(())
    }

    fn picker_back(&mut self) -> Result<(), String> {
        self.picker_level = 0;
        self.picker_query.clear();
        Ok(())
    }

    // اختيار خزينة من القائمة الرئيسية
    fn picker_choose_tree(&mut self, i: i32) -> Result<(), String> {
        let Some(TreeEntry::Tr(p)) = self.picker_tree.get(i.max(0) as usize).copied() else {
            return Ok(());
        };
        let id = self.db.treasuries.get(p).map(|t| t.id).ok_or("الخزينة غير موجودة")?;
        if self.picker_kind == 4 {
            self.tf_from = Some(Ep::Tr(id));
        } else {
            self.tf_to = Some(Ep::Tr(id));
        }
        Ok(())
    }

    // اختيار شخص (مورد) داخل الحساب الرئيسي المفتوح
    fn picker_choose_sub(&mut self, i: i32) -> Result<(), String> {
        let pos = *self.picker_sub_matches.get(i.max(0) as usize).ok_or("اختيار غير صحيح")?;
        let acc = self.picker_acc.ok_or("اختر الحساب الرئيسي أولاً")?;
        let sid = self
            .db
            .accounts
            .iter()
            .find(|a| a.id == acc)
            .and_then(|a| a.subs.get(pos))
            .map(|s| s.id)
            .ok_or("الشخص غير موجود")?;
        let ep = Ep::Per(acc, sid);
        if self.picker_kind == 4 {
            self.tf_from = Some(ep);
        } else {
            self.tf_to = Some(ep);
        }
        Ok(())
    }

    fn picker_choose(&mut self, i: i32) -> Result<(), String> {
        if matches!(self.picker_kind, 4 | 5) {
            return self.picker_choose_tree(i);
        }
        let pos = *self.picker_matches.get(i as usize).ok_or("اختيار غير صحيح")?;
        match self.picker_kind {
            0 => {
                self.sel_item = Some(self.db.items[pos].id);
                self.price_fill = self.auto_price_update();
            }
            1 => {
                let uid = self.db.accounts[pos].id;
                let inv = self.inv();
                if inv.account != Some(uid) {
                    inv.sub = None;
                }
                inv.account = Some(uid);
            }
            6 => {
                let acc = self.db.invoices[self.cur].account;
                let sub = if pos == 0 {
                    None
                } else {
                    acc.and_then(|u| self.db.accounts.iter().find(|a| a.id == u))
                        .and_then(|a| a.subs.get(pos - 1))
                        .map(|s| s.id)
                };
                self.inv().sub = sub;
            }
            3 => {
                self.tr_treasury = Some(if pos == 0 {
                    ALL_TR
                } else if pos == self.db.treasuries.len() + 1 {
                    OTHER_TR
                } else {
                    self.db.treasuries[pos - 1].id
                })
            }
            _ => {
                let uid = self.db.treasuries[pos].id;
                self.inv().treasury = Some(uid);
            }
        }
        Ok(())
    }

    // ---- ترتيب وحذف عناصر التبويب الأول ----
    fn reorder_list(&mut self, kind: i32, from: i32, to: i32) -> Result<(), String> {
        if kind == 3 {
            let n = self.db.persons.len() as i32;
            if from < 0 || to < 0 || from >= n || to >= n || from == to {
                return Ok(());
            }
            let x = self.db.persons.remove(from as usize);
            self.db.persons.insert(to as usize, x);
            return Ok(());
        }
        let list = match kind {
            0 => &mut self.db.items,
            1 => &mut self.db.accounts,
            _ => &mut self.db.treasuries,
        };
        let n = list.len() as i32;
        if from < 0 || to < 0 || from >= n || to >= n || from == to {
            return Ok(());
        }
        let x = list.remove(from as usize);
        list.insert(to as usize, x);
        Ok(())
    }

    // تغيير الاسم: الفواتير بتشير للمعرّف الثابت، فالاسم الجديد بيظهر في كل الفواتير القديمة تلقائيًا
    fn rename_in_list(&mut self, kind: i32, idx: i32, text: &str) -> Result<(), String> {
        let list = match kind {
            0 => &mut self.db.items,
            1 => &mut self.db.accounts,
            _ => &mut self.db.treasuries,
        };
        if idx < 0 || idx as usize >= list.len() {
            return Ok(());
        }
        let name = text.trim();
        if name.is_empty() {
            return Err("الاسم لا يمكن أن يكون فارغًا".into());
        }
        if list.iter().enumerate().any(|(i, n)| i != idx as usize && n.name == name) {
            return Err("الاسم موجود بالفعل".into());
        }
        list[idx as usize].name = name.to_string();
        Ok(())
    }

    fn delete_from_list(&mut self, kind: i32, idx: i32) -> Result<(), String> {
        if kind == 3 {
            return self.delete_person_at(idx);
        }
        let list = match kind {
            0 => &self.db.items,
            1 => &self.db.accounts,
            _ => &self.db.treasuries,
        };
        if idx < 0 || idx as usize >= list.len() {
            return Ok(());
        }
        let uid = list[idx as usize].id;
        let name = list[idx as usize].name.clone();

        // ممنوع الحذف لو العنصر داخل فاتورة محفوظة أو فيها أصناف (عشان ما تبوظش القيود)
        let used = self.db.invoices.iter().any(|inv| {
            (inv.saved || !inv.lines.is_empty())
                && match kind {
                    0 => inv.lines.iter().any(|l| l.item == uid),
                    1 => inv.account == Some(uid),
                    _ => inv.treasury == Some(uid),
                }
        });
        let used_tx = (kind == 2
            && (self.db.transactions.iter().any(|t| t.to == uid || t.from == Some(uid))
                || self.db.person_tx.iter().any(|t| t.from_tr == Some(uid) || t.to_tr == Some(uid))))
            || (kind == 1 && self.db.person_tx.iter().any(|t| t.from_acc == uid || t.to_acc == uid));
        if used || used_tx {
            return Err(format!("لا يمكن حذف «{}» لأنه مستخدم في فواتير أو حركات خزينة", name));
        }

        // الفواتير الفاضية (المسودات) بنفك ارتباطها بالعنصر
        for inv in &mut self.db.invoices {
            match kind {
                1 => {
                    if inv.account == Some(uid) {
                        inv.account = None;
                        inv.sub = None;
                    }
                }
                2 => {
                    if inv.treasury == Some(uid) {
                        inv.treasury = None;
                    }
                }
                _ => {}
            }
        }
        match kind {
            0 => {
                self.db.items.remove(idx as usize);
                if self.sel_item == Some(uid) {
                    self.sel_item = None;
                }
                if self.tr_item == Some(uid) {
                    self.tr_item = None;
                    self.tr_applied = None;
                }
            }
            1 => {
                self.db.accounts.remove(idx as usize);
            }
            _ => {
                self.db.treasuries.remove(idx as usize);
                if self.tr_treasury == Some(uid) {
                    self.tr_treasury = None;
                }
                if matches!(self.tr_applied, Some((t, _, _)) if t == uid) {
                    self.tr_applied = None;
                }
            }
        }
        Ok(())
    }
}

// ====================== تحديث البرنامج ======================

// بعد نجاح التحديث: مسار البرنامج الجديد اللي يتشغّل بعد قفل النافذة
static RESTART_EXE: Mutex<Option<PathBuf>> = Mutex::new(None);

struct UpdateJob {
    project: PathBuf,
    cargo: String,
    staging: PathBuf,
    files: Vec<(PathBuf, String)>, // (الملف المجهّز، مساره النسبي داخل المشروع)
}

fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // بدون نافذة كونسول
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

fn is_source_name(n: &str) -> bool {
    let l = n.to_lowercase();
    l.ends_with(".slint") || l.ends_with(".rs") || l.ends_with(".toml")
}

fn is_project_dir(d: &Path) -> bool {
    fs::read_to_string(d.join("Cargo.toml")).map_or(false, |s| {
        s.lines().any(|l| l.replace(' ', "") == "name=\"accounting\"")
    })
}

// مجلد مشروع البرنامج: من المجلد الحالي أو من مكان ملف التشغيل وللأعلى
fn find_project_dir() -> Option<PathBuf> {
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(c) = std::env::current_dir() {
        starts.push(c);
    }
    if let Some(p) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        starts.push(p);
    }
    for s in starts {
        for d in s.ancestors().take(6) {
            if is_project_dir(d) {
                return Some(d.to_path_buf());
            }
        }
    }
    None
}

fn find_cargo() -> Option<String> {
    let mut cands = vec!["cargo".to_string()];
    let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).ok();
    if let Some(h) = home {
        cands.push(
            Path::new(&h)
                .join(".cargo")
                .join("bin")
                .join(format!("cargo{}", std::env::consts::EXE_SUFFIX))
                .to_string_lossy()
                .to_string(),
        );
    }
    for c in cands {
        let mut cmd = Command::new(&c);
        cmd.arg("--version");
        hide_window(&mut cmd);
        if cmd.output().map_or(false, |o| o.status.success()) {
            return Some(c);
        }
    }
    None
}

// كل ملفات slint / rs / toml تحت مجلد، بمسارات نسبية بفاصل /
fn walk_files(dir: &Path, base: &Path, depth: u32, skip: bool, out: &mut Vec<(PathBuf, String)>) {
    if depth > 8 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if skip && (name == "target" || name == ".git" || name.starts_with("update_")) {
                continue;
            }
            walk_files(&p, base, depth + 1, skip, out);
        } else if is_source_name(&name) {
            let rel = p
                .strip_prefix(base)
                .map(|r| {
                    r.components()
                        .map(|c| c.as_os_str().to_string_lossy().to_string())
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .unwrap_or_else(|_| name.clone());
            out.push((p, rel));
        }
    }
}

fn extract_zip(path: &Path, dest: &Path) -> Result<(), String> {
    let f = fs::File::open(path).map_err(|e| format!("تعذّر فتح الملف المضغوط: {}", e))?;
    let mut ar = zip::ZipArchive::new(f).map_err(|e| format!("ملف zip غير صالح: {}", e))?;
    for i in 0..ar.len() {
        let mut entry = ar.by_index(i).map_err(|e| format!("تعذّر قراءة الملف المضغوط: {}", e))?;
        let Some(rel) = entry.enclosed_name() else { continue };
        if entry.is_dir() || !is_source_name(&rel.to_string_lossy()) {
            continue;
        }
        let out = dest.join(rel);
        if let Some(p) = out.parent() {
            fs::create_dir_all(p).map_err(|e| format!("تعذّر إنشاء مجلد: {}", e))?;
        }
        let mut o = fs::File::create(&out).map_err(|e| format!("تعذّر كتابة ملف: {}", e))?;
        std::io::copy(&mut entry, &mut o).map_err(|e| format!("تعذّر فك الضغط: {}", e))?;
    }
    Ok(())
}

// RAR: بنستعين ببرنامج فك ضغط موجود على الجهاز (7-Zip أو WinRAR أو unrar أو tar)
fn extract_rar(path: &Path, dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| format!("تعذّر إنشاء مجلد: {}", e))?;
    let src = path.to_string_lossy().to_string();
    let dst = dest.to_string_lossy().to_string();
    let dst_sep = format!("{}{}", dst, std::path::MAIN_SEPARATOR);
    let mut attempts: Vec<(String, Vec<String>)> = Vec::new();
    let sevenzip = |exe: &str| (exe.to_string(), vec!["x".into(), "-y".into(), format!("-o{}", dst), src.clone()]);
    attempts.push(sevenzip("7z"));
    attempts.push(sevenzip("7za"));
    attempts.push(sevenzip(r"C:\Program Files\7-Zip\7z.exe"));
    attempts.push(sevenzip(r"C:\Program Files (x86)\7-Zip\7z.exe"));
    let unrar = |exe: &str| (exe.to_string(), vec!["x".into(), "-o+".into(), "-y".into(), src.clone(), dst_sep.clone()]);
    attempts.push(unrar("unrar"));
    attempts.push(unrar(r"C:\Program Files\WinRAR\UnRAR.exe"));
    attempts.push(unrar(r"C:\Program Files (x86)\WinRAR\UnRAR.exe"));
    attempts.push(("tar".to_string(), vec!["-xf".into(), src.clone(), "-C".into(), dst.clone()]));
    for (exe, args) in attempts {
        let mut cmd = Command::new(&exe);
        cmd.args(&args);
        hide_window(&mut cmd);
        if cmd.output().map_or(false, |o| o.status.success()) {
            return Ok(());
        }
    }
    Err("تعذّر فك ضغط ملف RAR. ثبّت 7-Zip أو WinRAR، أو استخدم ملف zip بدلًا منه".into())
}

// يجهّز الملفات المختارة في مجلد مؤقت (فك الضغط لو لزم) ويرجّع ملفات slint/rs/toml بمساراتها
fn stage_files(picked: &[PathBuf], staging: &Path) -> Result<Vec<(PathBuf, String)>, String> {
    let mut all = Vec::new();
    for (i, p) in picked.iter().enumerate() {
        let dir = staging.join(format!("p{}", i));
        fs::create_dir_all(&dir).map_err(|e| format!("تعذّر تجهيز مجلد التحديث: {}", e))?;
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        match ext.as_str() {
            "zip" => extract_zip(p, &dir)?,
            "rar" => extract_rar(p, &dir)?,
            _ => {
                let name = p.file_name().ok_or("اسم ملف غير صحيح")?;
                fs::copy(p, dir.join(name)).map_err(|e| format!("تعذّر نسخ الملف: {}", e))?;
            }
        }
        walk_files(&dir, &dir, 0, false, &mut all);
    }
    if all.is_empty() {
        return Err("لم أجد في الاختيار ملفات slint أو rs أو toml".into());
    }
    Ok(all)
}

// يحدّد مكان كل ملف داخل المشروع (بالاسم، ولو متكرر بالمسار)
fn plan_update(project: &Path, staged: &[(PathBuf, String)]) -> Result<Vec<(PathBuf, String)>, String> {
    let mut pf = Vec::new();
    walk_files(project, project, 0, true, &mut pf);
    let proj: Vec<String> = pf.into_iter().map(|x| x.1).collect();
    let fname = |r: &str| r.rsplit('/').next().unwrap_or(r).to_string();
    let mut out: Vec<(PathBuf, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (abs, rel) in staged {
        let name = fname(rel);
        let cands: Vec<&String> = proj.iter().filter(|p| fname(p) == name).collect();
        let dest: String = if cands.len() == 1 {
            cands[0].clone()
        } else if cands.len() > 1 {
            let m: Vec<&String> = cands
                .iter()
                .copied()
                .filter(|p| {
                    rel == *p || rel.ends_with(&format!("/{}", p)) || p.ends_with(&format!("/{}", rel))
                })
                .collect();
            if m.len() == 1 {
                m[0].clone()
            } else {
                return Err(format!(
                    "الملف «{}» له أكثر من مكان في المشروع، ضعه داخل zip بنفس مساره",
                    name
                ));
            }
        } else {
            match name.as_str() {
                "main.rs" => "src/main.rs".to_string(),
                "Cargo.toml" | "build.rs" => name.clone(),
                n if n.ends_with(".rs") => format!("src/{}", n),
                n if n.ends_with(".slint") => proj
                    .iter()
                    .find(|p| p.ends_with(".slint"))
                    .map(|p| match p.rsplit_once('/') {
                        Some((d, _)) => format!("{}/{}", d, n),
                        None => n.to_string(),
                    })
                    .unwrap_or_else(|| n.to_string()),
                _ => return Err(format!("لا أعرف مكان الملف «{}» في المشروع", name)),
            }
        };
        if !seen.insert(dest.clone()) {
            return Err(format!("الملف «{}» مكرر في الاختيار", dest));
        }
        out.push((abs.clone(), dest));
    }
    Ok(out)
}

fn short_build_error(stderr: &str) -> String {
    let errs: Vec<&str> = stderr.lines().filter(|l| l.starts_with("error")).take(3).collect();
    let lines: Vec<&str> = if errs.is_empty() {
        stderr.lines().filter(|l| !l.trim().is_empty()).rev().take(3).collect::<Vec<_>>().into_iter().rev().collect()
    } else {
        errs
    };
    lines.join(" | ")
}

// ينسخ الملفات (مع نسخة احتياطية)، يبني البرنامج، يستبدل ملف التشغيل. لو فشل أي شيء يرجّع كل حاجة زي ما كانت.
fn run_update(job: &UpdateJob, report: &dyn Fn(f32, &str)) -> Result<PathBuf, String> {
    report(0.0, "جارٍ عمل نسخة احتياطية…");
    let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
    let backup = job.project.join("update_backup").join(&stamp);
    let mut backed: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut created: Vec<PathBuf> = Vec::new();
    for (_, rel) in &job.files {
        let dest = job.project.join(rel);
        if dest.exists() {
            let b = backup.join(rel);
            if let Some(p) = b.parent() {
                fs::create_dir_all(p).map_err(|e| format!("تعذّر عمل نسخة احتياطية: {}", e))?;
            }
            fs::copy(&dest, &b).map_err(|e| format!("تعذّر عمل نسخة احتياطية: {}", e))?;
            backed.push((dest, b));
        } else {
            created.push(dest);
        }
    }
    report(0.04, "جارٍ نسخ الملفات الجديدة…");
    let restore = || {
        for (o, b) in &backed {
            let _ = fs::copy(b, o);
        }
        for c in &created {
            let _ = fs::remove_file(c);
        }
    };
    for (src, rel) in &job.files {
        let dest = job.project.join(rel);
        let r = dest
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|_| fs::copy(src, &dest).map(|_| ()));
        if let Err(e) = r {
            restore();
            return Err(format!("تعذّر نسخ «{}»: {}", rel, e));
        }
    }

    report(0.08, "جارٍ تجهيز البناء…");
    let cur = std::env::current_exe().map_err(|e| format!("تعذّر معرفة مكان البرنامج: {}", e))?;
    let built = job
        .project
        .join("target")
        .join("release")
        .join(format!("accounting{}", std::env::consts::EXE_SUFFIX));
    let same = cur.file_name() == built.file_name()
        && match (
            cur.parent().and_then(|p| fs::canonicalize(p).ok()),
            built.parent().and_then(|p| fs::canonicalize(p).ok()),
        ) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
    let mut old_os = cur.clone().into_os_string();
    old_os.push(".old");
    let old = PathBuf::from(old_os);

    // ويندوز بيسمح بإعادة تسمية ملف التشغيل وهو شغّال، فنزيحه عشان البناء يكتب مكانه
    if same {
        let _ = fs::remove_file(&old);
        if let Err(e) = fs::rename(&cur, &old) {
            restore();
            return Err(format!("تعذّر تجهيز استبدال البرنامج: {}", e));
        }
    }

    // عدد الحزم في Cargo.lock تقريبًا = عدد وحدات البناء (نستخدمه لتقدير نسبة التقدم)
    let total_est = fs::read_to_string(job.project.join("Cargo.lock"))
        .map(|t| t.lines().filter(|l| l.trim() == "[[package]]").count())
        .unwrap_or(0)
        .max(40) as f32;

    report(0.10, "جارٍ بناء البرنامج…");
    let mut cmd = Command::new(&job.cargo);
    cmd.args(["build", "--release", "--message-format=json-render-diagnostics"])
        .current_dir(&job.project)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_window(&mut cmd);
    let mut stderr_text = String::new();
    let failure: Option<String> = match cmd.spawn() {
        Err(e) => Some(e.to_string()),
        Ok(mut child) => {
            // نقرأ الـ stderr في خيط منفصل عشان ما يحصلش تعليق، ونحتفظ بنصه لرسالة الخطأ
            let err_handle = child.stderr.take().map(|mut se| {
                std::thread::spawn(move || {
                    let mut buf = Vec::new();
                    let _ = se.read_to_end(&mut buf);
                    String::from_utf8_lossy(&buf).to_string()
                })
            });
            let mut done = 0f32;
            if let Some(so) = child.stdout.take() {
                for line in BufReader::new(so).lines().map_while(Result::ok) {
                    let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
                    if v["reason"] != "compiler-artifact" {
                        continue;
                    }
                    let is_build_script = v["target"]["kind"]
                        .as_array()
                        .map_or(false, |k| k.iter().any(|x| x == "custom-build"));
                    if is_build_script {
                        continue;
                    }
                    done += 1.0;
                    let name = v["target"]["name"].as_str().unwrap_or("");
                    let frac = (done / total_est).min(0.97);
                    report(0.10 + 0.85 * frac, &format!("جارٍ بناء البرنامج… ({})", name));
                }
            }
            let status = child.wait();
            if let Some(h) = err_handle {
                stderr_text = h.join().unwrap_or_default();
            }
            match status {
                Ok(st) if st.success() => None,
                Ok(_) => Some(short_build_error(&stderr_text)),
                Err(e) => Some(e.to_string()),
            }
        }
    };
    if let Some(msg) = failure {
        if same {
            let _ = fs::remove_file(&cur);
            let _ = fs::rename(&old, &cur);
        }
        restore();
        return Err(format!("فشل بناء التحديث (رجعت الملفات القديمة): {}", msg));
    }

    report(0.96, "جارٍ استبدال البرنامج بالنسخة الجديدة…");
    if !same {
        let _ = fs::remove_file(&old);
        fs::rename(&cur, &old).map_err(|e| format!("تعذّر استبدال البرنامج: {}", e))?;
        if let Err(e) = fs::copy(&built, &cur) {
            let _ = fs::rename(&old, &cur);
            restore();
            return Err(format!("تعذّر نسخ البرنامج الجديد: {}", e));
        }
    }
    report(1.0, "تم التحديث، جارٍ إعادة التشغيل…");
    Ok(cur)
}

fn start_update(w: Weak<MainWindow>, job: UpdateJob) {
    std::thread::spawn(move || {
        let wp = w.clone();
        let last = std::cell::Cell::new((-1i32, String::new()));
        let report = move |p: f32, msg: &str| {
            // نرسل للواجهة فقط لو النسبة (بالواحد %) أو الرسالة اتغيّرت
            let pct = (p * 100.0).round() as i32;
            let prev = last.take();
            if prev.0 == pct && prev.1 == msg {
                last.set(prev);
                return;
            }
            last.set((pct, msg.to_string()));
            let m = SharedString::from(msg);
            let _ = wp.upgrade_in_event_loop(move |ui| {
                ui.set_update_progress(pct as f32 / 100.0);
                ui.set_update_status(m);
            });
        };
        let r = run_update(&job, &report);
        let _ = fs::remove_dir_all(&job.staging);
        let _ = w.upgrade_in_event_loop(move |ui| match r {
            Ok(exe) => {
                if let Ok(mut g) = RESTART_EXE.lock() {
                    *g = Some(exe);
                }
                let _ = slint::quit_event_loop();
            }
            Err(e) => {
                ui.set_updating(false);
                ui.set_settings_error(e.into());
            }
        });
    });
}

impl App {
    fn pick_files(&mut self, title: &str, filter: &str, exts: &[&str]) -> Option<Vec<PathBuf>> {
        let mut d = rfd::FileDialog::new().set_title(title).add_filter(filter, exts);
        if let Some(dir) = &self.settings.import_dir {
            if Path::new(dir).is_dir() {
                d = d.set_directory(dir);
            }
        }
        let files = d.pick_files()?;
        if let Some(parent) = files.first().and_then(|p| p.parent()) {
            self.settings.import_dir = Some(parent.to_string_lossy().to_string());
            self.save_settings();
        }
        Some(files)
    }

    // اختيار الملفات + التجهيز + التأكيد. بيرجّع None لو المستخدم ألغى.
    fn prepare_update(&mut self) -> Result<Option<UpdateJob>, String> {
        let project = find_project_dir()
            .ok_or("لم أجد مجلد مشروع البرنامج (الذي فيه Cargo.toml). شغّل البرنامج من مجلد المشروع")?;
        let cargo = find_cargo()
            .ok_or("لم أجد Rust (cargo) على هذا الجهاز، وهو لازم لإعادة بناء البرنامج")?;
        let Some(picked) = self.pick_files(
            "اختيار ملفات التحديث",
            "ملفات التحديث",
            &["slint", "rs", "toml", "zip", "rar"],
        ) else {
            return Ok(None);
        };
        let staging = std::env::temp_dir().join("accounting_update_staging");
        let _ = fs::remove_dir_all(&staging);
        let planned = stage_files(&picked, &staging).and_then(|s| plan_update(&project, &s));
        let files = match planned {
            Ok(f) => f,
            Err(e) => {
                let _ = fs::remove_dir_all(&staging);
                return Err(e);
            }
        };
        let list: Vec<String> = files.iter().map(|(_, r)| format!("• {}", r)).collect();
        let sure = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Warning)
            .set_title("تحديث البرنامج")
            .set_description(format!(
                "سيتم تحديث الملفات التالية ثم إعادة بناء البرنامج وإعادة تشغيله (قد يستغرق عدة دقائق). تُحفظ نسخة احتياطية من القديم، ولو فشل البناء يرجع كل شيء كما كان.\n\n{}\n\nهل تريد المتابعة؟",
                list.join("\n")
            ))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if sure != rfd::MessageDialogResult::Yes {
            let _ = fs::remove_dir_all(&staging);
            return Ok(None);
        }
        self.persist();
        Ok(Some(UpdateJob { project, cargo, staging, files }))
    }
}

// ====================== تحديث الشاشة ======================

fn refresh(ui: &MainWindow, a: &mut App) {
    // المركز المالي: المطابقة
    let (dues_rows, main_rows) = a.recon_rows();
    if let Some(mo) = sync_rows(ui.get_rec_dues_rows(), dues_rows) {
        ui.set_rec_dues_rows(mo);
    }
    if let Some(mo) = sync_rows(ui.get_rec_main_rows(), main_rows) {
        ui.set_rec_main_rows(mo);
    }
    // كشف الخزينة
    let (stmt_rows, stmt_summary) = a.current_view();
    ui.set_stmt_rows(model(stmt_rows));
    ui.set_stmt_summary(stmt_summary.into());
    ui.set_stmt_info(a.info.clone().into());
    ui.set_bank_label(name_of(&a.db.treasuries, a.bank_treasury()).into());
    ui.set_tf_from_label(a.ep_text(a.tf_from).into());
    ui.set_tf_to_label(a.ep_text(a.tf_to).into());
    if a.add_date_sync {
        ui.set_add_date_text(a.add_date.format("%Y-%m-%d").to_string().into());
        a.add_date_sync = false;
    }
    if a.tf_date_sync {
        ui.set_tf_date_text(a.tf_date.format("%Y-%m-%d").to_string().into());
        a.tf_date_sync = false;
    }
    if a.dlg_clear {
        ui.set_add_amount_text("".into());
        ui.set_add_notes_text("".into());
        ui.set_tf_amount_text("".into());
        ui.set_tf_notes_text("".into());
        ui.set_tf_error("".into());
        a.dlg_clear = false;
    }
    // وضع التعديل في النافذة (حركة محمّلة): الزر يتحول لـ "تحديث" ويظهر "حذف"
    ui.set_add_editing(a.add_cur.is_some());
    ui.set_tf_editing(a.tf_cur.is_some());
    ui.set_dlg_focus(a.dlg_focus);
    if let Some(t) = a.add_amount_set.take() {
        ui.set_add_amount_text(t.into());
    }
    if let Some(t) = a.add_notes_set.take() {
        ui.set_add_notes_text(t.into());
    }
    if let Some(t) = a.tf_amount_set.take() {
        ui.set_tf_amount_text(t.into());
    }
    if let Some(t) = a.tf_notes_set.take() {
        ui.set_tf_notes_text(t.into());
    }
    let (cur_kind, cur_no) = (a.db.invoices[a.cur].kind, a.db.invoices[a.cur].no);
    ui.set_can_undo(a.undo.iter().any(|(k, n, _)| *k == cur_kind && *n == cur_no));
    ui.set_stock_info(a.st_info.clone().into());
    ui.set_settings_info(a.sinfo.clone().into());
    ui.set_reset_names_done(a.reset_names_done);
    ui.set_reset_db_done(a.reset_db_done);
    ui.set_settings_export_dir(a.settings.export_dir.clone().unwrap_or_default().into());
    ui.set_settings_import_dir(a.settings.import_dir.clone().unwrap_or_default().into());
    if let Some(t) = a.want_tab.take() {
        ui.set_tab(t);
    }
    if a.item_dlg_fill {
        if let Some(it) = a.item_dlg_uid.and_then(|u| a.db.items.iter().find(|i| i.id == u)) {
            ui.set_item_dlg_name(it.name.clone().into());
            ui.set_item_dlg_service(it.service);
        }
        ui.set_item_dlg_error("".into());
        a.item_dlg_fill = false;
    }
    // نافذة الحساب والحسابات الفرعية
    if a.acc_dlg_fill {
        if let Some(ac) = a.acc_dlg_uid.and_then(|u| a.db.accounts.iter().find(|x| x.id == u)) {
            ui.set_acc_dlg_name(ac.name.clone().into());
        }
        ui.set_acc_dlg_error("".into());
        a.acc_dlg_fill = false;
    }
    let dlg_subs: Vec<String> = a
        .acc_dlg_uid
        .and_then(|u| a.db.accounts.iter().find(|x| x.id == u))
        .map(|x| x.subs.iter().map(|s| s.name.clone()).collect())
        .unwrap_or_default();
    ui.set_acc_dlg_subs(strs(dlg_subs.into_iter()));
    ui.set_tr_label(
        if a.tr_treasury == Some(ALL_TR) {
            "الكل".to_string()
        } else if a.tr_treasury == Some(OTHER_TR) {
            "أخرى".to_string()
        } else {
            name_of(&a.db.treasuries, a.tr_treasury)
        }
        .into(),
    );
    if a.tr_from_sync {
        ui.set_tr_from_text(a.tr_from.format("%Y-%m-%d").to_string().into());
        a.tr_from_sync = false;
    }
    if a.tr_to_sync {
        ui.set_tr_to_text(a.tr_to.format("%Y-%m-%d").to_string().into());
        a.tr_to_sync = false;
    }

    // الأشخاص + نافذة الشخص
    ui.set_persons_list(strs(a.db.persons.iter().enumerate().map(|(i, p)| format!("{} - {}", i + 1, p.name))));
    ui.set_persons_names(strs(a.db.persons.iter().map(|p| p.name.clone())));
    if a.person_dlg_fill {
        if let Some(p) = a.person_dlg_uid.and_then(|u| a.db.persons.iter().find(|x| x.id == u)) {
            ui.set_person_dlg_name(p.name.clone().into());
            ui.set_person_dlg_supplier(p.supplier);
            ui.set_person_dlg_customer(p.customer);
            ui.set_person_dlg_employee(p.employee);
        }
        ui.set_person_dlg_error("".into());
        a.person_dlg_fill = false;
    }
    // tags الحسابات الفرعية في الفاتورة
    set_inv_tags(ui, a);
    // تقرير حركة المخزن
    let (stock_rows, stock_summary) = a.stock_view();
    ui.set_stock_rows(model(stock_rows));
    ui.set_stock_summary(stock_summary.into());
    if a.st_from_sync {
        ui.set_st_from_text(a.st_from.format("%Y-%m-%d").to_string().into());
        a.st_from_sync = false;
    }
    if a.st_to_sync {
        ui.set_st_to_text(a.st_to.format("%Y-%m-%d").to_string().into());
        a.st_to_sync = false;
    }

    // نافذة الاختيار
    let title: String = match a.picker_kind {
        0 => "اختر الصنف".to_string(),
        1 => "اختر الحساب".to_string(),
        6 => "اختر الحساب الفرعي".to_string(),
        4 | 5 => {
            if a.picker_level == 1 {
                format!("اختر الحساب الفرعي — {}", name_of(&a.db.accounts, a.picker_acc))
            } else if a.picker_kind == 4 {
                "التحويل من: اختر الخزينة أو الحساب".to_string()
            } else {
                "التحويل إلى: اختر الخزينة أو الحساب".to_string()
            }
        }
        _ => "اختر الخزينة".to_string(),
    };
    ui.set_picker_kind(a.picker_kind);
    ui.set_picker_level(a.picker_level);
    ui.set_picker_title(title.into());
    if matches!(a.picker_kind, 4 | 5) {
        // قائمة رئيسية (خزائن + حسابات فيها موردين) وقائمة الموردين داخل الحساب المفتوح
        let (main, subs) = a.tree_lists();
        a.picker_tree = main.iter().map(|(e, _)| *e).collect();
        a.picker_sub_matches = subs.iter().map(|(i, _)| *i).collect();
        a.picker_matches = vec![];
        ui.set_picker_has_subs(model(main.iter().map(|(e, _)| matches!(e, TreeEntry::Acc(_))).collect()));
        ui.set_picker_entries(strs(main.into_iter().map(|(_, s)| s)));
        ui.set_picker_sub_entries(strs(subs.into_iter().map(|(_, s)| s)));
    } else {
        let list = a.picker_list();
        a.picker_matches = list.iter().map(|(i, _)| *i).collect();
        ui.set_picker_has_subs(model(vec![false; list.len()]));
        ui.set_picker_entries(strs(list.into_iter().map(|(_, s)| s)));
        ui.set_picker_sub_entries(strs(std::iter::empty()));
    }

    // الصف المحدد
    let n = a.db.invoices[a.cur].lines.len() as i32;
    if a.selected >= n {
        a.selected = -1;
    }
    ui.set_selected_row(a.selected);

    // ترتيب الفاتورة بين فواتير نفس النوع
    let kind_idxs = a.kind_indices(a.kind);
    let kind_pos = kind_idxs.iter().position(|&i| i == a.cur).map_or(1, |p| p + 1);
    let kind_total = kind_idxs.len();

    // التبويب الأول
    let db = &a.db;
    ui.set_items_names(strs(db.items.iter().map(|n| n.name.clone())));
    ui.set_accounts_names(strs(db.accounts.iter().map(|n| n.name.clone())));
    ui.set_treasuries_names(strs(db.treasuries.iter().map(|n| n.name.clone())));
    ui.set_items_list(numbered(&db.items));
    ui.set_accounts_list(numbered(&db.accounts));
    ui.set_treasuries_list(numbered(&db.treasuries));

    // بيانات الفاتورة
    let inv = &db.invoices[a.cur];
    ui.set_invoice_no(inv.no as i32);
    ui.set_inv_editing(inv.saved); // محفوظة = وضع التعديل، غير محفوظة = وضع الإدخال
    ui.set_position_text(format!("فاتورة {} من {}", kind_pos, kind_total).into());
    ui.set_date_text(inv.date.clone().into());
    ui.set_notes_text(inv.notes.clone().into());
    ui.set_treasury_label(name_of(&db.treasuries, inv.treasury).into());

    ui.set_acc_code_text(code_of(&db.accounts, inv.account).into());
    ui.set_acc_label(account_text(&db.accounts, inv.account, inv.sub).into());
    ui.set_acc_has_subs(
        inv.account
            .and_then(|u| db.accounts.iter().find(|x| x.id == u))
            .map_or(false, |x| !x.subs.is_empty()),
    );

    ui.set_item_code_text(code_of(&db.items, a.sel_item).into());
    ui.set_item_label(name_of(&db.items, a.sel_item).into());

    // الجدول
    let rows: Vec<LineView> = inv
        .lines
        .iter()
        .map(|l| {
            let code = code_of(&db.items, Some(l.item));
            let name = name_of(&db.items, Some(l.item));
            LineView {
                code: code.into(),
                name: name.into(),
                qty: fmt_qty(l.qty).into(),
                price: fmt_money(l.price).into(),
                total: fmt_money(l.qty * l.price).into(),
                stock: if db.items.iter().any(|it| it.id == l.item && it.service) {
                    "بدون كمية".into()
                } else {
                    fmt_qty(a.stock(l.item)).into()
                },
            }
        })
        .collect();
    ui.set_lines(model(rows));
    let total: f64 = inv.lines.iter().map(|l| l.qty * l.price).sum();
    ui.set_total_text(fmt_money(total).into());

    // التقويم
    let sel_date = match a.cal_target {
        1 => Some(a.tr_from),
        2 => Some(a.tr_to),
        3 => Some(a.add_date),
        4 => Some(a.tf_date),
        5 => Some(a.st_from),
        6 => Some(a.st_to),
        _ => parse_date(&inv.date),
    };
    let sel_day = sel_date
        .filter(|d| d.year() == a.cal_year && d.month() == a.cal_month)
        .map_or(0, |d| d.day() as i32);
    let t = Local::now().date_naive();
    let today = if t.year() == a.cal_year && t.month() == a.cal_month { t.day() as i32 } else { 0 };
    ui.set_cal_cells(model(cal_cells(a.cal_year, a.cal_month)));
    ui.set_cal_title(format!("{} {}", MONTHS[(a.cal_month - 1) as usize], a.cal_year).into());
    ui.set_cal_selected(sel_day);
    ui.set_cal_today(today);

    // نافذة التعديل (بتتملأ مرة واحدة عند الفتح)
    if a.edit_fill {
        if let Some(l) = a.edit_row.and_then(|r| inv.lines.get(r)) {
            ui.set_edit_title(format!("تعديل: {}", name_of(&db.items, Some(l.item))).into());
            ui.set_edit_qty_text(fmt_qty(l.qty).into());
            ui.set_edit_price_text(fmt_money(l.price).into());
        }
        ui.set_edit_focus_price(a.edit_focus_price);
        ui.set_edit_error("".into());
        a.edit_fill = false;
    }

    if let Some(p) = a.price_fill.take() {
        ui.set_price_text(p.into());
    }
    if a.clear_inputs {
        ui.set_qty_text("".into());
        ui.set_price_text("".into());
        a.clear_inputs = false;
    }
}

// ينفّذ عملية، يعرض الخطأ لو حصل، (يحفظ لو persist)، ويحدّث الشاشة
fn run_with(
    w: &Weak<MainWindow>,
    a: &Rc<RefCell<App>>,
    persist: bool,
    f: impl FnOnce(&mut App) -> Result<(), String>,
) {
    let Some(ui) = w.upgrade() else { return };
    let mut app = a.borrow_mut();
    let r = f(&mut app);
    match &r {
        Ok(()) => ui.set_status("".into()),
        Err(e) => ui.set_status(e.as_str().into()),
    }
    app.fix_defaults();
    if r.is_ok() && persist {
        app.persist();
    }
    refresh(&ui, &mut app);
}

// عملية داخل نافذة الحساب: بترجّع نجحت ولا لأ، وبتعرض الخطأ داخل النافذة
fn run_dlg(
    w: &Weak<MainWindow>,
    a: &Rc<RefCell<App>>,
    f: impl FnOnce(&mut App) -> Result<(), String>,
) -> bool {
    let Some(ui) = w.upgrade() else { return false };
    let mut app = a.borrow_mut();
    let r = f(&mut app);
    match &r {
        Ok(()) => {
            ui.set_acc_dlg_error("".into());
            app.persist();
        }
        Err(e) => ui.set_acc_dlg_error(e.as_str().into()),
    }
    app.fix_defaults();
    refresh(&ui, &mut app);
    r.is_ok()
}

// عملية داخل نافذة الشخص: الخطأ بيظهر جوّاها
fn run_pdlg(
    w: &Weak<MainWindow>,
    a: &Rc<RefCell<App>>,
    f: impl FnOnce(&mut App) -> Result<(), String>,
) -> bool {
    let Some(ui) = w.upgrade() else { return false };
    let mut app = a.borrow_mut();
    let r = f(&mut app);
    match &r {
        Ok(()) => {
            ui.set_person_dlg_error("".into());
            app.persist();
        }
        Err(e) => ui.set_person_dlg_error(e.as_str().into()),
    }
    refresh(&ui, &mut app);
    r.is_ok()
}

// عمليات نافذة الإعدادات (تصدير/استيراد): الخطأ بيظهر جوّاها
fn run_settings(
    w: &Weak<MainWindow>,
    a: &Rc<RefCell<App>>,
    persist: bool,
    f: impl FnOnce(&mut App) -> Result<(), String>,
) {
    let Some(ui) = w.upgrade() else { return };
    let mut app = a.borrow_mut();
    app.sinfo.clear();
    let r = f(&mut app);
    match &r {
        Ok(()) => {
            ui.set_settings_error("".into());
            if persist {
                app.persist();
            }
        }
        Err(e) => ui.set_settings_error(e.as_str().into()),
    }
    app.fix_defaults();
    refresh(&ui, &mut app);
}

// نفس run_dlg بس لرسائل نافذة الإضافة/التحويل (tf-error)
fn run_tf(
    w: &Weak<MainWindow>,
    a: &Rc<RefCell<App>>,
    persist: bool,
    f: impl FnOnce(&mut App) -> Result<(), String>,
) -> bool {
    let Some(ui) = w.upgrade() else { return false };
    let mut app = a.borrow_mut();
    let r = f(&mut app);
    match &r {
        Ok(()) => {
            ui.set_tf_error("".into());
            if persist {
                app.persist();
            }
        }
        Err(e) => ui.set_tf_error(e.as_str().into()),
    }
    refresh(&ui, &mut app);
    r.is_ok()
}

// عملية بتغيّر البيانات (بتحفظ في الملف)
macro_rules! hook {
    ($ui:ident, $app:ident, $on:ident, |$ap:ident $(, $arg:ident)*| $body:expr) => {{
        let (w, a) = ($ui.as_weak(), $app.clone());
        $ui.$on(move |$($arg),*| run_with(&w, &a, true, |$ap| $body));
    }};
}

// عملية للعرض والتنقل فقط (من غير حفظ)
macro_rules! hook_view {
    ($ui:ident, $app:ident, $on:ident, |$ap:ident $(, $arg:ident)*| $body:expr) => {{
        let (w, a) = ($ui.as_weak(), $app.clone());
        $ui.$on(move |$($arg),*| run_with(&w, &a, false, |$ap| $body));
    }};
}

fn main() -> Result<(), slint::PlatformError> {
    // امسح بقايا النسخة القديمة من تحديث سابق
    if let Ok(exe) = std::env::current_exe() {
        let mut o = exe.into_os_string();
        o.push(".old");
        let _ = fs::remove_file(PathBuf::from(o));
    }
    let ui = MainWindow::new()?;
    let app = Rc::new(RefCell::new(App::new()));

    ui.on_format_number(|t| fmt_input(&t).into());
    ui.on_format_signed(|t| fmt_signed_input(&t).into());
    ui.on_sanitize(|t, mode| match mode {
        1 => digits_only(&t).into(),
        2 => date_chars(&t).into(),
        _ => fmt_input(&t).into(),
    });
    {
        let a = app.clone();
        ui.on_price_typed(move || a.borrow_mut().price_auto = false);
    }

    // ---- التبويب الأول ----
    hook!(ui, app, on_add_item, |ap, t| add_named(&mut ap.db.items, &t, &mut ap.db.next_item_id));
    hook!(ui, app, on_add_account, |ap, t| add_named(&mut ap.db.accounts, &t, &mut ap.db.next_account_id));
    hook!(ui, app, on_add_treasury, |ap, t| add_named(&mut ap.db.treasuries, &t, &mut ap.db.next_treasury_id));
    hook!(ui, app, on_rename_in_list, |ap, k, i, t| ap.rename_in_list(k, i, &t));
    hook!(ui, app, on_reorder_list, |ap, k, f, t| ap.reorder_list(k, f, t));
    hook!(ui, app, on_delete_from_list, |ap, k, i| ap.delete_from_list(k, i));

    // ---- المركز المالي (المطابقة) ----
    hook!(ui, app, on_rec_toggle, |ap, i| ap.recon_toggle(i));
    hook!(ui, app, on_rec_name, |ap, g, i, t| ap.recon_set_name(g, i, &t));
    hook!(ui, app, on_rec_amount, |ap, g, i, t| ap.recon_set_amount(g, i, &t));
    hook!(ui, app, on_rec_add, |ap, g| ap.recon_add(g));
    hook!(ui, app, on_rec_remove, |ap, g, i| ap.recon_remove(g, i));

    // ---- الفاتورة ----
    hook!(ui, app, on_add_line, |ap, q, p| ap.add_line(&q, &p));
    hook!(ui, app, on_undo, |ap| ap.undo_last());
    hook!(ui, app, on_delete_line, |ap| ap.delete_line());
    hook!(ui, app, on_delete_invoice, |ap| ap.delete_invoice());
    hook!(ui, app, on_save_invoice, |ap| ap.save_invoice());
    hook_view!(ui, app, on_select_row, |ap, row| ap.select_row(row));
    hook_view!(ui, app, on_go, |ap, k| ap.go(k));

    // ---- التقويم ----
    hook_view!(ui, app, on_open_calendar, |ap, tg, tx| ap.open_calendar(tg, &tx));
    // ---- الإعدادات ----
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_export_names(move || run_settings(&w, &a, false, |ap| ap.export_names()));
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_export_db(move || run_settings(&w, &a, false, |ap| ap.export_db()));
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_open_reset(move || run_settings(&w, &a, false, |ap| ap.open_reset()));
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_reset_app(move || {
            run_settings(&w, &a, true, |ap| ap.reset_all());
            if let Some(ui) = w.upgrade() {
                if ui.get_settings_error().is_empty() && !ui.get_reset_names_done() && !ui.get_reset_db_done() {
                    ui.set_reset_open(false);
                    ui.set_settings_open(false);
                }
            }
        });
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_import_names(move || run_settings(&w, &a, true, |ap| ap.import_names()));
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_import_db(move || run_settings(&w, &a, true, |ap| ap.import_db()));
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_update_app(move || {
            let Some(ui) = w.upgrade() else { return };
            let job = {
                let mut app = a.borrow_mut();
                app.sinfo.clear();
                app.prepare_update()
            };
            match job {
                Ok(None) => {}
                Ok(Some(job)) => {
                    ui.set_settings_error("".into());
                    ui.set_update_progress(0.0);
                    ui.set_update_status("جارٍ التجهيز…".into());
                    ui.set_updating(true);
                    start_update(ui.as_weak(), job);
                }
                Err(e) => ui.set_settings_error(e.into()),
            }
        });
    }
    hook_view!(ui, app, on_open_transfer, |ap| ap.open_transfer());
    hook_view!(ui, app, on_open_tx, |ap, n, c| ap.open_tx(n, c));
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_add_nav(move |dir, d| {
            run_tf(&w, &a, false, |ap| ap.nav_tx(0, dir, &d));
        });
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_tf_nav(move |dir, d| {
            run_tf(&w, &a, false, |ap| ap.nav_tx(1, dir, &d));
        });
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_delete_add_tx(move || run_tf(&w, &a, true, |ap| ap.delete_tx(0)));
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_delete_tf_tx(move || run_tf(&w, &a, true, |ap| ap.delete_tx(1)));
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_submit_add(move |d, amt, n| {
            let Some(ui) = w.upgrade() else { return false };
            let mut app = a.borrow_mut();
            let r = app.submit_add(&d, &amt, &n);
            match &r {
                Ok(()) => {
                    ui.set_tf_error("".into());
                    app.persist();
                }
                Err(e) => ui.set_tf_error(e.as_str().into()),
            }
            refresh(&ui, &mut app);
            r.is_ok()
        });
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_submit_transfer(move |d, amt, n| {
            let Some(ui) = w.upgrade() else { return false };
            let mut app = a.borrow_mut();
            let r = app.submit_transfer(&d, &amt, &n);
            match &r {
                Ok(()) => {
                    ui.set_tf_error("".into());
                    app.persist();
                }
                Err(e) => ui.set_tf_error(e.as_str().into()),
            }
            refresh(&ui, &mut app);
            r.is_ok()
        });
    }
    // ---- نافذة الحساب والحسابات الفرعية ----
    hook_view!(ui, app, on_open_account_dialog, |ap, i| ap.open_account_dialog(i));
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_save_account(move |n| run_dlg(&w, &a, |ap| ap.save_account(&n)));
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_delete_account_dlg(move || run_dlg(&w, &a, |ap| ap.delete_account_dialog()));
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_add_sub(move |n| run_dlg(&w, &a, |ap| ap.add_sub(&n)));
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_rename_sub(move |i, n| {
            run_dlg(&w, &a, |ap| ap.rename_sub(i, &n));
        });
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_reorder_sub(move |f, t| {
            run_dlg(&w, &a, |ap| ap.reorder_sub(f, t));
        });
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_delete_sub(move |i| {
            run_dlg(&w, &a, |ap| ap.delete_sub(i));
        });
    }
    // ---- الأشخاص ----
    hook!(ui, app, on_add_person, |ap, t| add_person(&mut ap.db.persons, &t));
    hook_view!(ui, app, on_open_person_dialog, |ap, i| ap.open_person_dialog(i));
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_save_person(move |n, s, c, e| run_pdlg(&w, &a, |ap| ap.save_person(&n, s, c, e)));
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_delete_person_dlg(move || run_pdlg(&w, &a, |ap| ap.delete_person_dialog()));
    }
    hook!(ui, app, on_inv_tag_click, |ap, i| ap.toggle_sub(i));
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_inv_tags_width(move |width| {
            let Some(ui) = w.upgrade() else { return };
            let Ok(mut app) = a.try_borrow_mut() else { return };
            if (app.inv_w - width).abs() < 1.0 {
                return;
            }
            app.inv_w = width;
            set_inv_tags(&ui, &app);
        });
    }
    hook_view!(ui, app, on_switch_kind, |ap, k| ap.switch_kind(k));
    hook_view!(ui, app, on_export_stock, |ap| ap.export_stock());
    hook_view!(ui, app, on_open_item_dialog, |ap, i| ap.open_item_dialog(i));
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_save_item(move |n, s| {
            let Some(ui) = w.upgrade() else { return false };
            let mut app = a.borrow_mut();
            let r = app.save_item(&n, s);
            match &r {
                Ok(()) => {
                    ui.set_item_dlg_error("".into());
                    app.persist();
                }
                Err(e) => ui.set_item_dlg_error(e.as_str().into()),
            }
            refresh(&ui, &mut app);
            r.is_ok()
        });
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_delete_item_dlg(move || {
            let Some(ui) = w.upgrade() else { return false };
            let mut app = a.borrow_mut();
            let r = app.delete_item_dialog();
            match &r {
                Ok(()) => {
                    ui.set_item_dlg_error("".into());
                    app.persist();
                }
                Err(e) => ui.set_item_dlg_error(e.as_str().into()),
            }
            refresh(&ui, &mut app);
            r.is_ok()
        });
    }
    hook_view!(ui, app, on_show_stock, |ap, f, t| ap.show_stock(&f, &t));
    hook_view!(ui, app, on_open_stock_item, |ap, u| ap.open_stock_item(u));
    hook_view!(ui, app, on_goto_invoice, |ap, i| ap.goto_invoice(i));
    hook_view!(ui, app, on_export_statement, |ap| ap.export_statement());
    hook_view!(ui, app, on_show_statement, |ap, f, t| ap.show_statement(&f, &t));
    hook_view!(ui, app, on_cal_nav, |ap, d| ap.cal_nav(d));
    hook!(ui, app, on_pick_date, |ap, d| ap.pick_date(d));
    hook!(ui, app, on_pick_today, |ap| ap.pick_today());

    // ---- نافذة الاختيار ----
    hook_view!(ui, app, on_open_picker, |ap, k| ap.open_picker(k));
    hook_view!(ui, app, on_picker_search, |ap, q| ap.picker_search(&q));
    hook!(ui, app, on_picker_choose, |ap, i| ap.picker_choose(i));
    hook!(ui, app, on_picker_choose_sub, |ap, i| ap.picker_choose_sub(i));
    hook_view!(ui, app, on_picker_enter, |ap, i| ap.picker_enter(i));
    hook_view!(ui, app, on_picker_back, |ap| ap.picker_back());

    // ---- نافذة تعديل الكمية والسعر ----
    hook_view!(ui, app, on_open_edit, |ap, row, price| ap.open_edit(row, price));
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_apply_edit(move |q, p| {
            let Some(ui) = w.upgrade() else { return false };
            let mut app = a.borrow_mut();
            let r = app.apply_edit(&q, &p);
            match &r {
                Ok(()) => {
                    ui.set_edit_error("".into());
                    app.persist();
                }
                Err(e) => ui.set_edit_error(e.as_str().into()),
            }
            refresh(&ui, &mut app);
            r.is_ok()
        });
    }

    // ---- أثناء الكتابة (من غير تحديث كامل عشان ما نمسحش اللي بيتكتب) ----
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_date_edited(move |t| {
            let Some(ui) = w.upgrade() else { return };
            if let Some(d) = parse_date(&t) {
                let mut app = a.borrow_mut();
                app.set_date(d);
                app.persist();
                ui.set_status("".into());
            } else {
                ui.set_status("التاريخ لازم يكون بالشكل 2026-11-11 (أو اختره من التقويم)".into());
            }
        });
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_item_code_edited(move |t| {
            let Some(ui) = w.upgrade() else { return };
            let mut app = a.borrow_mut();
            let found = find_by_code(&app.db.items, &t);
            app.sel_item = found;
            if let Some(txt) = app.auto_price_update() {
                ui.set_price_text(txt.into());
            }
            let label = match found {
                Some(_) => name_of(&app.db.items, found),
                None if t.trim().is_empty() => String::new(),
                None => "غير موجود".to_string(),
            };
            ui.set_item_label(label.into());
        });
    }
    {
        let (w, a) = (ui.as_weak(), app.clone());
        ui.on_acc_code_edited(move |t| {
            let Some(ui) = w.upgrade() else { return };
            let mut app = a.borrow_mut();
            let found = find_by_code(&app.db.accounts, &t);
            {
                let inv = app.inv();
                if inv.account != found {
                    inv.sub = None;
                }
                inv.account = found;
            }
            let has_subs = found
                .and_then(|u| app.db.accounts.iter().find(|x| x.id == u))
                .map_or(false, |x| !x.subs.is_empty());
            ui.set_acc_has_subs(has_subs);
            let label = match found {
                Some(_) => name_of(&app.db.accounts, found),
                None if t.trim().is_empty() => String::new(),
                None => "غير موجود".to_string(),
            };
            ui.set_acc_label(label.into());
            set_inv_tags(&ui, &app);
        });
    }
    {
        let a = app.clone();
        ui.on_notes_edited(move |t| {
            let mut app = a.borrow_mut();
            app.inv().notes = t.to_string();
            app.persist();
        });
    }

    // أول عرض
    {
        let mut a = app.borrow_mut();
        a.fix_defaults();
        refresh(&ui, &mut a);
    }
    let result = ui.run();
    // لو التحديث نجح: اقفل القاعدة وشغّل النسخة الجديدة
    drop(ui);
    drop(app);
    let exe = RESTART_EXE.lock().ok().and_then(|mut g| g.take());
    if let Some(exe) = exe {
        let _ = Command::new(exe).spawn();
    }
    result
}
