use serde::{Deserialize, Serialize};

use crate::lists::add_named;

#[derive(Clone, Serialize, Deserialize)]
pub struct Named {
    pub id: u32, // معرّف داخلي ثابت (لا يتغير مع السحب). الرقم المعروض = الترتيب في القائمة
    pub name: String,
    #[serde(default)]
    pub service: bool, // للأصناف فقط: صنف خدمي (بدون كمية) يُستبعد من تقرير المخزن
    #[serde(default)]
    pub last_price: Option<f64>, // آخر سعر شراء (لكل الأصناف ما عدا الخدمية) لملء السعر تلقائي في فاتورة الشراء
    #[serde(default)]
    pub subs: Vec<Named>, // للحسابات فقط: الحسابات الفرعية (معرّفها فريد داخل الحساب الأساسي)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Line {
    pub item: u32, // المعرّف الثابت للصنف
    pub qty: f64,
    pub price: f64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Invoice {
    #[serde(default)]
    pub kind: u8, // 0 فاتورة شراء، 1 فاتورة بيع
    pub no: u32,
    pub date: String,
    pub account: Option<u32>,  // المعرّف الثابت للحساب
    #[serde(default)]
    pub sub: Option<u32>,      // المعرّف الثابت للحساب الفرعي (داخل الحساب الأساسي)
    pub treasury: Option<u32>, // المعرّف الثابت للخزينة
    pub notes: String,
    pub lines: Vec<Line>,
    pub saved: bool,
}

// إضافة للبنك (from = None) أو تحويل بين خزينتين
#[derive(Clone, Serialize, Deserialize)]
pub struct TreasuryTx {
    pub no: u32,
    pub date: String,
    pub from: Option<u32>,
    pub to: u32,
    pub amount: f64,
    pub notes: String,
}

// شخص (مورد / عميل / موظف) — ممكن تجتمع أكتر من صفة
#[derive(Clone, Serialize, Deserialize)]
pub struct Person {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub employee: bool,
    #[serde(default)]
    pub supplier: bool,
    #[serde(default)]
    pub customer: bool,
}

// تحويل يكون أحد طرفيه (أو كلاهما) حسابًا فرعيًا: حساب فرعي ← حساب فرعي، خزينة ← حساب فرعي، حساب فرعي ← خزينة
// الحساب الفرعي = حساب رئيسي + حساب فرعي. لو from_tr / to_tr موجود فالطرف خزينة (وحقول الحساب = 0)
#[derive(Clone, Serialize, Deserialize)]
pub struct PersonTx {
    pub no: u32,
    pub date: String,
    pub from_acc: u32,
    pub from_sub: u32,
    pub to_acc: u32,
    pub to_sub: u32,
    #[serde(default)]
    pub from_tr: Option<u32>,
    #[serde(default)]
    pub to_tr: Option<u32>,
    pub amount: f64,
    pub notes: String,
}

// طرف التحويل في نافذة التحويل: خزينة، أو حساب فرعي (حساب رئيسي + حساب فرعي)
#[derive(Clone, Copy, PartialEq)]
pub enum Ep {
    Tr(u32),
    Per(u32, u32),
}

// عنصر في القائمة الرئيسية لنافذة اختيار طرف التحويل: خزينة، أو حساب رئيسي له حسابات فرعية (موضعه في القائمة)
#[derive(Clone, Copy)]
pub enum TreeEntry {
    Tr(usize),
    Acc(usize),
}

impl PersonTx {
    pub fn from_ep(&self) -> Ep {
        match self.from_tr {
            Some(t) => Ep::Tr(t),
            None => Ep::Per(self.from_acc, self.from_sub),
        }
    }
    pub fn to_ep(&self) -> Ep {
        match self.to_tr {
            Some(t) => Ep::Tr(t),
            None => Ep::Per(self.to_acc, self.to_sub),
        }
    }
}

// بند في المطابقة (بنك فعلي أو بند إضافي): اسم + مبلغ (ممكن يكون بالسالب)
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ReconItem {
    pub name: String,
    pub amount: f64,
}

// المطابقة: اللي معاك فعليًا + المستحقات = اللي البرنامج بيقول إنه موجود، والصافي لازم يكون صفر
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Recon {
    #[serde(default)]
    pub extras: Vec<ReconItem>, // بنود إضافية داخل المستحقات (مصاريف، توفير...)
    #[serde(default)]
    pub banks: Vec<ReconItem>, // البنوك الفعلية (تفصيل)
    #[serde(default)]
    pub cash: f64, // النقدية في اليد
    #[serde(default)]
    pub prog_bank: f64, // بنك البرنامج
    #[serde(default)]
    pub prog_cash: f64, // نقدية البرنامج
    #[serde(default)]
    pub off: Vec<(u32, u32)>, // حسابات فرعية (حساب، فرعي) مستبعدة من المطابقة. الأصل: كلها داخلة
}

#[derive(Default, Serialize, Deserialize)]
pub struct Db {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub persons: Vec<Person>,
    #[serde(default)]
    pub person_tx: Vec<PersonTx>,
    #[serde(default)]
    pub transactions: Vec<TreasuryTx>,
    #[serde(default)]
    pub main_account: Option<u32>, // الحساب الرئيس: الافتراضي في الفواتير
    #[serde(default)]
    pub recon: Recon,
    // عدادات تصاعدية لا يعاد استخدامها بعد حذف آخر عنصر، حتى لا تتصادم مع سجلات التراجع.
    #[serde(default)]
    pub next_item_id: u32,
    #[serde(default)]
    pub next_account_id: u32,
    #[serde(default)]
    pub next_treasury_id: u32,
    pub items: Vec<Named>,
    pub accounts: Vec<Named>,
    pub treasuries: Vec<Named>,
    pub invoices: Vec<Invoice>,
}

// أسماء الخزينة اللي بتتحسب "البنك"
pub const BANK_NAMES: [&str; 2] = ["خزينة البنك", "البنك"];

// أصناف خدمية (بدون كمية) بتتعلّم تلقائيًا وبتتستبعد من تقرير المخزن
pub const SERVICE_NAMES: [&str; 2] = ["خدمات", "خدمة"];

pub const DEFAULT_TREASURY: &str = "درج النقدية";

// معرّف خاص في كشف الخزينة معناه "الكل" (كل الخزائن)
pub const ALL_TR: u32 = 0;

// معرّف خاص في كشف الخزينة معناه "أخرى" (طرف الشخص في تحويلات خزينة↔شخص، وتحويلات الأشخاص لو مفيش "درج نقدية")
pub const OTHER_TR: u32 = u32::MAX;

// تأثير فاتورة الشراء على رصيد الخزينة في الكشف:
// -1.0 = الشراء ينقص رصيد الخزينة (الرصيد = السابق + وارد - منصرف)، وده المناسب بعد إضافة الإضافات والتحويلات
//  1.0 = الشراء يزيد الرصيد (الوضع القديم)
pub const PURCHASE_SIGN: f64 = -1.0;
