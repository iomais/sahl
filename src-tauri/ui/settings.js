// سهل — نافذة الإعدادات: ملف الأسماء (تصدير/استيراد) وتهيئة البرنامج.
// النسخ الاحتياطي والاستعادة في الشريط العلوي. الحسابات كلها في sahl_core.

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

  const note = document.createElement('p');
  note.className = 'dlg-note';
  note.textContent = 'ملف الأسماء بيصدّر الأصناف والحسابات والخزائن والأشخاص بس، من غير فواتير ولا حركات.';
  box.appendChild(note);

  const row1 = document.createElement('div');
  row1.className = 'dialog-actions';
  row1.append(
    settingsButton('تصدير الأسماء', '', () => settingsRun('names_export', false)),
    settingsButton('استيراد الأسماء', '', () => settingsRun('names_import', true))
  );
  box.appendChild(row1);

  const row2 = document.createElement('div');
  row2.className = 'dialog-actions';
  row2.append(
    settingsButton('نسخة احتياطية', '', () => settingsRun('db_export', false)),
    settingsButton('استعادة نسخة', '', () => settingsRun('db_import', true))
  );
  box.appendChild(row2);

  const ready = !!st[0] && !!st[1];
  const hint = document.createElement('p');
  hint.className = 'dlg-note';
  hint.textContent = ready
    ? 'التهيئة مسموحة: الأسماء وقاعدة البيانات اتصدّروا.'
    : 'التهيئة مسموحة بعد تصدير ملف الأسماء ونسخة من قاعدة البيانات.';
  box.appendChild(hint);

  const row3 = document.createElement('div');
  row3.className = 'dialog-actions';
  row3.appendChild(
    settingsButton('تهيئة البرنامج (مسح كل البيانات)', 'danger', () => settingsRun('db_reset', true), !ready)
  );
  box.appendChild(row3);

  if (message) {
    const ok = document.createElement('p');
    ok.className = 'dlg-note';
    ok.textContent = message;
    box.appendChild(ok);
  }

  const row4 = document.createElement('div');
  row4.className = 'dialog-actions';
  row4.appendChild(settingsButton('إغلاق', 'primary', () => closeDialog()));
  box.appendChild(row4);

  el('backdrop').hidden = false;
}
