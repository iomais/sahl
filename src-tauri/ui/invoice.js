// سهل — التبويب الثاني: فاتورة الشراء (ونفس الشاشة بتخدم فاتورة البيع لاحقًا).
// كل الحسابات والحفظ في sahl_core عبر أوامر Tauri؛ الملف ده عرض وتفاعل فقط.

const invState = { view: null, lists: null, kind: 0 };

function fmtQty(x) {
  const n = Number(x || 0);
  const s = Math.abs(n).toFixed(3).replace(/\.?0+$/, '');
  return (n < 0 ? '-' : '') + s;
}

function noneOption(text) {
  const o = document.createElement('option');
  o.value = '0';
  o.textContent = text;
  return o;
}

// ====================== قوائم الاختيار ======================

function fillSubs() {
  const sub = el('inv-sub');
  sub.textContent = '';
  sub.appendChild(noneOption('— بدون —'));
  const accId = Number(el('inv-account').value);
  const acc = (invState.lists.accounts || []).find((a) => a.id === accId);
  (acc ? acc.subs : []).forEach((s) => {
    const o = document.createElement('option');
    o.value = String(s.id);
    o.textContent = s.name;
    sub.appendChild(o);
  });
  sub.disabled = !acc || acc.subs.length === 0;
}

function fillHeaderSelects() {
  const L = invState.lists;
  const acc = el('inv-account');
  const tr = el('inv-treasury');
  const pick = el('add-pick');
  acc.textContent = '';
  tr.textContent = '';
  pick.textContent = '';

  acc.appendChild(noneOption('— اختر الحساب —'));
  (L.accounts || []).forEach((a) => {
    const o = document.createElement('option');
    o.value = String(a.id);
    o.textContent = a.name;
    acc.appendChild(o);
  });

  tr.appendChild(noneOption('— اختر الخزينة —'));
  (L.treasuries || []).forEach((t) => {
    const o = document.createElement('option');
    o.value = String(t.id);
    o.textContent = t.name;
    tr.appendChild(o);
  });

  pick.appendChild(noneOption('— اختر الصنف —'));
  (L.items || []).forEach((i) => {
    const o = document.createElement('option');
    o.value = String(i.id);
    o.textContent = (i.index + 1) + ' — ' + i.name + (i.service ? ' (خدمي)' : '');
    pick.appendChild(o);
  });
}

// ====================== عرض الفاتورة ======================

function renderInvoice(v) {
  invState.view = v;
  el('inv-no').value = String(v.no);
  el('inv-date').value = v.date;
  el('inv-account').value = v.account ? String(v.account) : '0';
  fillSubs();
  el('inv-sub').value = v.sub ? String(v.sub) : '0';
  el('inv-treasury').value = v.treasury ? String(v.treasury) : '0';
  el('inv-notes').value = v.notes || '';
  el('inv-pos').textContent = v.count ? v.pos + ' / ' + v.count : '—';
  el('inv-saved').hidden = !v.saved;
  el('inv-total').textContent = v.total_text || '0';
  el('inv-undo').disabled = !v.can_undo;
  el('inv-save').disabled = v.saved || v.lines.length === 0;

  const body = el('inv-lines');
  body.textContent = '';
  v.lines.forEach((l) => {
    const tr = document.createElement('tr');
    tr.className = 'line';
    const cells = [
      String(l.row + 1),
      l.name,
      l.qty_text,
      l.price_text,
      l.total_text,
      l.service ? '—' : fmtQty(l.stock),
    ];
    cells.forEach((text, i) => {
      const td = document.createElement('td');
      td.textContent = text;
      if (i === 1) td.className = 'c-item';
      if (i >= 2) td.className = 'c-num';
      tr.appendChild(td);
    });
    tr.addEventListener('click', () => openLineDialog(l));
    body.appendChild(tr);
  });
  el('inv-empty').hidden = v.lines.length > 0;
}

// ====================== الترويسة ======================

async function saveHeader() {
  if (!invState.view) return;
  try {
    const v = await invoke('inv_set_header', {
      date: el('inv-date').value,
      account: Number(el('inv-account').value),
      sub: Number(el('inv-sub').value),
      treasury: Number(el('inv-treasury').value),
      notes: el('inv-notes').value,
    });
    renderInvoice(v);
    setStatus('تم الحفظ');
  } catch (e) {
    showError(e);
  }
}

// ====================== إضافة صنف ======================

async function pickItem(id) {
  el('add-pick').value = String(id);
  if (!id) {
    el('add-code').value = '';
    return;
  }
  try {
    const info = await invoke('item_info', { item: id });
    if (!info) return;
    el('add-code').value = String(info.code);
    if (invState.view && invState.view.kind === 0 && info.last_price != null && !el('add-price').value.trim()) {
      el('add-price').value = info.price_text;
    }
    setStatus(
      info.name + (info.service ? ' — صنف خدمي' : ' — المتاح في المخزن: ' + fmtQty(info.available))
    );
  } catch (e) {
    showError(e);
  }
}

async function addLine() {
  const id = Number(el('add-pick').value);
  if (!id) {
    setStatus('اختر الصنف أولاً (اكتب الكود أو اختاره من القائمة)', true);
    el('add-code').focus();
    return;
  }
  const qty = el('add-qty').value.trim();
  const price = el('add-price').value.trim();
  if (!qty) {
    setStatus('اكتب الكمية', true);
    el('add-qty').focus();
    return;
  }
  try {
    const v = await invoke('inv_add_line', { item: id, qty, price });
    renderInvoice(v);
    el('add-qty').value = '';
    el('add-price').value = '';
    el('add-code').value = '';
    el('add-pick').value = '0';
    setStatus('تمت إضافة الصنف');
    el('add-code').focus();
  } catch (e) {
    showError(e);
  }
}

// الكود اللي بيكتبه: 1 = أول صنف في القائمة
async function codeTyped() {
  const code = Number(el('add-code').value.trim());
  if (!code) return;
  const item = (invState.lists.items || []).find((i) => i.index === code - 1);
  if (!item) {
    setStatus('مفيش صنف بالكود ده', true);
    return;
  }
  if (String(el('add-pick').value) !== String(item.id)) await pickItem(item.id);
}

// ====================== نافذة تعديل صنف ======================

function openLineDialog(l) {
  const { box, err, actions } = dialogShell('تعديل الصنف: ' + l.name);
  const qty = field('الكمية', l.qty_text);
  const price = field('السعر', l.price_text);
  const note = document.createElement('div');
  note.className = 'dialog-note';
  note.textContent = l.service ? 'صنف خدمي (مش بيتحسب في المخزن)' : 'المخزون الحالي: ' + fmtQty(l.stock);
  const frag = document.createDocumentFragment();
  frag.append(qty.wrap, price.wrap, note);
  box.insertBefore(frag, err.nextSibling);

  actions.append(
    button('حذف الصنف', 'danger', async () => {
      try {
        renderInvoice(await invoke('inv_delete_line', { row: l.row }));
        closeDialog();
        setStatus('تم حذف الصنف');
      } catch (e) {
        err.textContent = typeof e === 'string' ? e : e.message;
      }
    }),
    button('إلغاء', '', closeDialog),
    button('حفظ', 'primary', async () => {
      try {
        renderInvoice(
          await invoke('inv_edit_line', { row: l.row, qty: qty.input.value, price: price.input.value })
        );
        closeDialog();
        setStatus('تم التعديل');
      } catch (e) {
        err.textContent = typeof e === 'string' ? e : e.message;
      }
    })
  );
  qty.input.focus();
}

// ====================== أزرار الفاتورة ======================

async function invSave() {
  try {
    renderInvoice(await invoke('inv_save'));
    setStatus('تم حفظ الفاتورة');
  } catch (e) {
    showError(e);
  }
}

async function invDelete() {
  const v = invState.view;
  if (!v) return;
  if (!confirm('حذف الفاتورة رقم ' + v.no + '؟')) return;
  try {
    renderInvoice(await invoke('inv_delete'));
    setStatus('تم حذف الفاتورة');
  } catch (e) {
    showError(e);
  }
}

async function invUndo() {
  try {
    renderInvoice(await invoke('inv_undo'));
    setStatus('تم التراجع');
  } catch (e) {
    showError(e);
  }
}

async function invGo(dir) {
  try {
    renderInvoice(await invoke('inv_go', { dir }));
    setStatus('');
  } catch (e) {
    showError(e);
  }
}

// ====================== التبويبات ======================

async function openInvoice(kind) {
  try {
    invState.lists = await invoke('lists');
    fillHeaderSelects();
    const v = await invoke('inv_switch_kind', { kind });
    invState.kind = kind;
    renderInvoice(v);
  } catch (e) {
    showError(e);
  }
}

async function showTab(n) {
  const isInvoice = n === 1 || n === 4;
  document.querySelectorAll('.tab').forEach((b) => {
    if (b.dataset.tab !== undefined) b.classList.toggle('active', b.dataset.tab === String(n));
  });
  el('columns').hidden = n !== 0;
  el('view-invoice').hidden = !isInvoice;
  el('view-treasury').hidden = n !== 2;
  el('view-stock').hidden = n !== 3;
  el('view-recon').hidden = n !== 5;
  el('hint').textContent = isInvoice
    ? 'اضغط على أي صنف في الجدول لتعديل كميته أو سعره • الكود = ترتيب الصنف في تبويب الأصناف'
    : n === 2
      ? 'اختار الخزينة والفترة • «كل الخزائن» بيجمع كل الحركات • «أخرى» للحسابات والموظفين'
      : n === 3
        ? 'اختار الفترة: الرصيد السابق + مشتريات − مبيعات = الرصيد الحالي (من الفواتير المحفوظة)'
        : n === 5
          ? 'علّم الحسابات اللي تدخل في المطابقة • اكتب البنوك والنقدية الفعلية • الصافي لازم يكون صفر'
          : 'اسحب العنصر لتغيير ترتيبه أو إلى السلة لحذفه • اضغط على صنف أو حساب أو شخص لتعديله';
  setStatus('');
  if (isInvoice) await openInvoice(n === 4 ? 1 : 0);
  if (n === 2) await openTreasury();
  if (n === 3) await openStock();
  if (n === 5) await openRecon();
}

// ====================== الربط ======================

document.querySelectorAll('.tab').forEach((b) => {
  b.addEventListener('click', () => {
    if (b.disabled || b.dataset.tab === undefined) return;
    showTab(Number(b.dataset.tab));
  });
});

el('inv-account').addEventListener('change', () => {
  fillSubs();
  saveHeader();
});
['inv-sub', 'inv-treasury'].forEach((id) => el(id).addEventListener('change', saveHeader));
el('inv-date').addEventListener('change', saveHeader);
el('inv-notes').addEventListener('change', saveHeader);

el('add-pick').addEventListener('change', () => pickItem(Number(el('add-pick').value)));
el('add-code').addEventListener('input', codeTyped);
el('add-code').addEventListener('keydown', (e) => {
  if (e.key === 'Enter') {
    e.preventDefault();
    el('add-qty').focus();
  }
});
['add-qty', 'add-price'].forEach((id) => {
  el(id).addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      addLine();
    }
  });
});
el('add-line').addEventListener('click', addLine);
el('inv-save').addEventListener('click', invSave);
el('inv-delete').addEventListener('click', invDelete);
el('inv-undo').addEventListener('click', invUndo);
document.querySelectorAll('.inv-nav [data-go]').forEach((b) => {
  b.addEventListener('click', () => invGo(Number(b.dataset.go)));
});
