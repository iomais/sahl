// المركز المالي: مطابقة أرصدة الحسابات الفرعية والبنوك والنقدية مع البرنامج.
// مشترك بين الواجهتين؛ مفيش أي حاجة للواجهة هنا.

use serde::Serialize;

use crate::lists::account_text;
use crate::model::*;
use crate::text::{fmt_money, parse_num};

pub fn recon_subs(db: &Db) -> Vec<(u32, u32)> {
    db.accounts
        .iter()
        .flat_map(|a| a.subs.iter().map(move |s| (a.id, s.id)))
        .collect()
}

// رصيد الحساب الفرعي = اللي دخله من تحويلات − اللي خرج منه (موجب = فلوس معاه، يعني مستحق لينا)
pub fn sub_balance(db: &Db, acc: u32, sub: u32) -> f64 {
    let ep = Ep::Per(acc, sub);
    db.person_tx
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

#[derive(Clone, Copy)]
pub struct Totals {
    pub dues: f64,
    pub bank: f64,
    pub total: f64,
    pub prog: f64,
    pub net: f64,
}

// (المستحقات، البنك الفعلي، الإجمالي، إجمالي البرنامج، الصافي)
pub fn totals(db: &Db) -> Totals {
    let r = &db.recon;
    let subs: f64 = recon_subs(db)
        .into_iter()
        .filter(|k| !r.off.contains(k))
        .map(|(a, s)| sub_balance(db, a, s))
        .sum();
    let dues = subs + r.extras.iter().map(|x| x.amount).sum::<f64>();
    let bank: f64 = r.banks.iter().map(|x| x.amount).sum();
    let total = bank + r.cash + dues;
    let prog = r.prog_bank + r.prog_cash;
    Totals {
        dues,
        bank,
        total,
        prog,
        net: total - prog,
    }
}

// ====================== أشكال البيانات للواجهة ======================

#[derive(Serialize, Clone)]
pub struct SubRow {
    pub index: usize,
    pub text: String,
    pub balance: f64,
    pub balance_text: String,
    pub on: bool,
}

#[derive(Serialize, Clone)]
pub struct ItemRow {
    pub index: usize,
    pub name: String,
    pub amount: f64,
    pub amount_text: String,
}

#[derive(Serialize, Clone)]
pub struct ReconView {
    pub subs: Vec<SubRow>,
    pub extras: Vec<ItemRow>,
    pub banks: Vec<ItemRow>,
    pub cash_text: String,
    pub prog_bank_text: String,
    pub prog_cash_text: String,
    pub dues_text: String,
    pub bank_text: String,
    pub total_text: String,
    pub prog_text: String,
    pub net_text: String,
    pub ok: bool,
}

fn amt(x: f64) -> String {
    if x.abs() < 0.005 {
        String::new()
    } else {
        fmt_money(x)
    }
}

pub fn recon_view(db: &Db) -> ReconView {
    let r = &db.recon;
    let t = totals(db);
    let subs = recon_subs(db)
        .into_iter()
        .enumerate()
        .map(|(index, (a, s))| {
            let b = sub_balance(db, a, s);
            SubRow {
                index,
                text: account_text(&db.accounts, Some(a), Some(s)),
                balance: b,
                balance_text: fmt_money(b),
                on: !r.off.contains(&(a, s)),
            }
        })
        .collect();
    let items = |list: &Vec<ReconItem>| -> Vec<ItemRow> {
        list.iter()
            .enumerate()
            .map(|(index, x)| ItemRow {
                index,
                name: x.name.clone(),
                amount: x.amount,
                amount_text: amt(x.amount),
            })
            .collect()
    };
    ReconView {
        subs,
        extras: items(&r.extras),
        banks: items(&r.banks),
        cash_text: amt(r.cash),
        prog_bank_text: amt(r.prog_bank),
        prog_cash_text: amt(r.prog_cash),
        dues_text: fmt_money(t.dues),
        bank_text: fmt_money(t.bank),
        total_text: fmt_money(t.total),
        prog_text: fmt_money(t.prog),
        net_text: fmt_money(if t.net.abs() < 0.005 { 0.0 } else { t.net }),
        ok: t.net.abs() < 0.005,
    }
}

// ====================== التعديل ======================

pub fn toggle(db: &mut Db, index: usize) -> Result<(), String> {
    let subs = recon_subs(db);
    let Some(&key) = subs.get(index) else {
        return Ok(());
    };
    let off = &mut db.recon.off;
    if let Some(p) = off.iter().position(|&x| x == key) {
        off.remove(p);
    } else {
        off.push(key);
    }
    Ok(())
}

fn list_mut(db: &mut Db, grp: u8) -> Option<&mut Vec<ReconItem>> {
    match grp {
        1 => Some(&mut db.recon.extras),
        2 => Some(&mut db.recon.banks),
        _ => None,
    }
}

pub fn set_name(db: &mut Db, grp: u8, index: usize, name: &str) -> Result<(), String> {
    if let Some(it) = list_mut(db, grp).and_then(|l| l.get_mut(index)) {
        it.name = name.trim().to_string();
    }
    Ok(())
}

pub fn set_amount(db: &mut Db, grp: u8, index: usize, text: &str) -> Result<(), String> {
    let tt = text.trim();
    let v = if tt.is_empty() || tt == "-" {
        0.0
    } else {
        parse_num(tt).ok_or_else(|| "المبلغ غير صالح".to_string())?
    };
    if let Some(it) = list_mut(db, grp).and_then(|l| l.get_mut(index)) {
        it.amount = v;
    }
    Ok(())
}

// 3 = النقدية في اليد، 4 = بنك البرنامج، 5 = نقدية البرنامج
pub fn set_field(db: &mut Db, which: u8, text: &str) -> Result<(), String> {
    let tt = text.trim();
    let v = if tt.is_empty() || tt == "-" {
        0.0
    } else {
        parse_num(tt).ok_or_else(|| "المبلغ غير صالح".to_string())?
    };
    match which {
        3 => db.recon.cash = v,
        4 => db.recon.prog_bank = v,
        5 => db.recon.prog_cash = v,
        _ => {}
    }
    Ok(())
}

pub fn add_item(db: &mut Db, grp: u8) -> Result<(), String> {
    if let Some(l) = list_mut(db, grp) {
        l.push(ReconItem::default());
    }
    Ok(())
}

pub fn remove_item(db: &mut Db, grp: u8, index: usize) {
    if let Some(l) = list_mut(db, grp) {
        if index < l.len() {
            l.remove(index);
        }
    }
}
