// تصدير التقارير لملفات Excel (.xlsx) — مشترك بين الواجهتين.

use chrono::NaiveDate;
use rust_xlsxwriter::{Color, Format, FormatAlign, FormatBorder, Workbook, XlsxError};

use crate::model::{Db, ALL_TR, OTHER_TR};
use crate::stock::StockRow;
use crate::treasury::{statement_data, Stmt};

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

// ====================== مداخل جاهزة للواجهة الجديدة ======================

fn parse_day(s: &str) -> Result<NaiveDate, String> {
    let s = s.trim();
    for f in ["%Y-%m-%d", "%d/%m/%Y", "%d-%m-%Y"] {
        if let Ok(d) = NaiveDate::parse_from_str(s, f) {
            return Ok(d);
        }
    }
    Err(format!("تاريخ غير صالح: {}", s))
}

fn treasury_name(db: &Db, tid: u32) -> String {
    if tid == ALL_TR {
        return "الكل".to_string();
    }
    if tid == OTHER_TR {
        return "أخرى".to_string();
    }
    db.treasuries
        .iter()
        .find(|n| n.id == tid)
        .map(|n| n.name.clone())
        .unwrap_or_default()
}

fn safe_name(name: &str) -> String {
    name.chars()
        .map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c })
        .collect()
}

pub fn stock_file_name(from: &str, to: &str) -> Result<String, String> {
    let (f, t) = (parse_day(from)?, parse_day(to)?);
    Ok(format!(
        "تقرير حركة المخزن - {} إلى {}.xlsx",
        f.format("%Y-%m-%d"),
        t.format("%Y-%m-%d")
    ))
}

pub fn export_stock(db: &Db, from: &str, to: &str, path: &std::path::Path) -> Result<(), String> {
    let (f, t) = (parse_day(from)?, parse_day(to)?);
    let rows = crate::stock::rows(db, f, t);
    write_stock_xlsx(path, f, t, &rows).map_err(|e| format!("تعذّر حفظ الملف: {}", e))
}

pub fn statement_file_name(db: &Db, tid: u32, from: &str, to: &str) -> Result<String, String> {
    let (f, t) = (parse_day(from)?, parse_day(to)?);
    Ok(safe_name(&format!(
        "حركة الخزينة - {} - {} إلى {}.xlsx",
        treasury_name(db, tid),
        f.format("%Y-%m-%d"),
        t.format("%Y-%m-%d")
    )))
}

pub fn export_statement(
    db: &Db,
    tid: u32,
    from: &str,
    to: &str,
    path: &std::path::Path,
) -> Result<(), String> {
    let (f, t) = (parse_day(from)?, parse_day(to)?);
    let rows = statement_data(db, tid, f, t);
    let subtitle = format!("الخزينة: {}", treasury_name(db, tid));
    write_xlsx(path, &subtitle, f, t, &rows).map_err(|e| format!("تعذّر حفظ الملف: {}", e))
}
