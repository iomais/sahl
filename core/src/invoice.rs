// منطق الفواتير: المخزون، الأسعار، الفاتورة الحالية، الحفظ.
// مشترك بين الواجهتين (Slint القديمة و Tauri الجديدة). مفيش أي حاجة للواجهة هنا.

use std::collections::HashMap;

use serde::Serialize;

use crate::model::*;
use crate::text::{fmt_qty, parse_date, parse_num};

// ====================== قواعد المخزون ======================

// رصيد الصنف = كل المشتريات - كل المبيعات
pub fn stock(db: &Db, item: u32) -> f64 {
    db.invoices
        .iter()
        .flat_map(|i| i.lines.iter().map(move |l| (i.kind, l)))
        .filter(|(_, l)| l.item == item)
        .map(|(k, l)| if k == 1 { -l.qty } else { l.qty })
        .sum()
}

// المتاح للبيع = مشتريات محفوظة - كل المبيعات (المحفوظة والمسودات)
pub fn available_for_sale(db: &Db, item: u32) -> f64 {
    db.invoices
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
pub fn check_sale_stock(db: &Db, item: u32, qty: f64, already: f64) -> Result<(), String> {
    let Some(it) = db.items.iter().find(|i| i.id == item) else {
        return Err("الصنف غير موجود".into());
    };
    if it.service {
        return Ok(());
    }
    let avail = available_for_sale(db, item) + already;
    if qty > avail + 1e-9 {
        return Err(format!(
            "لا يمكن بيع هذه الكمية من «{}»، المتاح في المخزن: {}",
            it.name,
            fmt_qty(avail.max(0.0))
        ));
    }
    Ok(())
}

// لا يجوز تقليل مشتريات محفوظة لو ده هيخلّي رصيد الصنف سالب
pub fn check_purchase_reduction(db: &Db, item: u32, reduce: f64) -> Result<(), String> {
    let Some(it) = db.items.iter().find(|i| i.id == item) else {
        return Ok(());
    };
    if it.service || reduce <= 1e-9 {
        return Ok(());
    }
    let avail = available_for_sale(db, item);
    if reduce > avail + 1e-9 {
        return Err(format!(
            "لا يمكن تنفيذ ذلك: سيصبح رصيد «{}» سالبًا (المتاح في المخزن: {})",
            it.name,
            fmt_qty(avail.max(0.0))
        ));
    }
    Ok(())
}

// آخر سعر شراء للصنف: المحفوظ، وإلا من أحدث فاتورة شراء
pub fn remember_price(db: &mut Db, item: u32, price: f64) {
    if let Some(it) = db.items.iter_mut().find(|i| i.id == item) {
        // الأصناف الخدمية (بدون كمية) مبنحفظش لها سعر
        if !it.service {
            it.last_price = Some(price);
        }
    }
}

pub fn last_purchase_price(db: &Db, uid: u32) -> Option<f64> {
    let it = db.items.iter().find(|i| i.id == uid)?;
    if it.service {
        return None;
    }
    if it.last_price.is_some() {
        return it.last_price;
    }
    db.invoices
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

// كود الصنف المعروض = ترتيبه في القائمة + 1
pub fn item_code(db: &Db, item: u32) -> usize {
    db.items
        .iter()
        .position(|i| i.id == item)
        .map(|p| p + 1)
        .unwrap_or(0)
}

// ====================== الفواتير ======================

pub fn kind_indices(db: &Db, kind: u8) -> Vec<usize> {
    db.invoices
        .iter()
        .enumerate()
        .filter(|(_, i)| i.kind == kind)
        .map(|(p, _)| p)
        .collect()
}

pub fn last_of_kind(db: &Db, kind: u8) -> usize {
    kind_indices(db, kind).last().copied().unwrap_or(0)
}

pub fn next_no(db: &Db, kind: u8) -> u32 {
    db.invoices
        .iter()
        .filter(|i| i.kind == kind)
        .map(|i| i.no)
        .max()
        .unwrap_or(0)
        + 1
}

// الحساب الافتراضي في الفواتير (لو لسه موجود)
pub fn default_account(db: &Db) -> Option<u32> {
    db.main_account
        .filter(|u| db.accounts.iter().any(|a| a.id == *u))
}

pub fn default_treasury(db: &Db) -> Option<u32> {
    db.treasuries
        .iter()
        .find(|t| t.name.trim() == DEFAULT_TREASURY)
        .map(|t| t.id)
}

// فاتورة جديدة فاضية (مسودة) بنفس تاريخ الجلسة
pub fn push_draft(db: &mut Db, kind: u8, date: &str) {
    db.invoices.push(Invoice {
        kind,
        no: next_no(db, kind),
        date: date.to_string(),
        account: default_account(db),
        sub: None,
        treasury: default_treasury(db),
        notes: String::new(),
        lines: vec![],
        saved: false,
    });
}

pub fn ensure_draft(db: &mut Db, kind: u8, date: &str) {
    if !db.invoices.iter().any(|i| i.kind == kind && !i.saved) {
        push_draft(db, kind, date);
    }
}

// لو "درج النقدية" اتضافت بعد ما الفاتورة اتفتحت
pub fn fix_defaults(db: &mut Db, cur: usize) {
    if cur >= db.invoices.len() {
        return;
    }
    let d = default_treasury(db);
    let da = default_account(db);
    let inv = &mut db.invoices[cur];
    if !inv.saved && inv.treasury.is_none() {
        inv.treasury = d;
    }
    // الفاتورة الجديدة الفاضية بتاخد حساب "الرئيس" إلا لو اتغيّر
    if !inv.saved && inv.account.is_none() && inv.lines.is_empty() {
        inv.account = da;
    }
}

// هل يجوز حذف الفاتورة الحالية؟ (مشتريات محفوظة بترجع بضاعة لمخزون عليه مبيعات)
pub fn invoice_removal_checks(db: &Db, cur: usize) -> Result<(), String> {
    let Some(inv) = db.invoices.get(cur) else {
        return Err("الفاتورة غير موجودة".into());
    };
    if inv.kind == 0 && inv.saved {
        let mut per: HashMap<u32, f64> = HashMap::new();
        for l in &inv.lines {
            *per.entry(l.item).or_insert(0.0) += l.qty;
        }
        for (item, q) in per {
            check_purchase_reduction(db, item, q)?;
        }
    }
    Ok(())
}

// التحقق قبل الحفظ
pub fn save_checks(db: &Db, cur: usize) -> Result<(), String> {
    let Some(inv) = db.invoices.get(cur) else {
        return Err("الفاتورة غير موجودة".into());
    };
    if inv.lines.is_empty() {
        return Err("الفاتورة فاضية".into());
    }
    if inv.account.is_none() {
        return Err("اختر الحساب".into());
    }
    if inv.treasury.is_none() {
        return Err("اختر الخزينة".into());
    }
    Ok(())
}

// ====================== أشكال البيانات للواجهة ======================

#[derive(Serialize, Clone)]
pub struct LineView {
    pub row: usize,
    pub item: u32,
    pub code: usize,
    pub name: String,
    pub service: bool,
    pub qty: f64,
    pub price: f64,
    pub total: f64,
    pub stock: f64,
    pub qty_text: String,
    pub price_text: String,
    pub total_text: String,
}

#[derive(Serialize, Clone)]
pub struct InvoiceView {
    pub kind: u8,
    pub no: u32,
    pub date: String,
    pub account: Option<u32>,
    pub sub: Option<u32>,
    pub treasury: Option<u32>,
    pub notes: String,
    pub saved: bool,
    pub lines: Vec<LineView>,
    pub total: f64,
    pub total_text: String,
    pub count: usize,
    pub pos: usize,
    pub can_undo: bool,
    pub can_delete: bool,
}

// ====================== جلسة الفاتورة ======================

pub struct InvSession {
    pub cur: usize,
    pub kind: u8,
    pub session_date: String,
    undo: Vec<(u8, u32, Vec<Line>)>,
}

impl InvSession {
    pub fn open(db: &mut Db, date: &str) -> Self {
        ensure_draft(db, 0, date);
        ensure_draft(db, 1, date);
        let kind = 0u8;
        let cur = last_of_kind(db, kind);
        fix_defaults(db, cur);
        InvSession {
            cur,
            kind,
            session_date: date.to_string(),
            undo: Vec::new(),
        }
    }

    fn snapshot(&mut self, db: &Db) {
        let Some(inv) = db.invoices.get(self.cur) else {
            return;
        };
        self.undo.push((inv.kind, inv.no, inv.lines.clone()));
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
    }

    pub fn view(&self, db: &Db) -> InvoiceView {
        let Some(inv) = db.invoices.get(self.cur) else {
            return InvoiceView {
                kind: self.kind,
                no: 0,
                date: self.session_date.clone(),
                account: None,
                sub: None,
                treasury: None,
                notes: String::new(),
                saved: false,
                lines: vec![],
                total: 0.0,
                total_text: String::new(),
                count: 0,
                pos: 0,
                can_undo: false,
                can_delete: false,
            };
        };
        let lines: Vec<LineView> = inv
            .lines
            .iter()
            .enumerate()
            .map(|(row, l)| {
                let it = db.items.iter().find(|i| i.id == l.item);
                let total = l.qty * l.price;
                LineView {
                    row,
                    item: l.item,
                    code: item_code(db, l.item),
                    name: it.map(|i| i.name.clone()).unwrap_or_else(|| "—".into()),
                    service: it.map(|i| i.service).unwrap_or(false),
                    qty: l.qty,
                    price: l.price,
                    total,
                    stock: stock(db, l.item),
                    qty_text: fmt_qty(l.qty),
                    price_text: crate::text::fmt_money(l.price),
                    total_text: crate::text::fmt_money(total),
                }
            })
            .collect();
        let total: f64 = lines.iter().map(|l| l.total).sum();
        let idxs = kind_indices(db, inv.kind);
        let pos = idxs.iter().position(|&i| i == self.cur).map(|p| p + 1).unwrap_or(0);
        InvoiceView {
            kind: inv.kind,
            no: inv.no,
            date: inv.date.clone(),
            account: inv.account,
            sub: inv.sub,
            treasury: inv.treasury,
            notes: inv.notes.clone(),
            saved: inv.saved,
            lines,
            total,
            total_text: crate::text::fmt_money(total),
            count: idxs.len(),
            pos,
            can_undo: self.undo.iter().any(|(k, n, _)| *k == inv.kind && *n == inv.no),
            can_delete: !inv.saved || inv.kind == 1 || !inv.lines.is_empty(),
        }
    }

    // ---- الترويسة ----
    pub fn set_header(
        &mut self,
        db: &mut Db,
        date: Option<String>,
        account: Option<Option<u32>>,
        sub: Option<Option<u32>>,
        treasury: Option<Option<u32>>,
        notes: Option<String>,
    ) -> Result<(), String> {
        if let Some(d) = date {
            let nd = parse_date(&d).ok_or("التاريخ لازم يكون بالشكل 2026-11-11")?;
            if let Some(inv) = db.invoices.get_mut(self.cur) {
                inv.date = nd.format("%Y-%m-%d").to_string();
            }
        }
        if let Some(a) = account {
            if let Some(acc) = a {
                if !db.accounts.iter().any(|x| x.id == acc) {
                    return Err("الحساب غير موجود".into());
                }
            }
            if let Some(inv) = db.invoices.get_mut(self.cur) {
                inv.account = a;
                inv.sub = None;
            }
        }
        if let Some(s) = sub {
            let acc = db.invoices.get(self.cur).and_then(|i| i.account);
            if let (Some(acc), Some(sid)) = (acc, s) {
                let ok = db
                    .accounts
                    .iter()
                    .find(|x| x.id == acc)
                    .map(|x| x.subs.iter().any(|y| y.id == sid))
                    .unwrap_or(false);
                if !ok {
                    return Err("الحساب الفرعي غير موجود".into());
                }
            }
            if let Some(inv) = db.invoices.get_mut(self.cur) {
                inv.sub = s;
            }
        }
        if let Some(t) = treasury {
            if let Some(tid) = t {
                if !db.treasuries.iter().any(|x| x.id == tid) {
                    return Err("الخزينة غير موجودة".into());
                }
            }
            if let Some(inv) = db.invoices.get_mut(self.cur) {
                inv.treasury = t;
            }
        }
        if let Some(n) = notes {
            if let Some(inv) = db.invoices.get_mut(self.cur) {
                inv.notes = n;
            }
        }
        Ok(())
    }

    // ---- الأصناف ----
    pub fn add_line(&mut self, db: &mut Db, item: u32, qty: &str, price: &str) -> Result<(), String> {
        if !db.items.iter().any(|i| i.id == item) {
            return Err("اختر الصنف أولاً (بالرقم أو من القائمة)".into());
        }
        let qty = parse_num(qty).filter(|q| *q > 0.0).ok_or("الكمية غير صحيحة")?;
        let price = parse_num(price).filter(|p| *p >= 0.0).ok_or("السعر غير صحيح")?;
        let Some(inv) = db.invoices.get(self.cur) else {
            return Err("الفاتورة غير موجودة".into());
        };
        let kind = inv.kind;
        if kind == 1 {
            check_sale_stock(db, item, qty, 0.0)?;
        }
        self.snapshot(db);
        if let Some(inv) = db.invoices.get_mut(self.cur) {
            inv.lines.push(Line { item, qty, price });
        }
        if kind == 0 {
            remember_price(db, item, price);
        }
        Ok(())
    }

    pub fn apply_edit(&mut self, db: &mut Db, row: usize, qty: &str, price: &str) -> Result<(), String> {
        let q = parse_num(qty).filter(|q| *q > 0.0).ok_or("الكمية غير صحيحة")?;
        let p = parse_num(price).filter(|p| *p >= 0.0).ok_or("السعر غير صحيح")?;
        let Some(inv) = db.invoices.get(self.cur) else {
            return Err("الفاتورة غير موجودة".into());
        };
        if row >= inv.lines.len() {
            return Err("الصنف غير موجود".into());
        }
        let (old_item, old_qty, kind, saved) = (inv.lines[row].item, inv.lines[row].qty, inv.kind, inv.saved);
        if kind == 1 {
            check_sale_stock(db, old_item, q, old_qty)?;
        }
        if kind == 0 && saved && old_qty > q {
            check_purchase_reduction(db, old_item, old_qty - q)?;
        }
        self.snapshot(db);
        if let Some(inv) = db.invoices.get_mut(self.cur) {
            if let Some(line) = inv.lines.get_mut(row) {
                line.qty = q;
                line.price = p;
            }
        }
        if kind == 0 {
            remember_price(db, old_item, p);
        }
        Ok(())
    }

    pub fn delete_line(&mut self, db: &mut Db, row: usize) -> Result<(), String> {
        let Some(inv) = db.invoices.get(self.cur) else {
            return Err("الفاتورة غير موجودة".into());
        };
        if row >= inv.lines.len() {
            return Err("اختر صنفًا من الجدول أولاً".into());
        }
        if inv.kind == 0 && inv.saved {
            let l = &inv.lines[row];
            check_purchase_reduction(db, l.item, l.qty)?;
        }
        self.snapshot(db);
        if let Some(inv) = db.invoices.get_mut(self.cur) {
            inv.lines.remove(row);
        }
        Ok(())
    }

    // ---- التراجع ----
    pub fn undo(&mut self, db: &mut Db) -> Result<(), String> {
        let Some(inv) = db.invoices.get(self.cur) else {
            return Err("الفاتورة غير موجودة".into());
        };
        let (kind, no) = (inv.kind, inv.no);
        let pos = self
            .undo
            .iter()
            .rposition(|(k, n, _)| *k == kind && *n == no)
            .ok_or("لا توجد خطوة للتراجع عنها")?;
        if kind == 0 && inv.saved {
            let mut diff: HashMap<u32, f64> = HashMap::new();
            for l in &inv.lines {
                *diff.entry(l.item).or_insert(0.0) += l.qty;
            }
            for l in &self.undo[pos].2 {
                *diff.entry(l.item).or_insert(0.0) -= l.qty;
            }
            for (item, d) in diff {
                check_purchase_reduction(db, item, d)?;
            }
        }
        let (_, _, lines) = self.undo.remove(pos);
        if let Some(inv) = db.invoices.get_mut(self.cur) {
            inv.lines = lines;
        }
        Ok(())
    }

    // ---- الحفظ والحذف ----
    pub fn save(&mut self, db: &mut Db) -> Result<(), String> {
        save_checks(db, self.cur)?;
        let kind = db.invoices[self.cur].kind;
        db.invoices[self.cur].saved = true;
        ensure_draft(db, kind, &self.session_date);
        self.cur = last_of_kind(db, kind);
        Ok(())
    }

    pub fn delete_invoice(&mut self, db: &mut Db) -> Result<(), String> {
        invoice_removal_checks(db, self.cur)?;
        let kind = db.invoices[self.cur].kind;
        let no = db.invoices[self.cur].no;
        self.undo.retain(|(k, n, _)| !(*k == kind && *n == no));
        db.invoices.remove(self.cur);
        ensure_draft(db, kind, &self.session_date);
        self.cur = kind_indices(db, kind)
            .into_iter()
            .rev()
            .find(|&i| !db.invoices[i].saved)
            .unwrap_or_else(|| last_of_kind(db, kind));
        Ok(())
    }

    // ---- التنقل ----
    pub fn go(&mut self, db: &Db, dir: i32) {
        let idxs = kind_indices(db, self.kind);
        if idxs.is_empty() {
            return;
        }
        let pos = idxs.iter().position(|&i| i == self.cur).unwrap_or(0);
        let last = idxs.len() - 1;
        let np = match dir {
            0 => 0,
            1 => pos.saturating_sub(1),
            2 => (pos + 1).min(last),
            _ => last,
        };
        self.cur = idxs[np];
    }

    pub fn switch_kind(&mut self, db: &mut Db, kind: u8) {
        let kind = if kind == 1 { 1u8 } else { 0u8 };
        self.kind = kind;
        ensure_draft(db, kind, &self.session_date);
        self.cur = last_of_kind(db, kind);
        fix_defaults(db, self.cur);
    }
}
