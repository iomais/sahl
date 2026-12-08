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
    backed: Vec<(PathBuf, PathBuf)>, // (الأصلي، النسخة)
    created: Vec<PathBuf>,           // ملفات جديدة مكنتش موجودة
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
    let backup = Backup { dir, backed, created };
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
