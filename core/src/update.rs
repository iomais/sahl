// تجهيز حزم التحديث: فك الضغط، مقارنة الملفات بالمشروع، والنسخة الاحتياطية
// والرجوع لورا لو التطبيق فشل. الخطوة الأخيرة (إعادة البناء أو التثبيت) برة الطبقة دي.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // بدون نافذة كونسول
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

pub fn is_source_name(n: &str) -> bool {
    let l = n.to_lowercase();
    l.ends_with(".slint") || l.ends_with(".rs") || l.ends_with(".toml")
}

pub fn is_project_dir(d: &Path) -> bool {
    fs::read_to_string(d.join("Cargo.toml")).map_or(false, |s| {
        s.lines().any(|l| l.replace(' ', "") == "name=\"accounting\"")
    })
}

// مجلد مشروع البرنامج: من المجلد الحالي أو من مكان ملف التشغيل وللأعلى
pub fn find_project_dir() -> Option<PathBuf> {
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

pub fn find_cargo() -> Option<String> {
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
pub fn walk_files(dir: &Path, base: &Path, depth: u32, skip: bool, out: &mut Vec<(PathBuf, String)>) {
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

pub fn extract_zip(path: &Path, dest: &Path) -> Result<(), String> {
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
pub fn extract_rar(path: &Path, dest: &Path) -> Result<(), String> {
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
pub fn stage_files(picked: &[PathBuf], staging: &Path) -> Result<Vec<(PathBuf, String)>, String> {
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
pub fn plan_update(project: &Path, staged: &[(PathBuf, String)]) -> Result<Vec<(PathBuf, String)>, String> {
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

// ====================== النسخة الاحتياطية والتطبيق ======================

pub struct Backup {
    pub dir: PathBuf,
    backed: Vec<(PathBuf, PathBuf)>,  // (الأصلي، النسخة)
    created: Vec<PathBuf>,            // ملفات جديدة مكنتش موجودة
    renamed: Vec<(PathBuf, PathBuf)>, // (الأصلي، الاسم المؤقت) — لملف التشغيل
}

impl Backup {
    // رجوع كل حاجة زي ما كانت
    pub fn rollback(&self) -> Result<(), String> {
        let mut errs: Vec<String> = Vec::new();
        for (orig, copy) in &self.backed {
            if let Err(e) = fs::copy(copy, orig) {
                errs.push(format!("تعذّر إرجاع {}: {}", orig.display(), e));
            }
        }
        for c in &self.created {
            let _ = fs::remove_file(c);
        }
        // ملف التشغيل: لو رجع من النسخة الاحتياطية نمسح المؤقت، وإلا نرجّعه لاسمه
        for (orig, tmp) in &self.renamed {
            if !tmp.exists() {
                continue;
            }
            if orig.exists() {
                let _ = fs::remove_file(tmp);
            } else if let Err(e) = fs::rename(tmp, orig) {
                errs.push(format!("تعذّر إرجاع ملف التشغيل: {}", e));
            }
        }
        if errs.is_empty() {
            Ok(())
        } else {
            Err(errs.join(" | "))
        }
    }
}

// نسخة احتياطية للملفات القديمة + نسخ الملفات الجديدة مكانها.
// لو أي نسخ فشل، بترجع كل حاجة زي ما كانت وبترجع الخطأ.
pub fn apply_files(project: &Path, files: &[(PathBuf, String)]) -> Result<Backup, String> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let dir = project.join("update_backup").join(stamp);
    let mut backed: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut created: Vec<PathBuf> = Vec::new();
    for (_, rel) in files {
        let dest = project.join(rel);
        if dest.exists() {
            let b = dir.join(rel);
            if let Some(p) = b.parent() {
                fs::create_dir_all(p).map_err(|e| format!("تعذّر عمل نسخة احتياطية: {}", e))?;
            }
            fs::copy(&dest, &b).map_err(|e| format!("تعذّر عمل نسخة احتياطية: {}", e))?;
            backed.push((dest, b));
        } else {
            created.push(dest);
        }
    }
    let backup = Backup { dir, backed, created, renamed: Vec::new() };
    for (src, rel) in files {
        let dest = project.join(rel);
        if let Some(p) = dest.parent() {
            fs::create_dir_all(p).map_err(|e| format!("تعذّر إنشاء مجلد: {}", e))?;
        }
        if let Err(e) = fs::copy(src, &dest) {
            let _ = backup.rollback();
            return Err(format!("تعذّر نسخ الملف «{}»: {}", rel, e));
        }
    }
    Ok(backup)
}


// ====================== تحديث الحزمة الجاهزة (ملفات مبنية، مش سورس) ======================
//
// الحزمة: ملف zip فيه الملفات الجاهزة (exe / dll / ملفات الواجهة) + اختياري manifest.json
// فيه {"version": "1.2.3", "files": ["sahl_desktop.exe", "ui/index.html", ...]}.
// البرنامج بيقارن الملفات باللي عنده، بياخد نسخة احتياطية، بيستبدل، ولو أي حاجة فشلت
// بيرجّع كل حاجة زي ما كانت. ملف التشغيل نفسه بيتعمل له rename قبل الاستبدال لأن
// الويندوز بيمنع الكتابة فوق ملف شغّال، بس بيسمح بإعادة تسميته.

#[derive(Default)]
pub struct Package {
    pub dir: PathBuf,               // مكان فك الحزمة
    pub version: String,            // من manifest لو موجود
    pub files: Vec<String>,         // مسارات نسبية بفاصل /
}

#[derive(serde::Deserialize)]
struct Manifest {
    #[serde(default)]
    version: String,
    #[serde(default)]
    files: Vec<String>,
}

// مسار آمن جوه مجلد (ممنوع الخروج بره)
fn safe_rel(rel: &str) -> Option<String> {
    let rel = rel.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for p in rel.split('/') {
        if p.is_empty() || p == "." {
            continue;
        }
        if p == ".." {
            return None;
        }
        parts.push(p);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

// كل ملفات الحزمة (مش سورس بس): exe وdll وصور وhtml وjson…
fn walk_all(dir: &Path, base: &Path, depth: u32, out: &mut Vec<String>) {
    if depth > 12 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk_all(&p, base, depth + 1, out);
        } else if let Ok(rel) = p.strip_prefix(base) {
            let rel = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join("/");
            if let Some(rel) = safe_rel(&rel) {
                out.push(rel);
            }
        }
    }
}

// فك حزمة التحديث في مجلد مؤقت وقراءة محتواها
pub fn read_package(zip_path: &Path, staging: &Path) -> Result<Package, String> {
    if staging.exists() {
        let _ = fs::remove_dir_all(staging);
    }
    fs::create_dir_all(staging).map_err(|e| format!("تعذّر تجهيز مجلد التحديث: {}", e))?;
    let f = fs::File::open(zip_path).map_err(|e| format!("تعذّر فتح ملف التحديث: {}", e))?;
    let mut ar = zip::ZipArchive::new(f).map_err(|e| format!("ملف التحديث غير صالح (لازم zip): {}", e))?;
    for i in 0..ar.len() {
        let mut entry = ar.by_index(i).map_err(|e| format!("تعذّر قراءة الحزمة: {}", e))?;
        let Some(name) = entry.enclosed_name() else { continue };
        let rel = name
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("/");
        let Some(rel) = safe_rel(&rel) else { continue };
        let out = staging.join(&rel);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(|e| format!("تعذّر إنشاء مجلد: {}", e))?;
            continue;
        }
        if let Some(p) = out.parent() {
            fs::create_dir_all(p).map_err(|e| format!("تعذّر إنشاء مجلد: {}", e))?;
        }
        let mut o = fs::File::create(&out).map_err(|e| format!("تعذّر كتابة ملف: {}", e))?;
        std::io::copy(&mut entry, &mut o).map_err(|e| format!("تعذّر فك الضغط: {}", e))?;
    }
    let mut files: Vec<String> = Vec::new();
    walk_all(staging, staging, 0, &mut files);
    if files.is_empty() {
        return Err("الحزمة فاضية".into());
    }
    let mut version = String::new();
    if let Ok(text) = fs::read_to_string(staging.join("manifest.json")) {
        if let Ok(m) = serde_json::from_str::<Manifest>(&text) {
            version = m.version;
            if !m.files.is_empty() {
                let listed: Vec<String> = m.files.iter().filter_map(|f| safe_rel(f)).collect();
                if !listed.is_empty() {
                    files = listed;
                }
            }
        }
    }
    // الـ manifest مش ملف بيتنسخ، هو بيوصف بس
    files.retain(|f| f != "manifest.json");
    Ok(Package { dir: staging.to_path_buf(), version, files })
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    match (fs::read(a), fs::read(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

// الملفات اللي فعلاً هتتغير (الباقي زي ما هو)
pub fn plan_package(app_dir: &Path, pkg: &Package) -> Result<Vec<(PathBuf, String)>, String> {
    let mut out = Vec::new();
    for rel in &pkg.files {
        let src = pkg.dir.join(rel);
        if !src.is_file() {
            continue;
        }
        let dest = app_dir.join(rel);
        if dest.is_file() && same_bytes(&src, &dest) {
            continue; // نفس الملف: مش محتاج يتغير
        }
        out.push((src, rel.clone()));
    }
    if out.is_empty() {
        return Err("مفيش أي ملف اتغير: البرنامج محدّث بالفعل".into());
    }
    Ok(out)
}

// استبدال ملف التشغيل: rename للأساسي ثم نسخ الجديد مكانه
pub fn swap_exe(exe_path: &Path) -> Result<PathBuf, String> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let old = exe_path.with_extension(format!("old-{}", stamp));
    fs::rename(exe_path, &old).map_err(|e| format!("تعذّر تجهيز ملف التشغيل القديم: {}", e))?;
    Ok(old)
}


// تطبيق حزمة جاهزة: نسخة احتياطية، ثم استبدال كل الملفات، وملف التشغيل
// بيتعمل له rename الأول (الويندوز بيمنع الكتابة فوق ملف شغّال).
pub fn apply_package(
    app_dir: &Path,
    files: &[(PathBuf, String)],
    exe_rel: &str,
) -> Result<Backup, String> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let dir = app_dir.join("update_backup").join(&stamp);
    let mut backed: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut created: Vec<PathBuf> = Vec::new();

    for (_, rel) in files {
        let dest = app_dir.join(rel);
        if dest.is_file() {
            let b = dir.join(rel);
            if let Some(p) = b.parent() {
                fs::create_dir_all(p).map_err(|e| format!("تعذّر عمل نسخة احتياطية: {}", e))?;
            }
            fs::copy(&dest, &b).map_err(|e| format!("تعذّر عمل نسخة احتياطية: {}", e))?;
            backed.push((dest, b));
        } else {
            created.push(dest);
        }
    }
    let mut backup = Backup { dir, backed, created, renamed: Vec::new() };

    for (src, rel) in files {
        let dest = app_dir.join(rel);
        if let Some(p) = dest.parent() {
            fs::create_dir_all(p).map_err(|e| format!("تعذّر إنشاء مجلد: {}", e))?;
        }
        // ملف التشغيل الشغّال: rename ثم نسخ الجديد مكانه
        if rel == exe_rel && dest.is_file() {
            match swap_exe(&dest) {
                Ok(old) => backup.renamed.push((dest.clone(), old)),
                Err(e) => {
                    let _ = backup.rollback();
                    return Err(e);
                }
            }
        }
        if let Err(e) = fs::copy(src, &dest) {
            let _ = backup.rollback();
            return Err(format!("تعذّر نسخ الملف «{}»: {}", rel, e));
        }
    }
    Ok(backup)
}

// بعد نجاح التحديث: امسح ملف التشغيل القديم ومجلد النسخة (اختياري)
pub fn cleanup(backup: &Backup) {
    for (_, tmp) in &backup.renamed {
        let _ = fs::remove_file(tmp);
    }
}

// مجلد البرنامج الحالي (اللي فيه ملف التشغيل)
pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sahl_test_{}_{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    // ملف جديد بياخد مكانه الصح جوه المشروع
    #[test]
    fn plan_maps_file_by_name() {
        let root = tmp("plan");
        let project = root.join("proj");
        fs::create_dir_all(project.join("src")).unwrap();
        fs::write(project.join("Cargo.toml"), "name = \"accounting\"\n").unwrap();
        fs::write(project.join("src/items.rs"), "// old\n").unwrap();

        let staged_dir = root.join("staged");
        fs::create_dir_all(&staged_dir).unwrap();
        let staged_file = staged_dir.join("items.rs");
        fs::write(&staged_file, "// new\n").unwrap();

        let plan = plan_update(&project, &[(staged_file.clone(), "items.rs".to_string())]).unwrap();
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].1, "src/items.rs");
    }

    // نسخة احتياطية + استبدال، والرجوع لورا بيرجّع المحتوى القديم ويشيل الجديد
    #[test]
    fn apply_backs_up_and_rolls_back() {
        let root = tmp("apply");
        let project = root.join("proj");
        fs::create_dir_all(project.join("src")).unwrap();
        fs::write(project.join("src/main.rs"), "old main\n").unwrap();

        let staged = root.join("main_new.rs");
        fs::write(&staged, "new main\n").unwrap();
        let added = root.join("added.rs");
        fs::write(&added, "brand new\n").unwrap();

        let files = vec![
            (staged, "src/main.rs".to_string()),
            (added, "src/added.rs".to_string()),
        ];
        let backup = apply_files(&project, &files).unwrap();

        assert_eq!(fs::read_to_string(project.join("src/main.rs")).unwrap(), "new main\n");
        assert_eq!(fs::read_to_string(project.join("src/added.rs")).unwrap(), "brand new\n");
        assert!(backup.dir.exists());

        backup.rollback().unwrap();
        assert_eq!(fs::read_to_string(project.join("src/main.rs")).unwrap(), "old main\n");
        assert!(!project.join("src/added.rs").exists());
    }


    // حزمة جاهزة: المقارنة بتسيب الملف اللي زي ما هو، والتطبيق بيستبدل الباقي
    #[test]
    fn package_plan_skips_unchanged_files() {
        let root = tmp("pkg");
        let pkg_dir = root.join("pkg");
        fs::create_dir_all(pkg_dir.join("ui")).unwrap();
        fs::write(pkg_dir.join("app.exe"), "new exe").unwrap();
        fs::write(pkg_dir.join("ui/index.html"), "same").unwrap();
        let app = root.join("app");
        fs::create_dir_all(app.join("ui")).unwrap();
        fs::write(app.join("app.exe"), "old exe").unwrap();
        fs::write(app.join("ui/index.html"), "same").unwrap();
        let pkg = Package {
            dir: pkg_dir,
            version: "1.1".into(),
            files: vec!["app.exe".into(), "ui/index.html".into()],
        };
        let plan = plan_package(&app, &pkg).unwrap();
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].1, "app.exe");
    }

    // التطبيق: ملف التشغيل بيتعمل rename والجديد بياخد مكانه، والرجوع بيرجّع القديم
    #[test]
    fn apply_package_swaps_exe_and_rolls_back() {
        let root = tmp("swap");
        let app = root.join("app");
        fs::create_dir_all(&app).unwrap();
        fs::write(app.join("app.exe"), "old exe").unwrap();
        let staged = root.join("app.exe.new");
        fs::write(&staged, "new exe").unwrap();

        let files = vec![(staged, "app.exe".to_string())];
        let backup = apply_package(&app, &files, "app.exe").unwrap();
        assert_eq!(fs::read_to_string(app.join("app.exe")).unwrap(), "new exe");
        assert_eq!(backup.renamed.len(), 1);
        assert!(backup.renamed[0].1.exists());

        backup.rollback().unwrap();
        assert_eq!(fs::read_to_string(app.join("app.exe")).unwrap(), "old exe");
        assert!(!backup.renamed[0].1.exists());
    }


    // من الأول للآخر: بنعمل حزمة zip فيها manifest وملفين، ونشوف إن اللي اتغير بس
    // هو اللي بيتحسب، والمحتوى اللي اتقرا صح
    #[test]
    fn read_package_from_real_zip() {
        use std::io::Write;
        let root = tmp("zip");
        let zip_path = root.join("update.zip");
        {
            let f = fs::File::create(&zip_path).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let opts: zip::write::FileOptions<'_, ()> =
                zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            z.start_file("manifest.json", opts).unwrap();
            z.write_all(br#"{"version":"1.2.0","files":["app.exe","ui/index.html"]}"#).unwrap();
            z.start_file("app.exe", opts).unwrap();
            z.write_all(b"new exe").unwrap();
            z.start_file("ui/index.html", opts).unwrap();
            z.write_all(b"same").unwrap();
            z.finish().unwrap();
        }

        let staging = root.join("staging");
        let pkg = read_package(&zip_path, &staging).unwrap();
        assert_eq!(pkg.version, "1.2.0");
        assert_eq!(pkg.files.len(), 2);

        let app = root.join("app");
        fs::create_dir_all(app.join("ui")).unwrap();
        fs::write(app.join("app.exe"), "old exe").unwrap();
        fs::write(app.join("ui/index.html"), "same").unwrap();

        let plan = plan_package(&app, &pkg).unwrap();
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].1, "app.exe");
    }

    // مسار بيحاول يخرج بره مجلد البرنامج بيترفض
    #[test]
    fn unsafe_paths_are_rejected() {
        assert!(safe_rel("../../windows/system32/x.dll").is_none());
        assert_eq!(safe_rel("ui/index.html").unwrap(), "ui/index.html");
    }

    // الملفات الغريبة بتتجاهل والمجلدات المحجوزة بتتخطى
    #[test]
    fn only_source_files_are_staged() {
        let root = tmp("stage");
        let picked = root.join("note.txt");
        fs::write(&picked, "x").unwrap();
        let staging = root.join("staging");
        let r = stage_files(&[picked], &staging);
        assert!(r.is_err());
    }
}
