/* 设置页通用 CRUD 引擎：列表 + 新增/编辑弹层 + 删除（409 友好提示） */

function initSettings(cfg) {
  const state = { rows: [], editing: null };

  const pageTitle = document.querySelector('.page-title');
  if (pageTitle && cfg.hint) {
    pageTitle.insertAdjacentHTML('beforeend', `<small>${FA.esc(cfg.hint)}</small>`);
  }

  const grid = document.getElementById('grid');
  const emptyBox = document.getElementById('empty');
  const addBtn = document.getElementById('addBtn');
  const dialog = document.getElementById('dlg');
  const form = document.getElementById('dlgForm');
  const dlgTitle = document.getElementById('dlgTitle');
  const dlgBody = document.getElementById('dlgBody');

  // 字段在特定类型下不适用（如储蓄类渠道的账单日/还款日）：展示「-」、弹层禁用并置空
  function isNA(field, row) {
    return !!(field.naWhen && row && field.naWhen.values.includes(row[field.naWhen.field]));
  }

  function cellText(field, row) {
    const raw = row[field.key];
    if (isNA(field, row)) return '<span style="color:#b6bfcd">-</span>';
    if (field.type === 'money') return `<span class="num">${FA.fen2yuan(raw)}</span>`;
    if (field.type === 'bool') {
      return raw ? '<span style="color:var(--ok)">✓</span>' : '<span style="color:#b6bfcd">—</span>';
    }
    return FA.esc(raw == null ? '' : raw);
  }

  // 列表列顺序可由 cfg.columns 指定（弹层内仍按 cfg.fields 顺序），未指定时与 fields 一致
  const cols = cfg.columns
    ? cfg.columns.map((k) => cfg.fields.find((f) => f.key === k)).filter(Boolean)
    : cfg.fields;

  function render() {
    const head = cols.map((f) => `<th class="${f.type === 'money' ? 'num' : ''}">${FA.esc(f.label)}</th>`).join('');
    grid.querySelector('thead').innerHTML = `<tr>${head}<th>操作</th></tr>`;
    const tbody = grid.querySelector('tbody');
    if (!state.rows.length) {
      tbody.innerHTML = '';
      grid.style.display = 'none';
      emptyBox.style.display = 'block';
      emptyBox.textContent = cfg.emptyText || '暂无数据，点击「新增」创建。';
      return;
    }
    grid.style.display = '';
    emptyBox.style.display = 'none';
    tbody.innerHTML = state.rows.map((row) => {
      const tds = cols
        .map((f) => `<td class="${f.type === 'money' ? 'num' : ''}">${cellText(f, row)}</td>`)
        .join('');
      return `<tr data-id="${row.id}">${tds}<td>
        <button class="link" data-act="edit">编辑</button>
        <button class="link danger" data-act="del">删除</button>
      </td></tr>`;
    }).join('');
  }

  function fieldInput(field, value) {
    const id = `f_${field.key}`;
    if (field.type === 'bool') {
      const labels = field.labels || ['启用', '停用'];
      if (value === undefined || value === null || value === '') value = 1;
      return `<select id="${id}">
        <option value="1"${value ? ' selected' : ''}>${FA.esc(labels[0])}</option>
        <option value="0"${value ? '' : ' selected'}>${FA.esc(labels[1])}</option>
      </select>`;
    }
    if (field.type === 'select') {
      const opts = field.options.map((o) =>
        `<option value="${FA.esc(o)}"${String(value || '') === String(o) ? ' selected' : ''}>${FA.esc(o)}</option>`
      ).join('');
      return `<select id="${id}">${opts}</select>`;
    }
    if (field.type === 'money') {
      const shown = value == null || value === '' ? '' : FA.fen2yuan(value).replace(/,/g, '');
      return `<input id="${id}" inputmode="decimal" value="${FA.esc(shown)}" placeholder="元，如 1200.00" />`;
    }
    if (field.type === 'number') {
      return `<input id="${id}" type="number" value="${FA.esc(value == null ? '' : value)}" />`;
    }
    return `<input id="${id}" value="${FA.esc(value == null ? '' : value)}" />`;
  }

  function applyNA(field) {
    const ctrl = document.getElementById(`f_${field.naWhen.field}`);
    const el = document.getElementById(`f_${field.key}`);
    if (!ctrl || !el) return;
    const na = !!(field.naWhen && field.naWhen.values.includes(ctrl.value));
    el.disabled = na;
    el.dataset.na = na ? '1' : '';
    if (na) {
      if (el.value) el.dataset.prev = el.value;
      el.value = '';
      if (el.tagName === 'INPUT') el.placeholder = '-';
    } else {
      if (el.tagName === 'INPUT' && el.placeholder === '-') el.placeholder = '';
      if (!el.value && el.dataset.prev) {
        el.value = el.dataset.prev;
        delete el.dataset.prev;
      }
    }
  }

  function bindNA() {
    for (const f of cfg.fields) {
      if (!f.naWhen) continue;
      const ctrl = document.getElementById(`f_${f.naWhen.field}`);
      if (!ctrl) continue;
      ctrl.addEventListener('change', () => applyNA(f));
      applyNA(f);
    }
  }

  function openDialog(row) {
    state.editing = row || null;
    dlgTitle.textContent = row ? `修改${cfg.entity}` : `新增${cfg.entity}`;
    dlgBody.innerHTML = cfg.fields.map((f) => {
      const fallback = f.type === 'bool' ? (f.default === undefined ? 1 : f.default) : f.default;
      const value = row ? row[f.key] : fallback;
      return `<label for="f_${f.key}">${FA.esc(f.label)}${f.required ? ' *' : ''}</label>${fieldInput(f, value)}`;
    }).join('') + (cfg.dialogHint ? `<div class="hint">${FA.esc(cfg.dialogHint)}</div>` : '');
    bindNA();
    dialog.showModal();
  }

  function collect() {
    const payload = {};
    for (const f of cfg.fields) {
      const el = document.getElementById(`f_${f.key}`);
      if (f.naWhen && el && el.dataset.na === '1') {
        payload[f.key] = null;
        continue;
      }
      let v = el.value;
      if (f.type === 'money') {
        if (String(v).trim() === '') {
          v = 0;
        } else {
          const fen = FA.yuan2fen(v);
          if (Number.isNaN(fen)) throw new Error(`${f.label} 金额格式不正确`);
          v = fen;
        }
      } else if (f.type === 'number' || f.type === 'bool') {
        v = v === '' ? null : Number(v);
      } else if (f.type === 'text' && String(v).trim() === '') {
        v = null;
      }
      payload[f.key] = v;
    }
    return payload;
  }

  addBtn.addEventListener('click', () => openDialog(null));

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    let payload;
    try {
      payload = collect();
    } catch (err) {
      FA.toast(err.message, true);
      return;
    }
    try {
      if (state.editing) {
        await FA.api(`${cfg.endpoint}/${state.editing.id}`, { method: 'PUT', body: payload });
        FA.toast('已保存');
      } else {
        await FA.api(cfg.endpoint, { method: 'POST', body: payload });
        FA.toast('已新增');
      }
      dialog.close();
      await load();
    } catch (err) {
      FA.toast(err.message, true);
    }
  });

  grid.addEventListener('click', async (e) => {
    const btn = e.target.closest('button[data-act]');
    if (!btn) return;
    const tr = btn.closest('tr');
    const id = tr.dataset.id;
    const row = state.rows.find((r) => r.id === id);
    if (btn.dataset.act === 'edit') {
      openDialog(row);
      return;
    }
    const name = row[cfg.nameKey || cfg.fields[0].key];
    if (!confirm(`确认删除「${name}」？\n已被流水使用的配置不能删除，可改为停用。`)) return;
    try {
      await FA.api(`${cfg.endpoint}/${id}`, { method: 'DELETE' });
      FA.toast('已删除');
      await load();
    } catch (err) {
      FA.toast(err.message, true);
    }
  });

  async function load() {
    try {
      state.rows = (await FA.api(cfg.endpoint)) || [];
      render();
    } catch (err) {
      FA.toast(err.message, true);
    }
  }

  load();
}
