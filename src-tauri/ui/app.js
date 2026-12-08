// سهل — واجهة سطح المكتب (Tauri). التبويب الأول: الأصناف والحسابات والخزائن.
// كل المنطق والحفظ في sahl_core عبر أوامر Tauri؛ الملف ده عرض وتفاعل فقط.

const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args || {});

const KINDS = [
  { kind: 'persons', title: 'الأشخاص', list: 'persons', placeholder: 'اسم الشخص' },
  { kind: 'treasuries', title: 'الخزائن', list: 'treasuries', placeholder: 'اسم الخزينة' },
  { kind: 'accounts', title: 'الحسابات', list: 'accounts', placeholder: 'اسم الحساب' },
  { kind: 'items', title: 'الأصناف', list: 'items', placeholder: 'اسم الصنف' },
];

const state = { lists: null, dragging: null };

const el = (id) => document.getElementById(id);

function setStatus(text, isError) {
  const box = el('status');
  box.textContent = text || '';
  box.classList.toggle('error', !!isError);
}

function showError(err) {
  const text = typeof err === 'string' ? err : (err && err.message) || String(err);
  setStatus(text, true);
}

async function refresh() {
  try {
    state.lists = await invoke('lists');
    render();
  } catch (err) {
    showError(err);
  }
}

// ====================== العرض ======================

function render() {
  const root = el('columns');
  root.textContent = '';
  KINDS.forEach((cfg) => root.appendChild(renderColumn(cfg)));
}

function renderColumn(cfg) {
  const items = (state.lists && state.lists[cfg.list]) || [];
  const col = document.createElement('section');
  col.className = 'col';
  col.dataset.kind = cfg.kind;

  const head = document.createElement('div');
  head.className = 'col-head';
  const title = document.createElement('span');
  title.className = 'col-title';
  title.textContent = cfg.title;
  const count = document.createElement('span');
  count.className = 'col-count';
  count.textContent = String(items.length);
  head.append(title, count);

  const body = document.createElement('div');
  body.className = 'col-body';
  items.forEach((item, index) => body.appendChild(renderRow(cfg, item, index)));

  const add = document.createElement('div');
  add.className = 'addrow';
  const input = document.createElement('input');
  input.type = 'text';
  input.placeholder = cfg.placeholder;
  input.dataset.kind = cfg.kind;
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.textContent = 'إضافة';
  const submit = () => addEntry(cfg.kind, input);
  btn.addEventListener('click', submit);
  input.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') submit();
  });
  add.append(input, btn);

  col.append(head, body, add);
  return col;
}

function renderRow(cfg, item, index) {
  const row = document.createElement('div');
  row.className = 'row';
  row.draggable = true;
  row.dataset.kind = cfg.kind;
  row.dataset.index = String(index);

  const num = document.createElement('span');
  num.className = 'num';
  num.textContent = String(index + 1);

  const name = document.createElement('span');
  name.className = 'name';
  name.textContent = item.name;

  row.append(num, name);

  if (cfg.kind === 'items' && item.service) {
    const b = document.createElement('span');
    b.className = 'badge grey';
    b.textContent = 'خدمي';
    row.appendChild(b);
  }
  if (cfg.kind === 'accounts' && item.subs && item.subs.length) {
    const b = document.createElement('span');
    b.className = 'badge';
    b.textContent = item.subs.length + ' فرعي';
    row.appendChild(b);
  }
  if (cfg.kind === 'persons') {
    const roles = [];
    if (item.supplier) roles.push('مورد');
    if (item.customer) roles.push('عميل');
    if (item.employee) roles.push('موظف');
    if (roles.length) {
      const b = document.createElement('span');
      b.className = 'badge';
      b.textContent = roles.join(' · ');
      row.appendChild(b);
    }
  }

  row.addEventListener('click', () => openDialog(cfg.kind, index));
  row.addEventListener('dragstart', (e) => {
    state.dragging = { kind: cfg.kind, index };
    row.classList.add('dragging');
    el('trash').hidden = false;
    e.dataTransfer.effectAllowed = 'move';
    e.dataTransfer.setData('text/plain', cfg.kind + ':' + index);
  });
  row.addEventListener('dragend', () => {
    row.classList.remove('dragging');
    resetDrag();
  });
  row.addEventListener('dragover', (e) => {
    if (!state.dragging || state.dragging.kind !== cfg.kind) return;
    e.preventDefault();
    row.classList.add('drop-target');
  });
  row.addEventListener('dragleave', () => row.classList.remove('drop-target'));
  row.addEventListener('drop', (e) => {
    e.preventDefault();
    row.classList.remove('drop-target');
    if (!state.dragging || state.dragging.kind !== cfg.kind) return;
    const from = state.dragging.index;
    if (from !== index) reorder(cfg.kind, from, index);
  });

  return row;
}

// ====================== العمليات ======================

async function addEntry(kind, input) {
  const name = input.value.trim();
  if (!name) {
    setStatus('اكتب اسمًا أولًا', true);
    input.focus();
    return;
  }
  try {
    state.lists = await invoke('add_entry', { kind, name });
    input.value = '';
    setStatus('تمت الإضافة');
    render();
    const again = document.querySelector('.addrow input[data-kind="' + kind + '"]');
    if (again) again.focus();
  } catch (err) {
    showError(err);
  }
}

async function reorder(kind, from, to) {
  resetDrag();
  try {
    state.lists = await invoke('reorder_entry', { kind, from, to });
    setStatus('تم تغيير الترتيب');
    render();
  } catch (err) {
    showError(err);
  }
}

async function remove(kind, index) {
  resetDrag();
  try {
    state.lists = await invoke('delete_entry', { kind, index });
    setStatus('تم الحذف');
    render();
  } catch (err) {
    showError(err);
  }
}

// ====================== نافذة التعديل ======================

function openDialog(kind, index) {
  const list = state.lists[kind === 'items' ? 'items' : kind === 'accounts' ? 'accounts' : 'persons'];
  const item = list[index];
  if (!item) return;
  if (kind === 'treasuries') {
    openTreasuryDialog(item, index);
    return;
  }
  if (kind === 'persons') {
    openPersonDialog(item, index);
    return;
  }
  if (kind === 'items') {
    openItemDialog(item, index);
    return;
  }
  openAccountDialog(item, index);
}

function dialogShell(title) {
  const box = el('dialog');
  box.textContent = '';
  const h = document.createElement('h2');
  h.textContent = title;
  const err = document.createElement('div');
  err.className = 'dialog-error';
  const actions = document.createElement('div');
  actions.className = 'dialog-actions';
  box.append(h, err, actions);
  el('backdrop').hidden = false;
  return { box, err, actions };
}

function closeDialog() {
  el('backdrop').hidden = true;
  el('dialog').textContent = '';
}

function field(labelText, value) {
  const wrap = document.createElement('div');
  wrap.className = 'field';
  const label = document.createElement('label');
  label.textContent = labelText;
  const input = document.createElement('input');
  input.type = 'text';
  input.value = value || '';
  wrap.append(label, input);
  return { wrap, input };
}

function check(labelText, checked) {
  const wrap = document.createElement('label');
  const box = document.createElement('input');
  box.type = 'checkbox';
  box.checked = !!checked;
  const span = document.createElement('span');
  span.textContent = labelText;
  wrap.append(box, span);
  return { wrap, box };
}

function button(text, cls, onClick) {
  const b = document.createElement('button');
  b.type = 'button';
  b.textContent = text;
  if (cls) b.className = cls;
  b.addEventListener('click', onClick);
  return b;
}

function openTreasuryDialog(item, index) {
  const { box, err, actions } = dialogShell('بيانات الخزينة');
  const name = field('اسم الخزينة', item.name);
  box.insertBefore(name.wrap, err.nextSibling);

  actions.append(
    button('حذف الخزينة', 'danger', async () => {
      if (!confirm('حذف «' + item.name + '»؟')) return;
      await remove('treasuries', index);
      closeDialog();
    }),
    button('إلغاء', '', closeDialog),
    button('حفظ', 'primary', async () => {
      try {
        state.lists = await invoke('rename_entry', { kind: 'treasuries', index, name: name.input.value });
        setStatus('تم الحفظ');
        closeDialog();
        render();
      } catch (e) {
        err.textContent = typeof e === 'string' ? e : e.message;
      }
    })
  );
  name.input.focus();
}

function openPersonDialog(item, index) {
  const { box, err, actions } = dialogShell('بيانات الشخص');
  const name = field('اسم الشخص', item.name);
  const roles = document.createElement('div');
  roles.className = 'checks';
  const supplier = check('مورد', item.supplier);
  const customer = check('عميل', item.customer);
  const employee = check('موظف', item.employee);
  roles.append(supplier.wrap, customer.wrap, employee.wrap);
  const rolesField = document.createElement('div');
  rolesField.className = 'field';
  const rolesLabel = document.createElement('label');
  rolesLabel.textContent = 'الصفات';
  rolesField.append(rolesLabel, roles);
  box.insertBefore(name.wrap, err.nextSibling);
  box.insertBefore(rolesField, err.nextSibling);

  actions.append(
    button('حذف الشخص', 'danger', async () => {
      if (!confirm('حذف «' + item.name + '»؟')) return;
      await remove('persons', index);
      closeDialog();
    }),
    button('إلغاء', '', closeDialog),
    button('حفظ', 'primary', async () => {
      try {
        state.lists = await invoke('save_person', {
          id: item.id,
          name: name.input.value,
          supplier: supplier.box.checked,
          customer: customer.box.checked,
          employee: employee.box.checked,
        });
        setStatus('تم الحفظ');
        closeDialog();
        render();
      } catch (e) {
        err.textContent = typeof e === 'string' ? e : e.message;
      }
    })
  );
  name.input.focus();
}

function openItemDialog(item, index) {
  const { box, err, actions } = dialogShell('بيانات الصنف');
  const name = field('اسم الصنف', item.name);
  const service = check('صنف خدمي (بدون كمية، خارج تقرير المخزن)', item.service);
  const serviceField = document.createElement('div');
  serviceField.className = 'field';
  serviceField.append(service.wrap);
  box.insertBefore(name.wrap, err.nextSibling);
  box.insertBefore(serviceField, err.nextSibling);

  actions.append(
    button('حذف الصنف', 'danger', async () => {
      if (!confirm('حذف «' + item.name + '»؟')) return;
      await remove('items', index);
      closeDialog();
    }),
    button('إلغاء', '', closeDialog),
    button('حفظ', 'primary', async () => {
      try {
        state.lists = await invoke('save_item', {
          id: item.id,
          name: name.input.value,
          service: service.box.checked,
        });
        setStatus('تم الحفظ');
        closeDialog();
        render();
      } catch (e) {
        err.textContent = typeof e === 'string' ? e : e.message;
      }
    })
  );
  name.input.focus();
}

function openAccountDialog(item, index) {
  const { box, err, actions } = dialogShell('بيانات الحساب');
  const name = field('اسم الحساب', item.name);
  box.insertBefore(name.wrap, err.nextSibling);

  const subsBox = document.createElement('div');
  subsBox.className = 'subs';
  const head = document.createElement('div');
  head.className = 'subs-head';
  const renderSubs = () => {
    const acc = state.lists.accounts[index];
    head.textContent = 'الحسابات الفرعية: ' + ((acc && acc.subs.length) || 0);
    subsBox.textContent = '';
    subsBox.appendChild(head);
    ((acc && acc.subs) || []).forEach((sub, i) => {
      const row = document.createElement('div');
      row.className = 'sub';
      const nm = document.createElement('span');
      nm.className = 'name';
      nm.textContent = sub.name;
      const up = button('▲', '', async () => {
        if (i === 0) return;
        await subOp('reorder_sub', { account: index, from: i, to: i - 1 });
        renderSubs();
      });
      const down = button('▼', '', async () => {
        const acc2 = state.lists.accounts[index];
        if (i >= acc2.subs.length - 1) return;
        await subOp('reorder_sub', { account: index, from: i, to: i + 1 });
        renderSubs();
      });
      const ren = button('تعديل', '', async () => {
        const next = prompt('الاسم الجديد', sub.name);
        if (next === null) return;
        await subOp('rename_sub', { account: index, sub: i, name: next });
        renderSubs();
      });
      const del = button('حذف', 'danger', async () => {
        if (!confirm('حذف «' + sub.name + '»؟')) return;
        await subOp('delete_sub', { account: index, sub: i });
        renderSubs();
      });
      row.append(nm, up, down, ren, del);
      subsBox.appendChild(row);
    });
    const add = document.createElement('div');
    add.className = 'subs-add';
    const input = document.createElement('input');
    input.type = 'text';
    input.placeholder = 'اسم الحساب الفرعي';
    const btn = button('إضافة', '', async () => {
      const v = input.value.trim();
      if (!v) return;
      await subOp('add_sub', { account: index, name: v });
      input.value = '';
      renderSubs();
    });
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') btn.click();
    });
    add.append(input, btn);
    subsBox.appendChild(add);
  };
  renderSubs();
  box.insertBefore(subsBox, err.nextSibling);

  actions.append(
    button('حذف الحساب', 'danger', async () => {
      if (!confirm('حذف «' + item.name + '»؟')) return;
      await remove('accounts', index);
      closeDialog();
    }),
    button('إلغاء', '', closeDialog),
    button('حفظ', 'primary', async () => {
      try {
        state.lists = await invoke('rename_entry', { kind: 'accounts', index, name: name.input.value });
        setStatus('تم الحفظ');
        closeDialog();
        render();
      } catch (e) {
        err.textContent = typeof e === 'string' ? e : e.message;
      }
    })
  );
  name.input.focus();
}

async function subOp(cmd, args) {
  try {
    state.lists = await invoke(cmd, args);
    setStatus('تم التحديث');
    render();
  } catch (err) {
    showError(err);
  }
}

// ====================== سلة الحذف ======================

function resetDrag() {
  state.dragging = null;
  const tr = el('trash');
  tr.hidden = true;
  tr.classList.remove('hot');
  el('trash-text').textContent = 'اسحب العنصر إلى هنا للحذف';
  document.querySelectorAll('.row.dragging, .row.drop-target').forEach((r) => {
    r.classList.remove('dragging');
    r.classList.remove('drop-target');
  });
}

(function wireTrash() {
  const trash = el('trash');
  trash.addEventListener('dragover', (e) => {
    if (!state.dragging) return;
    e.preventDefault();
    trash.classList.add('hot');
    el('trash-text').textContent = 'اترك العنصر ليتم حذفه';
  });
  trash.addEventListener('dragleave', () => {
    trash.classList.remove('hot');
    el('trash-text').textContent = 'اسحب العنصر إلى هنا للحذف';
  });
  trash.addEventListener('drop', async (e) => {
    e.preventDefault();
    trash.classList.remove('hot');
    el('trash-text').textContent = 'اسحب العنصر إلى هنا للحذف';
    if (!state.dragging) return;
    const { kind, index } = state.dragging;
    await remove(kind, index);
  });
})();

el('backdrop').addEventListener('click', (e) => {
  if (e.target === el('backdrop')) closeDialog();
});

// ====================== نسخة احتياطية / استعادة ======================

async function reloadAll() {
  await refresh();
  const active = document.querySelector('.tab.active');
  if (active && active.dataset.tab !== undefined) await showTab(Number(active.dataset.tab));
}

el('db-export').addEventListener('click', async () => {
  try {
    const msg = await invoke('db_export');
    setStatus(msg || '');
  } catch (e) {
    showError(e);
  }
});

el('db-import').addEventListener('click', async () => {
  try {
    const msg = await invoke('db_import');
    if (msg) {
      await reloadAll();
      setStatus(msg);
    }
  } catch (e) {
    showError(e);
  }
});


el('settings').addEventListener('click', () => openSettings());

// ====================== الكليك اليمين وتحديد النص ======================
// الكليك اليمين بيظهر بس جوه الحقول اللي بتتقبل كتابة (زي خانة النص).
// أي حتة تانية في البرنامج: مفيش قائمة، ومفيش تحديد نص.

const TEXT_INPUT_TYPES = [
  'text', 'number', 'search', 'tel', 'url', 'email',
  'password', 'date', 'time', 'datetime-local', 'month', 'week',
];

function isEditableTarget(target) {
  if (!target || target.nodeType !== 1) return false;
  if (target.isContentEditable) return true;
  const tag = target.tagName;
  if (tag === 'TEXTAREA') return true;
  if (tag === 'INPUT') {
    const type = (target.getAttribute('type') || 'text').toLowerCase();
    return TEXT_INPUT_TYPES.indexOf(type) >= 0;
  }
  return false;
}

document.addEventListener('contextmenu', (e) => {
  if (isEditableTarget(e.target)) return; // الحقل: نسيب القائمة تظهر
  e.preventDefault();
});


refresh();
