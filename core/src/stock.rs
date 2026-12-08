// تقرير حركة المخزن: رصيد سابق + مشتريات الفترة - مبيعات الفترة لكل صنف.
// مشترك بين الواجهتين؛ مفيش أي حاجة للواجهة هنا.

use std::collections::HashMap;

use chrono::NaiveDate;
use serde::Serialize;

use crate::model::*;
use crate::text::{fmt_qty, parse_date};

// صف أرقام خام
#[derive(Clone)]
pub struct StockRow {
    pub uid: u32,
    pub code: usize,
    pub name: String,
    pub opening: f64,
    pub sales: f64,
    pub purchases: f64,
    pub balance: f64,
}

// نفس الصف بعد التنسيق للعرض
#[derive(Serialize, Clone)]
pub struct StockRowDto {
    pub uid: u32,
    pub code: usize,
    pub name: String,
    pub opening: String,
    pub sales: String,
    pub purchases: String,
    pub balance: String,
}

// الأصناف بترتيب تبويب الأصناف، من غير الأصناف الخدمية
pub fn rows(db: &Db, from: NaiveDate, to: NaiveDate) -> Vec<StockRow> {
    // لكل صنف: (رصيد سابق، شراء الفترة، بيع الفترة) من الفواتير المحفوظة
    let mut sums: HashMap<u32, (f64, f64, f64)> = HashMap::new();
    for inv in db.invoices.iter().filter(|i| i.saved) {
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
    db.items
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

pub fn dto(rows: &[StockRow]) -> Vec<StockRowDto> {
    rows.iter()
        .map(|r| StockRowDto {
            uid: r.uid,
            code: r.code,
            name: r.name.clone(),
            opening: fmt_qty(r.opening),
            sales: fmt_qty(r.sales),
            purchases: fmt_qty(r.purchases),
            balance: fmt_qty(r.balance),
        })
        .collect()
}

// الصفوف + ملخص "عدد الأصناف"
pub fn stock_view(db: &Db, from: NaiveDate, to: NaiveDate) -> (Vec<StockRowDto>, String) {
    let rows = rows(db, from, to);
    let summary = format!("عدد الأصناف: {}", rows.len());
    (dto(&rows), summary)
}
