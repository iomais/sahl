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
    body.appendChild(tr);
  });
  el('st-empty').hidden = dto.rows.length > 1;
}

el('st-show').addEventListener('click', loadStatement);
el('st-treasury').addEventListener('change', loadStatement);
['st-from', 'st-to'].forEach((id) => el(id).addEventListener('change', loadStatement));
