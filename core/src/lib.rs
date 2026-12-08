// سهّل — طبقة المنطق والبيانات (مشتركة بين واجهة Slint القديمة وواجهة Tauri الجديدة)
pub mod db;
pub mod invoice;
pub mod lists;
pub mod model;
pub mod paths;
pub mod recon;
pub mod settings;
pub mod store;
pub mod stock;
pub mod xlsx;
pub mod text;
pub mod treasury;
pub mod update;

pub mod prelude {
    pub use crate::db::*;
    pub use crate::invoice::*;
    pub use crate::lists::*;
    pub use crate::model::*;
    pub use crate::paths::*;
    pub use crate::recon::*;
    pub use crate::settings::*;
    pub use crate::stock::*;
    pub use crate::text::*;
    pub use crate::treasury::*;
}
