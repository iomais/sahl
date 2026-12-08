#!/usr/bin/env python3
"""يبني حزمة تحديث (zip) من مجلد البرنامج المبني.

الاستخدام:  python3 tools/pack_update.py <مجلد البرنامج> <الإصدار> [ملف الخروج]

الحزمة فيها الملفات المبنية زي ما هي (exe و dll وملفات الواجهة) + manifest.json
فيه رقم الإصدار وقائمة الملفات. البرنامج بيقارن ويستبدل اللي اتغير بس.
"""
import json
import os
import sys
import zipfile

SKIP_DIRS = {"update_backup"}
SKIP_FILES = {"settings.json", "manifest.json"}


def collect(app_dir):
    files = []
    for root, dirs, names in os.walk(app_dir):
        dirs[:] = sorted(d for d in dirs if d not in SKIP_DIRS)
        for n in sorted(names):
            if n in SKIP_FILES or ".old-" in n:
                continue
            if n.endswith((".db", ".db-journal", ".db-wal", ".db-shm")):
                continue
            rel = os.path.relpath(os.path.join(root, n), app_dir).replace(os.sep, "/")
            files.append(rel)
    return sorted(files)


def main():
    if len(sys.argv) < 3:
        print(__doc__)
        return 2
    app_dir = sys.argv[1]
    version = sys.argv[2]
    out = sys.argv[3] if len(sys.argv) > 3 else "sahl-%s.zip" % version
    if not os.path.isdir(app_dir):
        print("مجلد البرنامج مش موجود: %s" % app_dir)
        return 1
    files = collect(app_dir)
    if not files:
        print("مفيش ملفات في المجلد")
        return 1
    manifest = {"version": version, "files": files}
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("manifest.json", json.dumps(manifest, ensure_ascii=False, indent=2))
        for f in files:
            z.write(os.path.join(app_dir, f), f)
    print("تم: %s — %d ملف — الإصدار %s" % (out, len(files), version))
    return 0


if __name__ == "__main__":
    sys.exit(main())
