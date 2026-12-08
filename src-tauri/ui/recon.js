// سهل — التبويب السادس: المركز المالي (مطابقة أرصدة البرنامج بالواقع).
// الحسابات في sahl_core؛ الملف ده عرض وتفاعل فقط.

const rcState = { view: null };

async function openRecon() {
  try {
    renderRecon(await invoke('recon_view'));
    setStatus('');
  } catch (e) {
    showError(e);
  }
}

function rcInput(value, cls) {
  const i = document.createElement('input');
  i.type = 'text';
  i.value = value || '';
  i.className = cls || '';
  return i;
}

function rcItemRow(grp, it) {
  const row = document.createElement('div');
  row.className = 'rc-item';
  const name = rcInput(it.name, 'rc-name');
  const amount = rcInput(it.amount_text, 'rc-amount');
  const del = document.createElement('button');
  del.type = 'button';
  del.className = 'rc-del';
  del.textContent = '✕';
  del.title = 'حذف';
  name.addEventListener('change', () => rcSave(grp, it.index, name.value, null));
  amount.addEventListener('change', () => rcSave(grp, it.index, null, amount.value));
  del.addEventListener('click', () => rcRemove(grp, it.index));
  row.append(name, amount, del);
  return row;
}

async function rcSave(grp, index, name, amount) {
  try {
    if (name !== null) renderRecon(await invoke('recon_set_name', { grp, index, name }));
    if (amount !== null) renderRecon(await invoke('recon_set_amount', { grp, index, amount }));
  } catch (e) {
    showError(e);
  }
}

async function rcRemove(grp, index) {
  try {
    renderRecon(await invoke('recon_remove', { grp, index }));
    setStatus('تم الحذف');
  } catch (e) {
    showError(e);
  }
}

async function rcField(which, value) {
  try {
    renderRecon(await invoke('recon_set_field', { which, value }));
  } catch (e) {
    showError(e);
  }
}

function renderRecon(v) {
  rcState.view = v;

  const subs = el('rc-subs');
  subs.textContent = '';
  v.subs.forEach((s) => {
    const row = document.createElement('label');
    row.className = 'rc-sub';
    const box = document.createElement('input');
    box.type = 'checkbox';
    box.checked = s.on;
    box.addEventListener('change', async () => {
      try {
        renderRecon(await invoke('recon_toggle', { index: s.index }));
      } catch (e) {
        showError(e);
      }
    });
    const text = document.createElement('span');
    text.className = 'rc-sub-name';
    text.textContent = s.text;
    const val = document.createElement('span');
    val.className = 'rc-sub-val';
    val.textContent = s.balance_text;
    if (s.balance < 0) val.className = 'rc-sub-val neg';
    row.append(box, text, val);
    subs.appendChild(row);
  });

  const extras = el('rc-extras');
  extras.textContent = '';
  v.extras.forEach((it) => extras.appendChild(rcItemRow(1, it)));

  const banks = el('rc-banks');
  banks.textContent = '';
  v.banks.forEach((it) => banks.appendChild(rcItemRow(2, it)));

  el('rc-dues').textContent = v.dues_text;
  el('rc-dues2').textContent = v.dues_text;
  el('rc-bank').textContent = v.bank_text;
  el('rc-total').textContent = v.total_text;
  el('rc-prog').textContent = v.prog_text;
  el('rc-net').textContent = v.net_text;
  el('rc-net-label').textContent = v.ok ? 'الصافي (لازم = 0) — مطابق' : 'الصافي (لازم = 0) — فيه فرق';
  el('rc-net-box').className = 'recon-total ' + (v.ok ? 'ok' : 'bad');

  if (document.activeElement !== el('rc-cash')) el('rc-cash').value = v.cash_text;
  if (document.activeElement !== el('rc-prog-bank')) el('rc-prog-bank').value = v.prog_bank_text;
  if (document.activeElement !== el('rc-prog-cash')) el('rc-prog-cash').value = v.prog_cash_text;
}

el('rc-cash').addEventListener('change', () => rcField(3, el('rc-cash').value));
el('rc-prog-bank').addEventListener('change', () => rcField(4, el('rc-prog-bank').value));
el('rc-prog-cash').addEventListener('change', () => rcField(5, el('rc-prog-cash').value));
el('rc-add-extra').addEventListener('click', async () => {
  try {
    renderRecon(await invoke('recon_add', { grp: 1 }));
  } catch (e) {
    showError(e);
  }
});
el('rc-add-bank').addEventListener('click', async () => {
  try {
    renderRecon(await invoke('recon_add', { grp: 2 }));
  } catch (e) {
    showError(e);
  }
});
