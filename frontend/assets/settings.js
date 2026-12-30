/* 设置页通用 CRUD 引擎：列表（支持 groupBy 按类型页签分组）+ 新增/编辑弹层 + 删除（409 友好提示） */

// 字段在特定类型下不适用（如储蓄类渠道的账单日/还款日）：展示「-」、弹层禁用并置空
function settingsIsNA(field, row) {
  return !!(field.naWhen && row && field.naWhen.values.includes(row[field.naWhen.field]));
}

function settingsCellText(field, row) {
  const raw = row[field.key];
  if (settingsIsNA(field, row)) return '<span style="color:#b6bfcd">-</span>';
  if (field.type === 'money') return `<span class="num">${FA.fen2yuan(raw)}</span>`;
  if (field.type === 'bool') {
    return raw ? '<span style="color:var(--ok)">✓</span>' : '<span style="color:#b6bfcd">-</span>';
  }
  if (field.type === 'select') {
    // options 支持 {value,label} 对象（值与展示分离，如账目类型 0=收入）或纯字符串（值=展示）
    const hit = (field.options || []).find((o) =>
      String(typeof o === 'object' ? o.value : o) === String(raw));
    if (hit !== undefined) {
      return FA.esc(typeof hit === 'object' ? hit.label : hit);
    }
  }
  return FA.esc(raw == null ? '' : raw);
}

// 列表列顺序可由 cfg.columns 指定（弹层内仍按 cfg.fields 顺序），未指定时与 fields 一致
function settingsCols(cfg) {
  return cfg.columns
    ? cfg.columns.map((k) => cfg.fields.find((f) => f.key === k)).filter(Boolean)
    : cfg.fields;
}

function settingsHeadHtml(cols) {
  return cols.map((f) => `<th class="${f.type === 'money' ? 'num' : ''}">${FA.esc(f.label)}</th>`).join('');
}

function settingsRowHtml(cols, row, boundary) {
  const tds = cols
    .map((f) => `<td class="${f.type === 'money' ? 'num' : ''}">${settingsCellText(f, row)}</td>`)
    .join('');
  return `<tr${boundary ? ' class="type-boundary"' : ''} data-id="${row.id}">${tds}<td>
    <button class="link" data-act="edit">编辑</button>
    <button class="link danger" data-act="del">删除</button>
  </td></tr>`;
}

function settingsRowsHtml(cfg, cols, rows) {
  return rows
    .map((row, idx) => {
      const prev = idx > 0 ? rows[idx - 1] : null;
      const boundary = !!prev && !!cfg.rowBoundaryKey
        && String(prev[cfg.rowBoundaryKey] ?? '') !== String(row[cfg.rowBoundaryKey] ?? '');
      return settingsRowHtml(cols, row, boundary);
    })
    .join('');
}

function settingsTableHtml(cfg, cols, rows) {
  return `<div class="table-wrap"><table class="grid">
    <thead><tr>${settingsHeadHtml(cols)}<th>操作</th></tr></thead>
    <tbody>${settingsRowsHtml(cfg, cols, rows)}</tbody>
  </table></div>`;
}

function settingsRenderFlat(cfg, state, cols, grid, emptyBox) {
  grid.querySelector('thead').innerHTML = `<tr>${settingsHeadHtml(cols)}<th>操作</th></tr>`;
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
  tbody.innerHTML = settingsRowsHtml(cfg, cols, state.rows);
}

function settingsGroupOf(g) {
  return typeof g === 'string' ? { value: g, label: g } : g;
}

// groupBy 模式：cfg.groups 顺序即页签顺序；virtual 分组展示全部行（如「所有类型」，
// 仅为展示视图，不参与 cfg.fields 的类型下拉）；未归入任何分组的行不入页签，避免误当类型。
function settingsRenderGroups(cfg, state, cols) {
  const host = document.getElementById('groups');
  if (!host) return;
  if (!state.rows.length) {
    host.innerHTML = `<div class="card"><div class="empty">${FA.esc(cfg.emptyText || '暂无数据，点击「新增」创建。')}</div></div>`;
    return;
  }
  const groups = cfg.groups.map(settingsGroupOf);
  if (!groups.some((g) => g.value === state.group)) state.group = groups[0].value;
  const tabs = groups.map((g) =>
    `<button type="button" data-tab="${FA.esc(g.value)}"${g.value === state.group ? ' class="active"' : ''}>${FA.esc(g.label)}</button>`
  ).join('');
  const active = groups.find((g) => g.value === state.group);
  const rows = active.virtual
    ? state.rows
    : state.rows.filter((r) => String(r[cfg.groupBy] || '') === active.value);
  const body = rows.length
    ? settingsTableHtml(cfg, cols, rows)
    : `<div class="empty">${FA.esc(`暂无「${active.label}」${cfg.entity || ''}`)}</div>`;
  host.innerHTML = `<div class="setting-tabs">${tabs}</div>`
    + `<div class="card"><h3>${FA.esc(active.label)}（${rows.length}）</h3>${body}</div>`;
}

function settingsFieldInput(field, value) {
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
    const opts = field.options.map((o) => {
      const v = typeof o === 'object' ? o.value : o;
      const label = typeof o === 'object' ? o.label : o;
      return `<option value="${FA.esc(v)}"${String(value ?? '') === String(v) ? ' selected' : ''}>${FA.esc(label)}</option>`;
    }).join('');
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

function settingsApplyNA(field) {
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

function settingsBindNA(fields) {
  for (const f of fields) {
    if (!f.naWhen) continue;
    const ctrl = document.getElementById(`f_${f.naWhen.field}`);
    if (!ctrl) continue;
    ctrl.addEventListener('change', () => settingsApplyNA(f));
    settingsApplyNA(f);
  }
}

function settingsCollect(fields) {
  const payload = {};
  for (const f of fields) {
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
    } else if (f.type === 'select' && f.numeric) {
      // 值为数字枚举的 select（如账目类型 0/1/2/99）：提交前转数值，后端按 i64 校验
      v = v === '' || v == null ? null : Number(v);
    } else if (f.type === 'text' && String(v).trim() === '') {
      v = null;
    }
    payload[f.key] = v;
  }
  return payload;
}

function settingsOpenDialog(ctx, row) {
  const { cfg, state, dialog, dlgTitle, dlgBody } = ctx;
  state.editing = row || null;
  dlgTitle.textContent = row ? `修改${cfg.entity}` : `新增${cfg.entity}`;
  dlgBody.innerHTML = cfg.fields.map((f) => {
    const fallback = f.type === 'bool' ? (f.default === undefined ? 1 : f.default) : f.default;
    const value = row ? row[f.key] : fallback;
    return `<label for="f_${f.key}">${FA.esc(f.label)}${f.required ? ' *' : ''}</label>${settingsFieldInput(f, value)}`;
  }).join('') + (cfg.dialogHint ? `<div class="hint">${FA.esc(cfg.dialogHint)}</div>` : '');
  settingsBindNA(cfg.fields);
  dialog.showModal();
}

function initSettings(cfg) {
  const state = { rows: [], editing: null, group: null };
  if (cfg.groupBy && cfg.groups && cfg.groups.length) {
    state.group = settingsGroupOf(cfg.groups[0]).value;
  }

  const pageTitle = document.querySelector('.page-title');
  if (pageTitle && cfg.hint) {
    pageTitle.insertAdjacentHTML('beforeend', `<small>${FA.esc(cfg.hint)}</small>`);
  }

  const grid = document.getElementById('grid');
  const emptyBox = document.getElementById('empty');
  const grouped = !!(cfg.groupBy && document.getElementById('groups'));
  const addBtn = document.getElementById('addBtn');
  const dialog = document.getElementById('dlg');
  const form = document.getElementById('dlgForm');
  const dlgTitle = document.getElementById('dlgTitle');
  const dlgBody = document.getElementById('dlgBody');
  const ctx = { cfg, state, dialog, dlgTitle, dlgBody };
  const cols = settingsCols(cfg);
  const listEl = grouped ? document.getElementById('groups') : grid;

  function render() {
    if (grouped) settingsRenderGroups(cfg, state, cols);
    else settingsRenderFlat(cfg, state, cols, grid, emptyBox);
  }

  addBtn.addEventListener('click', () => settingsOpenDialog(ctx, null));

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    let payload;
    try {
      payload = settingsCollect(cfg.fields);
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

  // 列表事件委托：页签切换与行内操作（编辑/删除）在扁平 grid 与分组卡片间共用
  listEl.addEventListener('click', async (e) => {
    const tab = e.target.closest('button[data-tab]');
    if (tab) {
      state.group = tab.dataset.tab;
      render();
      return;
    }
    const btn = e.target.closest('button[data-act]');
    if (!btn) return;
    const tr = btn.closest('tr');
    const id = tr.dataset.id;
    const row = state.rows.find((r) => r.id === id);
    if (btn.dataset.act === 'edit') {
      settingsOpenDialog(ctx, row);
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
