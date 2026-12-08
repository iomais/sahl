// سهل — التبويب الثالث: الخزينة (كشف الحركة).
// الحسابات في sahl_core؛ الملف ده عرض وتفاعل فقط.

const stState = { dto: null, lists: null };

function stFill() {
  const sel = el('st-treasury');
  const keep = sel.value;
  sel.textContent = '';
  const all = document.createElement('option');
  all.value = '0';
  all.textContent = 'كل الخزائن';
  sel.appendChild(all);
  (stState.lists.treasuries || []).forEach((t) => {
    const o = document.createElement('option');
    o.value = String(t.id);
    o.textContent = t.name;
    sel.appendChild(o);
  });
  const other = document.createElement('option');
  other.value = '4294967295';
  other.textContent = 'أخرى (حسابات وموظفين)';
  sel.appendChild(other);
  if (keep) sel.value = keep;
}

function stDefaults() {
  const today = new Date();
  const y = today.getFullYear();
  const m = String(today.getMonth() + 1).padStart(2, '0');
  const d = String(today.getDate()).padStart(2, '0');
  if (!el('st-from').value) el('st-from').value = y + '-' + m + '-01';
  if (!el('st-to').value) el('st-to').value = y + '-' + m + '-' + d;
}

async function openTreasury() {
  try {
    stState.lists = await invoke('lists');
    stFill();
    stDefaults();
    await loadStatement();
  } catch (e) {
    showError(e);
  }
}

async function loadStatement() {
  const tid = Number(el('st-treasury').value || 0);
  const from = el('st-from').value.trim();
  const to = el('st-to').value.trim();
  try {
    const dto = await invoke('statement', { tid, from, to });
    renderStatement(dto);
    setStatus('');
  } catch (e) {
    showError(e);
  }
}

function renderStatement(dto) {
  stState.dto = dto;
  el('st-from').value = dto.from;
  el('st-to').value = dto.to;
  // الرصيد بيتكتب في عنصر LTR معزول عشان السالب يظهر صح (-36,450)
  const summary = el('st-summary');
  summary.textContent = '';
  const parts = String(dto.summary || '').split('الرصيد الختامي:');
  const head = document.createElement('span');
  head.textContent = parts[0] || '';
  summary.appendChild(head);
  if (parts.length > 1) {
    const label = document.createElement('span');
    label.textContent = 'الرصيد الختامي: ';
    const num = document.createElement('bdi');
    num.setAttribute('dir', 'ltr');
    num.textContent = parts[1].trim();
    summary.append(label, num);
  }
  const body = el('st-rows');
  body.textContent = '';
  dto.rows.forEach((r) => {
    const tr = document.createElement('tr');
    const isOpening = r.inv === -1 && r.tx === -1;
    if (isOpening) tr.className = 'opening';
    const cells = [String(r.serial), r.date, r.movement, r.account, r.notes, r.income, r.outgo, r.balance];
    cells.forEach((value, i) => {
      const td = document.createElement('td');
      td.textContent = value || '';
      if (i === 0 || i >= 5) {
        td.className = 'c-num';
        if (String(value || '').indexOf('-') >= 0) td.className = 'c-num neg';
      }
      else if (i === 1) td.className = 'c-date';
      else if (i === 2) td.className = 'c-item';
      else if (i === 4) td.className = 'c-notes';
      tr.appendChild(td);
    });
    if (r.tx !== -1) {
      tr.classList.add('clickable');
      tr.addEventListener('click', () => openTxRow(r.tx));
    }
    body.appendChild(tr);
  });
  el('st-empty').hidden = dto.rows.length > 1;
}

el('st-show').addEventListener('click', loadStatement);
el('st-export').addEventListener('click', async () => {
  try {
    const msg = await invoke('export_statement_xlsx', {
      tid: Number(el('st-treasury').value || 0),
      from: el('st-from').value.trim(),
      to: el('st-to').value.trim(),
    });
    setStatus(msg || '');
  } catch (e) {
    showError(e);
  }
});
el('st-treasury').addEventListener('change', loadStatement);
['st-from', 'st-to'].forEach((id) => el(id).addEventListener('change', loadStatement));

// ====================== حركات الخزينة ======================

function txFieldSelect(labelText, options, value) {
  const wrap = document.createElement('div');
  wrap.className = 'field';
  const label = document.createElement('label');
  label.textContent = labelText;
  const sel = document.createElement('select');
  options.forEach((o) => {
    const opt = document.createElement('option');
    opt.value = o.key;
    opt.textContent = o.text;
    sel.appendChild(opt);
  });
  if (value) sel.value = value;
  wrap.append(label, sel);
  return { wrap, input: sel };
}

async function openTxRow(no) {
  try {
    const d = await invoke('tx_detail', { no });
    if (!d) return setStatus('الحركة غير موجودة', true);
    if (d.kind === 'add') await txAddDialog(d);
    else await txTransferDialog(d);
  } catch (e) {
    showError(e);
  }
}

async function txAddDialog(existing) {
  const def = existing || (await invoke('tx_defaults'));
  const { box, err, actions } = dialogShell(existing ? 'تعديل إضافة للبنك' : 'إضافة مبلغ للبنك');
  const date = field('التاريخ', existing ? existing.date : def.date);
  const amount = field('المبلغ', existing ? existing.amount_text : '');
  const notes = field('ملاحظات', existing ? existing.notes : '');
  const note = document.createElement('div');
  note.className = 'dialog-note';
  note.textContent = 'بتتضاف على «' + (def.bank || 'خزينة البنك') + '»';
  const frag = document.createDocumentFragment();
  frag.append(date.wrap, amount.wrap, notes.wrap, note);
  box.insertBefore(frag, err.nextSibling);

  const doDelete = async () => {
    if (!existing) return;
    if (!confirm('حذف الحركة؟')) return;
    try {
      await invoke('tx_delete', { no: existing.no });
      closeDialog();
      await loadStatement();
      setStatus('تم حذف الحركة');
    } catch (e) {
      err.textContent = typeof e === 'string' ? e : e.message;
    }
  };

  if (existing) actions.append(button('حذف الحركة', 'danger', doDelete));
  actions.append(
    button('إلغاء', '', closeDialog),
    button('حفظ', 'primary', async () => {
      try {
        const msg = await invoke('tx_save_add', {
          cur: existing ? existing.no : null,
          date: date.input.value,
          amount: amount.input.value,
          notes: notes.input.value,
        });
        closeDialog();
        await loadStatement();
        setStatus(msg);
      } catch (e) {
        err.textContent = typeof e === 'string' ? e : e.message;
      }
    })
  );
  amount.input.focus();
}

async function txTransferDialog(existing) {
  const [options, def] = await Promise.all([invoke('tx_options'), invoke('tx_defaults')]);
  const { box, err, actions } = dialogShell(existing ? 'تعديل تحويل' : 'تحويل');
  const from = txFieldSelect('من', options, existing ? existing.from_key : options[0] && options[0].key);
  const to = txFieldSelect('إلى', options, existing ? existing.to_key : options[1] && options[1].key);
  const date = field('التاريخ', existing ? existing.date : def.date);
  const amount = field('المبلغ', existing ? existing.amount_text : '');
  const notes = field('ملاحظات', existing ? existing.notes : '');
  const frag = document.createDocumentFragment();
  frag.append(from.wrap, to.wrap, date.wrap, amount.wrap, notes.wrap);
  box.insertBefore(frag, err.nextSibling);

  if (existing) {
    actions.append(
      button('حذف الحركة', 'danger', async () => {
        if (!confirm('حذف الحركة؟')) return;
        try {
          await invoke('tx_delete', { no: existing.no });
          closeDialog();
          await loadStatement();
          setStatus('تم حذف الحركة');
        } catch (e) {
          err.textContent = typeof e === 'string' ? e : e.message;
        }
      })
    );
  }
  actions.append(
    button('إلغاء', '', closeDialog),
    button('حفظ', 'primary', async () => {
      try {
        const msg = await invoke('tx_save_transfer', {
          cur: existing ? existing.no : null,
          from: from.input.value,
          to: to.input.value,
          date: date.input.value,
          amount: amount.input.value,
          notes: notes.input.value,
        });
        closeDialog();
        await loadStatement();
        setStatus(msg);
      } catch (e) {
        err.textContent = typeof e === 'string' ? e : e.message;
      }
    })
  );
  amount.input.focus();
}

el('tx-add').addEventListener('click', () => txAddDialog(null).catch(showError));
el('tx-transfer').addEventListener('click', () => txTransferDialog(null).catch(showError));
