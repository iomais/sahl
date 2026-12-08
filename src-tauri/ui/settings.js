// سهل — نافذة الإعدادات: ملف الأسماء، النسخ الاحتياطي، تحديث البرنامج، والتهيئة.
// كل الحسابات في sahl_core؛ الملف ده عرض وتفاعل فقط.

async function settingsRun(cmd, reload) {
  try {
    const msg = await invoke(cmd);
    if (!msg) return; // المستخدم ألغى
    if (reload) await reloadAll();
    setStatus(msg);
    await openSettings(msg);
  } catch (e) {
    showError(e);
    closeDialog();
  }
}

function settingsButton(label, cls, onClick, disabled) {
  const b = document.createElement('button');
  b.type = 'button';
  b.textContent = label;
  if (cls) b.className = cls;
  if (disabled) b.disabled = true;
  else b.addEventListener('click', onClick);
  return b;
}

function settingsRow(buttons) {
  const row = document.createElement('div');
  row.className = 'dialog-actions';
  buttons.forEach((b) => row.appendChild(b));
  return row;
}

function settingsNote(text) {
  const p = document.createElement('p');
  p.className = 'dlg-note';
  p.textContent = text;
  return p;
}

async function openSettings(message) {
  let st = [false, false];
  try {
    st = await invoke('reset_state');
  } catch (e) {
    showError(e);
  }
  const box = el('dialog');
  box.textContent = '';

  const h = document.createElement('h2');
  h.textContent = 'الإعدادات';
  box.appendChild(h);

  box.appendChild(settingsNote('ملف الأسماء بيصدّر الأصناف والحسابات والخزائن والأشخاص بس، من غير فواتير ولا حركات.'));
  box.append(
    settingsRow([
      settingsButton('تصدير الأسماء', '', () => settingsRun('names_export', false)),
      settingsButton('استيراد الأسماء', '', () => settingsRun('names_import', true)),
    ])
  );

  box.appendChild(settingsNote('النسخة الاحتياطية ملف كامل لقاعدة البيانات، والاستعادة بتستبدل كل البيانات الحالية.'));
  box.append(
    settingsRow([
      settingsButton('نسخة احتياطية', '', () => settingsRun('db_export', false)),
      settingsButton('استعادة نسخة', '', () => settingsRun('db_import', true)),
    ])
  );

  box.appendChild(
    settingsNote('التحديث: اختار ملف الحزمة اللي وصلّك. البرنامج بيستبدل الملفات اللي اتغيرت بس، ويقفل ويفتح تاني لوحده.')
  );
  box.append(settingsRow([settingsButton('تحديث البرنامج', '', () => settingsRun('update_run', false))]));

  const ready = !!st[0] && !!st[1];
  box.appendChild(
    settingsNote(
      ready
        ? 'التهيئة مسموحة: الأسماء وقاعدة البيانات اتصدّروا.'
        : 'التهيئة مسموحة بعد تصدير ملف الأسماء ونسخة من قاعدة البيانات.'
    )
  );
  box.append(
    settingsRow([
      settingsButton('تهيئة البرنامج (مسح كل البيانات)', 'danger', () => settingsRun('db_reset', true), !ready),
    ])
  );

  if (message) box.appendChild(settingsNote(message));
  box.append(settingsRow([settingsButton('إغلاق', 'primary', () => closeDialog())]));

  el('backdrop').hidden = false;
}
