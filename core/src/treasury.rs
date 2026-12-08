// كشف الخزينة: حركة الفواتير والإضافات والتحويلات، والأرصدة.
// مشترك بين الواجهتين؛ مفيش أي حاجة للواجهة هنا.

use chrono::NaiveDate;
use serde::Serialize;

use crate::invoice::default_treasury;
use crate::lists::{account_text, name_of};
use crate::model::*;
use crate::text::{fmt_money, fmt_qty, parse_date};

// صف في كشف الخزينة (أرقام خام)
#[derive(Clone)]
pub struct Stmt {
    pub serial: usize,
    pub movement: String,
    pub date: String,
    pub income: Option<f64>,
    pub outgo: Option<f64>,
    pub balance: Option<f64>,
    pub account: String,
    pub notes: String,
    pub inv: i32,
    pub tx: i32,
}

// نفس الصف بعد التنسيق للعرض (نصوص جاهزة)
#[derive(Serialize, Clone)]
pub struct StmtRow {
    pub serial: usize,
    pub movement: String,
    pub date: String,
    pub income: String,
    pub outgo: String,
    pub balance: String,
    pub account: String,
    pub notes: String,
    pub inv: i32,
    pub tx: i32,
}

pub fn bank_treasury(db: &Db) -> Option<u32> {
    db
        .treasuries
        .iter()
        .find(|t| BANK_NAMES.iter().any(|n| *n == t.name.trim()))
        .map(|t| t.id)
}

pub fn ep_text(db: &Db, ep: Option<Ep>) -> String {
    match ep {
        Some(Ep::Tr(t)) => name_of(&db.treasuries, Some(t)),
        Some(Ep::Per(a, s)) => account_text(&db.accounts, Some(a), Some(s)),
        None => String::new(),
    }
}

pub fn statement_data(db: &Db, tid: u32, from: NaiveDate, to: NaiveDate) -> Vec<Stmt> {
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

    for (pos, inv) in db.invoices.iter().enumerate() {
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
                    format!("{} ({})", base, name_of(&db.treasuries, inv.treasury))
                } else {
                    base
                }
            },
            income: if sale { Some(t) } else { None },
            outgo: if sale { None } else { Some(t) },
            delta: if sale { -PURCHASE_SIGN * t } else { PURCHASE_SIGN * t },
            account: account_text(&db.accounts, inv.account, inv.sub),
            notes: inv.notes.clone(),
            inv: pos as i32,
            tx: -1,
        });
    }

    for tx in &db.transactions {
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
                        movement: format!("تحويل صادر من {}", name_of(&db.treasuries, Some(f))),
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
                        movement: format!("تحويل وارد إلى {}", name_of(&db.treasuries, Some(tx.to))),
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
                Some(f) => format!("تحويل من {}", name_of(&db.treasuries, Some(f))),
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
                movement: format!("تحويل إلى {}", name_of(&db.treasuries, Some(tx.to))),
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
    let drawer = default_treasury(db);
    for t in &db.person_tx {
        let Some(d) = parse_date(&t.date) else { continue };
        let (fe, te) = (t.from_ep(), t.to_ep());
        let per_to_per = matches!((fe, te), (Ep::Per(..), Ep::Per(..)));
        for (ep, out) in [(fe, true), (te, false)] {
            let counterpart = if out { te } else { fe };
            let cp_text = ep_text(db, Some(counterpart));
            let (show, movement, account) = match ep {
                Ep::Tr(x) => {
                    let name = name_of(&db.treasuries, Some(x));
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
                    let name = ep_text(db, Some(ep));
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

pub fn statement(db: &Db, tid: u32, from: NaiveDate, to: NaiveDate) -> (Vec<StmtRow>, String) {
    let rows = statement_data(db, tid, from, to);
    let balance = rows.last().and_then(|r| r.balance).unwrap_or(0.0);
    let summary = format!(
        "عدد الحركات: {}   |   الرصيد الختامي: {}",
        rows.len() - 1,
        fmt_money(balance)
    );
    (stmt_rows(&rows), summary)
}

pub fn item_statement(db: &Db, uid: u32, from: NaiveDate, to: NaiveDate) -> (Vec<Stmt>, String) {
    let name = name_of(&db.items, Some(uid));
    let mut list: Vec<(NaiveDate, usize)> = self
        .db
        .invoices
        .iter()
        .enumerate()
        .filter(|(_, i)| i.saved && i.lines.iter().any(|l| l.item == uid))
        .filter_map(|(p, i)| parse_date(&i.date).map(|d| (d, p)))
        .filter(|(d, _)| *d >= from && *d <= to)
        .collect();
    list.sort_by_key(|&(d, p)| (d, db.invoices[p].kind, db.invoices[p].no));

    let mut total_qty = 0.0;
    let rows: Vec<Stmt> = list
        .iter()
        .enumerate()
        .map(|(k, &(d, p))| {
            let inv = &db.invoices[p];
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
                account: account_text(&db.accounts, inv.account, inv.sub),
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

pub fn stmt_rows(rows: &[Stmt]) -> Vec<StmtRow> {
    rows.iter()
        .map(|r| StmtRow {
            serial: r.serial,
            movement: r.movement.clone(),
            date: r.date.clone(),
            income: r.income.map_or(String::new(), fmt_money),
            outgo: r.outgo.map_or(String::new(), fmt_money),
            balance: r.balance.map_or(String::new(), fmt_money),
            account: r.account.clone(),
            notes: r.notes.clone(),
            inv: r.inv,
            tx: r.tx,
        })
        .collect()
}
