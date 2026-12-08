// سهل — التبويب الرابع: حركة المخزن.
// الحسابات في sahl_core؛ الملف ده عرض وتفاعل فقط.

const skState = { dto: null };

function skDefaults() {
  const today = new Date();
  const y = today.getFullYear();
  const m = String(today.getMonth() + 1).padStart(2, '0');
  const d = String(today.getDate()).padStart(2, '0');
  if (!el('sk-from').value) el('sk-from').value = y + '-' + m + '-01';
  if (!el('sk-to').value) el('sk-to').value = y + '-' + m + '-' + d;
}

async function openStock() {
  skDefaults();
  await loadStock();
}

async function loadStock() {
  try {
    const dto = await invoke('stock_view', { from: el('sk-from').value.trim(), to: el('sk-to').value.trim() });
    renderStock(dto);
    setStatus('');
  } catch (e) {
    showError(e);
  }
}

function renderStock(dto) {
  skState.dto = dto;
  el('sk-from').value = dto.from;
  el('sk-to').value = dto.to;
  el('sk-summary').textContent = dto.summary || '';
  const body = el('sk-rows');
  body.textContent = '';
  dto.rows.forEach((r, i) => {
    const tr = document.createElement('tr');
    const cells = [String(i + 1), r.name, r.opening, r.purchases, r.sales, r.balance];
    cells.forEach((value, k) => {
      const td = document.createElement('td');
      td.textContent = value || '0';
      if (k === 0 || k >= 2) td.className = 'c-num';
      if (k === 1) td.className = 'c-item';
      if (String(value || '').indexOf('-') >= 0) td.className += ' neg';
      tr.appendChild(td);
    });
    body.appendChild(tr);
  });
  el('sk-empty').hidden = dto.rows.length > 0;
}

el('sk-show').addEventListener('click', loadStock);
el('sk-export').addEventListener('click', async () => {
  try {
    const msg = await invoke('export_stock_xlsx', {
      from: el('sk-from').value.trim(),
      to: el('sk-to').value.trim(),
    });
    setStatus(msg || '');
  } catch (e) {
    showError(e);
  }
});
['sk-from', 'sk-to'].forEach((id) => el(id).addEventListener('change', loadStock));
