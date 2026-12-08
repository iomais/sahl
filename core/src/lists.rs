use crate::model::*;
use crate::text::parse_num;

pub fn add_named(list: &mut Vec<Named>, name: &str, next_id: &mut u32) -> Result<(), String> {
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

pub fn add_person(list: &mut Vec<Person>, name: &str) -> Result<(), String> {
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
pub fn reg_pos(subs: &[Named], idx: i32) -> Option<usize> {
    if idx < 0 || idx as usize >= subs.len() {
        None
    } else {
        Some(idx as usize)
    }
}

// الرقم المكتوب = ترتيب العنصر في القائمة (1 = أول عنصر)
pub fn find_by_code(list: &[Named], text: &str) -> Option<u32> {
    parse_num(text)
        .filter(|v| v.fract() == 0.0 && *v >= 1.0)
        .and_then(|v| list.get(v as usize - 1))
        .map(|n| n.id)
}

pub fn pos_of(list: &[Named], uid: Option<u32>) -> Option<usize> {
    uid.and_then(|u| list.iter().position(|n| n.id == u))
}

pub fn name_of(list: &[Named], uid: Option<u32>) -> String {
    pos_of(list, uid).map_or(String::new(), |p| list[p].name.clone())
}

pub fn code_of(list: &[Named], uid: Option<u32>) -> String {
    pos_of(list, uid).map_or(String::new(), |p| (p + 1).to_string())
}

// اسم الحساب للعرض: "الحساب" أو "الحساب / الفرعي"
pub fn account_text(list: &[Named], acc: Option<u32>, sub: Option<u32>) -> String {
    let Some(a) = acc.and_then(|u| list.iter().find(|n| n.id == u)) else {
        return String::new();
    };
    match sub.and_then(|s| a.subs.iter().find(|n| n.id == s)) {
        Some(s) => format!("{} / {}", a.name, s.name),
        None => a.name.clone(),
    }
}

// ====================== عمليات القوائم ======================
// نفس قواعد الواجهة القديمة بالحرف: ممنوع حذف عنصر مستخدم، وممنوع اسم مكرر.

pub const KIND_ITEMS: i32 = 0;
pub const KIND_ACCOUNTS: i32 = 1;
pub const KIND_TREASURIES: i32 = 2;
pub const KIND_PERSONS: i32 = 3;

pub fn kind_from_str(kind: &str) -> Result<i32, String> {
    match kind {
        "items" => Ok(KIND_ITEMS),
        "accounts" => Ok(KIND_ACCOUNTS),
        "treasuries" => Ok(KIND_TREASURIES),
        "persons" => Ok(KIND_PERSONS),
        _ => Err(format!("نوع غير معروف: {}", kind)),
    }
}

pub fn rename_in_list(db: &mut Db, kind: i32, idx: i32, text: &str) -> Result<(), String> {
    if kind == KIND_PERSONS {
        let name = text.trim();
        if idx < 0 || idx as usize >= db.persons.len() {
            return Ok(());
        }
        if name.is_empty() {
            return Err("الاسم لا يمكن أن يكون فارغًا".into());
        }
        if db.persons.iter().enumerate().any(|(i, p)| i != idx as usize && p.name == name) {
            return Err("الاسم موجود بالفعل".into());
        }
        db.persons[idx as usize].name = name.to_string();
        return Ok(());
    }
    let list = match kind {
        KIND_ITEMS => &mut db.items,
        KIND_ACCOUNTS => &mut db.accounts,
        _ => &mut db.treasuries,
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

pub fn reorder_in_list(db: &mut Db, kind: i32, from: i32, to: i32) -> Result<(), String> {
    if kind == KIND_PERSONS {
        let n = db.persons.len() as i32;
        if from < 0 || to < 0 || from >= n || to >= n || from == to {
            return Ok(());
        }
        let x = db.persons.remove(from as usize);
        db.persons.insert(to as usize, x);
        return Ok(());
    }
    let list = match kind {
        KIND_ITEMS => &mut db.items,
        KIND_ACCOUNTS => &mut db.accounts,
        _ => &mut db.treasuries,
    };
    let n = list.len() as i32;
    if from < 0 || to < 0 || from >= n || to >= n || from == to {
        return Ok(());
    }
    let x = list.remove(from as usize);
    list.insert(to as usize, x);
    Ok(())
}

pub fn delete_from_list(db: &mut Db, kind: i32, idx: i32) -> Result<(), String> {
    if kind == KIND_PERSONS {
        if idx < 0 || idx as usize >= db.persons.len() {
            return Ok(());
        }
        db.persons.remove(idx as usize);
        return Ok(());
    }
    let list = match kind {
        KIND_ITEMS => &db.items,
        KIND_ACCOUNTS => &db.accounts,
        _ => &db.treasuries,
    };
    if idx < 0 || idx as usize >= list.len() {
        return Ok(());
    }
    let uid = list[idx as usize].id;
    let name = list[idx as usize].name.clone();

    // ممنوع الحذف لو العنصر داخل فاتورة محفوظة أو فيها أصناف (عشان ما تبوظش القيود)
    let used = db.invoices.iter().any(|inv| {
        (inv.saved || !inv.lines.is_empty())
            && match kind {
                KIND_ITEMS => inv.lines.iter().any(|l| l.item == uid),
                KIND_ACCOUNTS => inv.account == Some(uid),
                _ => inv.treasury == Some(uid),
            }
    });
    let used_tx = (kind == KIND_TREASURIES
        && (db.transactions.iter().any(|t| t.to == uid || t.from == Some(uid))
            || db.person_tx.iter().any(|t| t.from_tr == Some(uid) || t.to_tr == Some(uid))))
        || (kind == KIND_ACCOUNTS
            && db.person_tx.iter().any(|t| t.from_acc == uid || t.to_acc == uid));
    if used || used_tx {
        return Err(format!("لا يمكن حذف «{}» لأنه مستخدم في فواتير أو حركات خزينة", name));
    }

    // الفواتير الفاضية (المسودات) بنفك ارتباطها بالعنصر
    for inv in &mut db.invoices {
        match kind {
            KIND_ACCOUNTS => {
                if inv.account == Some(uid) {
                    inv.account = None;
                    inv.sub = None;
                }
            }
            KIND_TREASURIES => {
                if inv.treasury == Some(uid) {
                    inv.treasury = None;
                }
            }
            _ => {}
        }
    }
    match kind {
        KIND_ITEMS => {
            db.items.remove(idx as usize);
        }
        KIND_ACCOUNTS => {
            db.accounts.remove(idx as usize);
        }
        _ => {
            db.treasuries.remove(idx as usize);
        }
    }
    Ok(())
}

// الحساب الفرعي مستخدم في فواتير أو تحويلات؟
pub fn sub_used(db: &Db, acc: u32, sid: u32) -> bool {
    db.invoices
        .iter()
        .any(|inv| inv.account == Some(acc) && inv.sub == Some(sid) && (inv.saved || !inv.lines.is_empty()))
        || db
            .person_tx
            .iter()
            .any(|t| (t.from_acc == acc && t.from_sub == sid) || (t.to_acc == acc && t.to_sub == sid))
}

pub fn add_sub(db: &mut Db, acc_pos: usize, name: &str) -> Result<(), String> {
    let acc = db.accounts.get_mut(acc_pos).ok_or("الحساب غير موجود")?;
    let mut next_sub_id = acc.subs.iter().map(|x| x.id).max().unwrap_or(0).saturating_add(1).max(1);
    add_named(&mut acc.subs, name, &mut next_sub_id)
}

pub fn rename_sub(db: &mut Db, acc_pos: usize, idx: i32, text: &str) -> Result<(), String> {
    let acc = db.accounts.get_mut(acc_pos).ok_or("الحساب غير موجود")?;
    let subs = &mut acc.subs;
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

pub fn reorder_sub(db: &mut Db, acc_pos: usize, from: i32, to: i32) -> Result<(), String> {
    let acc = db.accounts.get_mut(acc_pos).ok_or("الحساب غير موجود")?;
    let subs = &mut acc.subs;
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

pub fn delete_sub(db: &mut Db, acc_pos: usize, idx: i32) -> Result<(), String> {
    let acc = db.accounts.get(acc_pos).ok_or("الحساب غير موجود")?;
    let acc_id = acc.id;
    let Some(real) = reg_pos(&db.accounts[acc_pos].subs, idx) else {
        return Ok(());
    };
    let (sid, name) = {
        let sub = &db.accounts[acc_pos].subs[real];
        (sub.id, sub.name.clone())
    };
    if sub_used(db, acc_id, sid) {
        return Err(format!("لا يمكن حذف «{}» لأنه مستخدم في فواتير أو تحويلات", name));
    }
    for inv in &mut db.invoices {
        if inv.account == Some(acc_id) && inv.sub == Some(sid) {
            inv.sub = None;
        }
    }
    db.accounts[acc_pos].subs.remove(real);
    Ok(())
}

pub fn save_item(db: &mut Db, uid: u32, name: &str, service: bool) -> Result<(), String> {
    let pos = db.items.iter().position(|i| i.id == uid).ok_or("الصنف غير موجود")?;
    let n = name.trim();
    if n.is_empty() {
        return Err("اسم الصنف لا يمكن أن يكون فارغًا".into());
    }
    if db.items.iter().enumerate().any(|(i, x)| i != pos && x.name == n) {
        return Err("الاسم موجود بالفعل".into());
    }
    db.items[pos].name = n.to_string();
    db.items[pos].service = service;
    if service {
        db.items[pos].last_price = None; // الصنف الخدمي مبنحفظش له سعر
    }
    Ok(())
}

pub fn save_person(
    db: &mut Db,
    uid: u32,
    name: &str,
    supplier: bool,
    customer: bool,
    employee: bool,
) -> Result<(), String> {
    let pos = db.persons.iter().position(|p| p.id == uid).ok_or("الشخص غير موجود")?;
    let n = name.trim();
    if n.is_empty() {
        return Err("اسم الشخص لا يمكن أن يكون فارغًا".into());
    }
    if db.persons.iter().enumerate().any(|(i, x)| i != pos && x.name == n) {
        return Err("الاسم موجود بالفعل".into());
    }
    let p = &mut db.persons[pos];
    p.name = n.to_string();
    p.supplier = supplier;
    p.customer = customer;
    p.employee = employee;
    Ok(())
}

