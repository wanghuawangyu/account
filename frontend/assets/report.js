/* 报表汇总-账单汇总页面脚本：渲染后端口径结果，前端不做金额汇总计算 */
(function initReportPage() {
  FA.header('report');

  const OP_LABELS = {
    eq: '等于', ne: '不等于', in: '属于', not_in: '不属于',
  };
  const PROJECT_NULL = '__null__';
  const FIELD_GROUPS = [
    { label: '账目', fields: ['trade', 'trade_type', 'is_trade_active'] },
    { label: '明细', fields: ['is_not_daily_expense'] },
    { label: '渠道', fields: ['card_type', 'card', 'is_card_active'] },
    { label: '科目', fields: ['subject'] },
    { label: '项目', fields: ['project'] },
  ];
  const FIELD_DEFS = {
    trade: { label: '账目名称', kind: 'ref' },
    trade_type: {
      label: '账目类型', kind: 'static',
      options: [
        { value: '0', label: '收入' },
        { value: '1', label: '消费' },
        { value: '2', label: '还款' },
        { value: '99', label: '其他' },
      ],
    },
    is_trade_active: {
      label: '账目状态', kind: 'static',
      options: [
        { value: '1', label: '启用' },
        { value: '0', label: '停用' },
      ],
    },
    is_not_daily_expense: {
      label: '是否日常支出', kind: 'static',
      options: [
        { value: '0', label: '记为日常支出' },
        { value: '1', label: '不记为日常支出' },
      ],
    },
    card_type: {
      label: '渠道类型', kind: 'static',
      options: ['储蓄', '信用卡', '贷款', '其他'].map((v) => ({ value: v, label: v })),
    },
    card: { label: '渠道名称', kind: 'ref' },
    is_card_active: {
      label: '渠道状态', kind: 'static',
      options: [
        { value: '1', label: '启用' },
        { value: '0', label: '停用' },
      ],
    },
    subject: { label: '科目名称', kind: 'ref' },
    project: { label: '项目名称', kind: 'ref' },
  };
  const FIELD_LABELS = Object.fromEntries(Object.keys(FIELD_DEFS).map((k) => [k, FIELD_DEFS[k].label]));

  const refs = { trades: null, cards: null, subjects: null, projects: null };

  let reportData = null;
  let refreshBusy = false;
  const tpl = {
    type: 'expense',
    list: null,
    selectedId: null,
    draft: null,
    readonly: false,
    busy: false,
  };

  // ---------- 表格渲染 ----------

  function safeAmount(value) {
    const n = Number(value == null ? 0 : value);
    return Number.isFinite(n) ? n : 0;
  }

  function buildColumns(columns) {
    const c = columns || {};
    const out = [];
    (c.expense_subgroups || []).forEach((col) => out.push({ key: col.key, label: col.label, kind: 'expense-extra', group: 'expense' }));
    (c.expense_fixed || []).forEach((col) => out.push({ key: col.key, label: col.label, kind: 'field', group: 'expense' }));
    (c.income_subgroups || []).forEach((col) => out.push({ key: col.key, label: col.label, kind: 'income-extra', group: 'income' }));
    (c.income_fixed || []).forEach((col) => out.push({ key: col.key, label: col.label, kind: 'field', group: 'income' }));
    (c.ledger || []).forEach((col) => out.push({ key: col.key, label: col.label, kind: 'field', group: 'ledger' }));
    out.forEach((col, idx) => {
      const next = out[idx + 1];
      col.groupEnd = !!next && next.group !== col.group;
    });
    return out;
  }

  function columnValue(row, col) {
    if (col.kind === 'expense-extra') {
      const extra = row.expense_extra || {};
      return extra[col.key] == null ? 0 : extra[col.key];
    }
    if (col.kind === 'income-extra') {
      const extra = row.income_extra || {};
      return extra[col.key] == null ? 0 : extra[col.key];
    }
    return row[col.key] == null ? 0 : row[col.key];
  }

  function amountCellHtml(value, extraCls) {
    const fen = safeAmount(value);
    const text = FA.fen2yuan(fen);
    const cls = ['rep-cell', 'rep-num', fen < 0 ? 'amount-neg' : '', extraCls || ''].filter(Boolean).join(' ');
    return `<td class="${cls}" title="${FA.esc(text)}">${FA.esc(text)}</td>`;
  }

  const DETAIL_KINDS = {
    non_daily_expense: { itemsKey: 'non_daily_expense_items', label: '非日常总支出' },
    non_daily_income: { itemsKey: 'non_daily_income_items', label: '非日常总收入' },
  };

  function detailItems(row, kind) {
    const def = DETAIL_KINDS[kind];
    const raw = row && def ? row[def.itemsKey] : null;
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return [];
    return Object.keys(raw).map((desc) => [desc, safeAmount(raw[desc])]);
  }

  function monthAmountCellHtml(row, col, extraCls) {
    const kind = col.key;
    const def = DETAIL_KINDS[kind];
    const items = def ? detailItems(row, kind) : [];
    if (!items.length) return amountCellHtml(columnValue(row, col), extraCls);
    const fen = safeAmount(columnValue(row, col));
    const text = FA.fen2yuan(fen);
    const cls = ['rep-cell', 'rep-num', 'rep-has-items', fen < 0 ? 'amount-neg' : '', extraCls || ''].filter(Boolean).join(' ');
    return `<td class="${cls}" data-detail-kind="${kind}" data-year="${FA.esc(row.year)}" data-month="${FA.esc(row.month)}" title="${FA.esc(text)}">${FA.esc(text)}</td>`;
  }

  // ---------- 非日常明细浮层 ----------

  let detailPop = null;
  let detailPopCell = null;
  let detailHideTimer = null;

  function ensureDetailPop() {
    if (detailPop) return detailPop;
    detailPop = document.createElement('div');
    detailPop.className = 'rep-items-pop';
    detailPop.setAttribute('role', 'tooltip');
    detailPop.hidden = true;
    detailPop.addEventListener('mouseenter', cancelDetailHide);
    detailPop.addEventListener('mouseleave', scheduleDetailHide);
    document.body.appendChild(detailPop);
    return detailPop;
  }

  function cancelDetailHide() {
    if (detailHideTimer) {
      clearTimeout(detailHideTimer);
      detailHideTimer = null;
    }
  }

  function hideDetailPop() {
    cancelDetailHide();
    if (detailPop) detailPop.hidden = true;
    detailPopCell = null;
  }

  function scheduleDetailHide() {
    cancelDetailHide();
    detailHideTimer = setTimeout(hideDetailPop, 150);
  }

  function findDetailItems(cell) {
    const kind = cell.dataset.detailKind;
    const year = Number(cell.dataset.year);
    const month = Number(cell.dataset.month);
    const yearGroup = ((reportData && reportData.years) || []).find((y) => Number(y.year) === year);
    const row = ((yearGroup && yearGroup.months) || []).find((m) => Number(m.month) === month);
    return detailItems(row, kind);
  }

  function positionDetailPop(cell, pop) {
    const rect = cell.getBoundingClientRect();
    const gap = 6;
    const margin = 8;
    pop.style.left = '0px';
    pop.style.top = '0px';
    const width = pop.offsetWidth;
    const height = pop.offsetHeight;
    let left = rect.left;
    if (left + width > window.innerWidth - margin) left = window.innerWidth - width - margin;
    if (left < margin) left = margin;
    let top = rect.bottom + gap;
    if (top + height > window.innerHeight - margin) top = rect.top - height - gap;
    if (top < margin) top = margin;
    pop.style.left = `${Math.round(left)}px`;
    pop.style.top = `${Math.round(top)}px`;
  }

  function showDetailPop(cell) {
    const kind = cell.dataset.detailKind;
    const def = DETAIL_KINDS[kind];
    const items = findDetailItems(cell);
    if (!def || !items.length) {
      hideDetailPop();
      return;
    }
    cancelDetailHide();
    const pop = ensureDetailPop();
    const year = Number(cell.dataset.year);
    const month = Number(cell.dataset.month);
    const title = `${year}-${String(month).padStart(2, '0')} ${def.label}`;
    const rows = items.map(([desc, amount]) => {
      const name = desc === '' ? '未填写说明' : desc;
      const text = FA.fen2yuan(amount);
      const amtCls = amount < 0 ? 'rep-items-amt amount-neg' : 'rep-items-amt';
      return `<div class="rep-items-row"><span class="rep-items-name">${FA.esc(name)}</span><span class="${amtCls}">${FA.esc(text)}</span></div>`;
    }).join('');
    pop.innerHTML = `<div class="rep-items-title">${FA.esc(title)}</div><div class="rep-items-list">${rows}</div>`;
    pop.hidden = false;
    positionDetailPop(cell, pop);
    detailPopCell = cell;
  }

  function bindDetailPopover() {
    const tbody = document.querySelector('#reportTable tbody');
    if (!tbody || tbody.dataset.detailPopBound === '1') return;
    tbody.dataset.detailPopBound = '1';
    const canHover = () => !!(window.matchMedia && window.matchMedia('(hover: hover) and (pointer: fine)').matches);

    tbody.addEventListener('mouseover', (ev) => {
      if (!canHover()) return;
      const cell = ev.target.closest ? ev.target.closest('td.rep-has-items') : null;
      if (cell) showDetailPop(cell);
    });
    tbody.addEventListener('mouseout', (ev) => {
      if (!canHover()) return;
      const cell = ev.target.closest ? ev.target.closest('td.rep-has-items') : null;
      if (!cell) return;
      const related = ev.relatedTarget;
      if (related && detailPop && (related === detailPop || detailPop.contains(related))) return;
      if (detailPopCell === cell) scheduleDetailHide();
    });
    tbody.addEventListener('click', (ev) => {
      const cell = ev.target.closest ? ev.target.closest('td.rep-has-items') : null;
      if (!cell) {
        hideDetailPop();
        return;
      }
      if (detailPopCell === cell && detailPop && !detailPop.hidden) {
        hideDetailPop();
      } else {
        showDetailPop(cell);
      }
    });
    document.addEventListener('click', (ev) => {
      if (!detailPopCell) return;
      const target = ev.target;
      if (target && target.closest && target.closest('td.rep-has-items') === detailPopCell) return;
      if (detailPop && target && (target === detailPop || detailPop.contains(target))) return;
      hideDetailPop();
    });
    document.addEventListener('keydown', (ev) => {
      if (ev.key === 'Escape') hideDetailPop();
    });
    window.addEventListener('scroll', hideDetailPop, true);
    window.addEventListener('resize', hideDetailPop);
  }

  function textCellHtml(text, extraCls) {
    const full = text == null ? '' : String(text);
    const cls = ['rep-cell', 'rep-text', extraCls || ''].filter(Boolean).join(' ');
    return `<td class="${cls}" title="${FA.esc(full)}"><div class="rep-clip">${FA.esc(full)}</div></td>`;
  }

  function renderReport(data) {
    hideDetailPop();
    reportData = data;
    const table = document.getElementById('reportTable');
    const thead = table.querySelector('thead');
    const tbody = table.querySelector('tbody');
    const wrap = document.getElementById('reportWrap');
    const empty = document.getElementById('reportEmpty');
    const cols = buildColumns(data.columns);
    const years = data.years || [];

    const headCells = `<th class="rep-cell rep-text rep-sticky-col rep-month">年月</th>` + cols.map((col) => {
      const cls = ['rep-cell', 'rep-num', 'rep-th', col.groupEnd ? 'rep-group-end' : ''].filter(Boolean).join(' ');
      return `<th class="${cls}" title="${FA.esc(col.label)}"><div class="rep-clip">${FA.esc(col.label)}</div></th>`;
    }).join('');
    thead.innerHTML = `<tr>${headCells}</tr>`;

    if (!years.length) {
      tbody.innerHTML = '';
      wrap.style.display = 'none';
      empty.style.display = 'block';
      return;
    }
    wrap.style.display = '';
    empty.style.display = 'none';

    const currentYear = new Date().getFullYear();
    const rows = [];
    years.forEach((y) => {
      const year = Number(y.year);
      const expanded = year === currentYear;
      const months = y.months || [];
      const total = y.total || {};
      const totalCells = [
        yearToggleCellHtml(y.year, expanded),
      ].concat(cols.map((col) =>
        amountCellHtml(columnValue(total, col), col.groupEnd ? 'rep-group-end' : '')
      )).join('');
      rows.push(`<tr class="rep-total-row rep-year-start rep-year-toggle-row" data-year="${FA.esc(y.year)}">${totalCells}</tr>`);
      months.forEach((m) => {
        const label = `${y.year}-${String(m.month).padStart(2, '0')}`;
        const cells = [textCellHtml(label, 'rep-sticky-col rep-month')].concat(cols.map((col) =>
          monthAmountCellHtml(m, col, col.groupEnd ? 'rep-group-end' : '')
        )).join('');
        rows.push(`<tr class="rep-month-row" data-year="${FA.esc(y.year)}" data-month="${m.month}"${expanded ? '' : ' hidden'}>${cells}</tr>`);
      });
    });
    tbody.innerHTML = rows.join('');
  }

  function yearToggleCellHtml(year, expanded) {
    const label = `${year} 年合计`;
    const tip = expanded ? `${label}（点击折叠）` : `${label}（点击展开）`;
    const cls = 'rep-cell rep-text rep-sticky-col rep-month';
    return `<td class="${cls}"><button type="button" class="rep-year-toggle" data-year="${FA.esc(year)}" aria-expanded="${expanded}" title="${FA.esc(tip)}"><span class="rep-year-arrow">${expanded ? '▾' : '▸'}</span><span>${FA.esc(label)}</span></button></td>`;
  }

  function toggleYear(btn) {
    const tbody = document.querySelector('#reportTable tbody');
    if (!tbody) return;
    const year = btn.dataset.year;
    const expanded = btn.getAttribute('aria-expanded') === 'true';
    const next = !expanded;
    btn.setAttribute('aria-expanded', String(next));
    const arrow = btn.querySelector('.rep-year-arrow');
    if (arrow) arrow.textContent = next ? '▾' : '▸';
    const label = `${year} 年合计`;
    btn.title = next ? `${label}（点击折叠）` : `${label}（点击展开）`;
    tbody.querySelectorAll('tr.rep-month-row').forEach((row) => {
      if (row.dataset.year === year) row.hidden = !next;
    });
  }

  function bindYearToggle() {
    const tbody = document.querySelector('#reportTable tbody');
    if (!tbody || tbody.dataset.yearToggleBound === '1') return;
    tbody.dataset.yearToggleBound = '1';
    tbody.addEventListener('click', (ev) => {
      const btn = ev.target.closest ? ev.target.closest('.rep-year-toggle') : null;
      if (btn) toggleYear(btn);
    });
  }

  async function loadReport() {
    try {
      const data = await FA.api('/api/reports/bill-summary');
      renderReport(data);
    } catch (err) {
      FA.toast(`加载账单汇总失败：${err.message}`, true);
    }
  }

  // ---------- 刷新按钮 ----------

  function setRefreshBusy(busy) {
    refreshBusy = busy;
    ['btnRefresh', 'btnRefreshAll'].forEach((id) => {
      const btn = document.getElementById(id);
      if (btn) btn.disabled = busy;
    });
  }

  async function handleRefresh(url, actionName, okText) {
    if (refreshBusy) return;
    setRefreshBusy(true);
    try {
      const result = await FA.api(url, { method: 'POST' });
      FA.toast(okText(result));
      await loadReport();
    } catch (err) {
      FA.toast(`${actionName}失败：${err.message}`, true);
    } finally {
      setRefreshBusy(false);
    }
  }

  // ---------- 引用数据与条件选项 ----------

  async function ensureRefs() {
    const missing = Object.keys(refs).filter((k) => refs[k] === null);
    if (!missing.length) return;
    const paths = { trades: '/api/trades', cards: '/api/cards', subjects: '/api/subjects', projects: '/api/projects' };
    const results = await Promise.all(missing.map((k) => FA.api(paths[k])));
    missing.forEach((k, i) => { refs[k] = results[i] || []; });
  }

  function fieldOptions(field) {
    const def = FIELD_DEFS[field];
    if (!def) return [];
    if (def.kind === 'ref') {
      if (field === 'trade') return (refs.trades || []).map((r) => ({ value: r.id, label: r.trade_name }));
      if (field === 'card') return (refs.cards || []).map((r) => ({ value: r.id, label: r.card_name }));
      if (field === 'subject') return (refs.subjects || []).map((r) => ({ value: r.id, label: r.subject_name }));
      if (field === 'project') {
        const list = (refs.projects || []).map((r) => ({ value: r.id, label: r.project_name }));
        list.push({ value: PROJECT_NULL, label: '日常生活（NULL）' });
        return list;
      }
    }
    if (def.kind === 'static') return def.options || [];
    return [];
  }

  function opsForField(_field) {
    return ['eq', 'ne', 'in', 'not_in'];
  }

  function defaultField() {
    for (const f of ['trade', 'card', 'subject', 'project']) {
      if (fieldOptions(f).length) return f;
    }
    return 'trade';
  }

  function defaultValues(field, op) {
    const opts = fieldOptions(field);
    if (!opts.length) return [];
    return [opts[0].value];
  }

  function fieldLabelOf(field) {
    return FIELD_LABELS[field] || field;
  }

  function valueLabels(field, values) {
    const opts = fieldOptions(field);
    return (values || []).map((v) => {
      const hit = opts.find((o) => o.value === v);
      if (hit) return hit.label;
      if (v === PROJECT_NULL) return '空值（NULL）';
      return v;
    }).join('、');
  }

  // ---------- 模板弹层 ----------

  function cloneConfig(config) {
    const cfg = config && typeof config === 'object' ? config : { groups: [] };
    const copy = JSON.parse(JSON.stringify(cfg));
    if (!Array.isArray(copy.groups)) copy.groups = [];
    copy.groups.forEach((g) => {
      if (!Array.isArray(g.conditions)) g.conditions = [];
      g.conditions.forEach((c) => {
        if (!Array.isArray(c.values)) c.values = [];
      });
    });
    return copy;
  }

  function selectedTemplate() {
    if (!tpl.list) return null;
    return (tpl.list.templates || []).find((t) => t.id === tpl.selectedId) || null;
  }

  function setTplError(message) {
    const el = document.getElementById('tplError');
    if (el) el.textContent = message || '';
  }

  function locateAndMarkField(field) {
    if (!field) return;
    const m = /^groups\[(\d+)\](?:\.conditions\[(\d+)\]\.(field|op|values)|\.key)?/.exec(field);
    if (!m) return;
    const gi = Number(m[1]);
    const groupEl = document.querySelector(`#tplEditor .rep-group[data-gi="${gi}"]`);
    if (!groupEl) return;
    let target = null;
    if (m[2] == null) {
      target = groupEl.querySelector('.rep-group-key');
    } else {
      const ci = Number(m[2]);
      const condEl = groupEl.querySelector(`.rep-cond[data-ci="${ci}"]`);
      if (condEl) {
        target = condEl.querySelector(`.rep-cond-${m[3]}`);
      }
    }
    if (target) {
      target.classList.add('invalid');
      if (typeof target.scrollIntoView === 'function') target.scrollIntoView({ block: 'nearest' });
    }
  }

  function showTplError(err) {
    const field = err && err.field ? err.field : '';
    const msg = err && err.message ? err.message : '保存失败';
    setTplError(field ? `保存失败：${msg}（${field}）` : `保存失败：${msg}`);
    locateAndMarkField(field);
  }

  function renderVersions() {
    const holder = document.getElementById('tplVersions');
    const list = (tpl.list && tpl.list.templates) || [];
    holder.innerHTML = list.map((t) => {
      const cls = `rep-version${t.id === tpl.selectedId ? ' selected' : ''}`;
      return `<button type="button" class="${cls}" data-id="${FA.esc(t.id)}">v${t.version}${t.is_active ? ' <span class="rep-active-tag">当前</span>' : ''}</button>`;
    }).join('') || '<span class="hint" style="color:var(--muted)">暂无版本</span>';
    holder.querySelectorAll('.rep-version').forEach((btn) => {
      btn.addEventListener('click', () => {
        if (tpl.busy) return;
        setTplError('');
        selectVersion(btn.dataset.id);
      });
    });
    const sel = selectedTemplate();
    const activateBtn = document.getElementById('tplActivate');
    activateBtn.style.display = sel && !sel.is_active ? '' : 'none';
    activateBtn.disabled = tpl.busy;
  }

  function conditionReadonlyHtml(cond) {
    const field = cond.field;
    const op = cond.op;
    return `<div class="rep-cond readonly">
      <span class="rep-cond-text">${FA.esc(fieldLabelOf(field))} ${FA.esc(OP_LABELS[op] || op)}：${FA.esc(valueLabels(field, cond.values))}</span>
    </div>`;
  }

  function conditionEditHtml(gi, ci, cond) {
    const field = cond.field;
    const op = cond.op;
    const fieldOpts = FIELD_GROUPS.map((g) => {
      const inner = g.fields.map((f) =>
        `<option value="${f}" ${f === field ? 'selected' : ''}>${FA.esc(FIELD_LABELS[f])}</option>`
      ).join('');
      return `<optgroup label="${FA.esc(g.label)}">${inner}</optgroup>`;
    }).join('');
    const opOpts = opsForField(field).map((o) =>
      `<option value="${o}" ${o === op ? 'selected' : ''}>${FA.esc(OP_LABELS[o] || o)}</option>`
    ).join('');
    const opts = fieldOptions(field);
    let valueCtrl = '';
    if (op === 'in' || op === 'not_in') {
      const selected = new Set(cond.values || []);
      const size = Math.min(Math.max(opts.length, 3), 6);
      valueCtrl = `<select class="rep-cond-values rep-value-multi" data-gi="${gi}" data-ci="${ci}" multiple size="${size}">${opts.map((o) =>
        `<option value="${FA.esc(o.value)}" ${selected.has(o.value) ? 'selected' : ''}>${FA.esc(o.label)}</option>`
      ).join('')}</select>`;
    } else {
      const current = cond.values && cond.values.length ? cond.values[0] : '';
      valueCtrl = `<select class="rep-cond-values rep-value-single" data-gi="${gi}" data-ci="${ci}"><option value="">请选择</option>${opts.map((o) =>
        `<option value="${FA.esc(o.value)}" ${current === o.value ? 'selected' : ''}>${FA.esc(o.label)}</option>`
      ).join('')}</select>`;
    }
    return `<div class="rep-cond" data-ci="${ci}">
      <select class="rep-cond-field" data-gi="${gi}" data-ci="${ci}" title="字段">${fieldOpts}</select>
      <select class="rep-cond-op" data-gi="${gi}" data-ci="${ci}" title="关系">${opOpts}</select>
      ${valueCtrl}
      <button type="button" class="link danger rep-del-cond" data-gi="${gi}" data-ci="${ci}">删除条件</button>
    </div>`;
  }

  function groupHtml(group, gi, readonly) {
    const conds = (group.conditions || []).map((cond, ci) => readonly ? conditionReadonlyHtml(cond) : conditionEditHtml(gi, ci, cond)).join('');
    return `<div class="rep-group" data-gi="${gi}">
      <div class="rep-group-head">
        ${readonly
          ? `<div class="rep-group-key-text">${FA.esc(group.key || '（未命名子组）')}</div>`
          : `<input class="rep-group-key" data-gi="${gi}" value="${FA.esc(group.key || '')}" placeholder="子组名称（展示列名）" />`}
        ${readonly ? '' : `<button type="button" class="link danger rep-del-group" data-gi="${gi}">删除子组</button>`}
      </div>
      <div class="rep-conds">
        ${conds || '<div class="rep-no-cond">无条件（匹配该类型全部计入汇总明细）</div>'}
      </div>
      ${readonly ? '' : `<button type="button" class="link rep-add-cond" data-gi="${gi}">+ 添加条件</button>`}
    </div>`;
  }

  function renderEditor() {
    const editor = document.getElementById('tplEditor');
    const readonly = tpl.readonly;
    const groups = tpl.draft ? tpl.draft.groups : [];
    editor.innerHTML = groups.map((g, gi) => groupHtml(g, gi, readonly)).join('')
      || `<div class="empty">${readonly ? '当前版本没有子组' : '暂无子组，点击「+ 添加子组」开始配置'}</div>`;
    document.getElementById('tplReadonlyHint').style.display = readonly ? '' : 'none';
    document.getElementById('tplAddGroup').style.display = readonly ? 'none' : '';
    document.getElementById('tplAddGroup').disabled = tpl.busy;
    document.getElementById('tplSave').style.display = readonly ? 'none' : '';
    document.getElementById('tplSave').disabled = tpl.busy;
    bindEditorEvents();
  }

  function bindEditorEvents() {
    const editor = document.getElementById('tplEditor');
    if (!editor || editor.dataset.bound === '1') return;
    editor.dataset.bound = '1';

    editor.addEventListener('input', (ev) => {
      if (tpl.readonly || !tpl.draft) return;
      const target = ev.target;
      const input = target && target.closest ? target.closest('.rep-group-key') : null;
      if (!input) return;
      const gi = Number(input.dataset.gi);
      if (tpl.draft.groups[gi]) tpl.draft.groups[gi].key = input.value;
    });

    editor.addEventListener('change', (ev) => {
      if (tpl.readonly) return;
      const target = ev.target;
      if (!target || !tpl.draft) return;
      const gi = Number(target.dataset.gi);
      const ci = Number(target.dataset.ci);
      const group = tpl.draft.groups[gi];
      if (!group) return;
      const cond = group.conditions[ci];
      if (!cond) return;

      if (target.classList.contains('rep-cond-field')) {
        cond.field = target.value;
        if (!opsForField(cond.field).includes(cond.op)) cond.op = 'eq';
        cond.values = defaultValues(cond.field, cond.op);
        renderEditor();
      } else if (target.classList.contains('rep-cond-op')) {
        cond.op = target.value;
        const opts = fieldOptions(cond.field);
        if (cond.op === 'in' || cond.op === 'not_in') {
          const current = cond.values && cond.values.length ? cond.values : [];
          const first = current.find((v) => opts.some((o) => o.value === v)) || (opts[0] || {}).value;
          cond.values = first ? [first] : [];
        } else {
          const first = cond.values && cond.values.length ? cond.values[0] : '';
          cond.values = first ? [first] : [];
        }
        renderEditor();
      } else if (target.classList.contains('rep-value-single')) {
        cond.values = target.value ? [target.value] : [];
      } else if (target.classList.contains('rep-value-multi')) {
        cond.values = Array.from(target.selectedOptions).map((o) => o.value);
      }
    });

    editor.addEventListener('click', (ev) => {
      if (tpl.readonly) return;
      const target = ev.target;
      if (!target || !tpl.draft) return;
      if (target.classList.contains('rep-add-cond')) {
        const gi = Number(target.dataset.gi);
        const group = tpl.draft.groups[gi];
        if (!group) return;
        const field = defaultField();
        group.conditions.push({ field, op: 'eq', values: defaultValues(field, 'eq') });
        setTplError('');
        renderEditor();
      } else if (target.classList.contains('rep-del-cond')) {
        const gi = Number(target.dataset.gi);
        const ci = Number(target.dataset.ci);
        const group = tpl.draft.groups[gi];
        if (!group) return;
        group.conditions.splice(ci, 1);
        setTplError('');
        renderEditor();
      } else if (target.classList.contains('rep-del-group')) {
        const gi = Number(target.dataset.gi);
        tpl.draft.groups.splice(gi, 1);
        setTplError('');
        renderEditor();
      }
    });
  }

  function selectVersion(id) {
    tpl.selectedId = id;
    const version = selectedTemplate();
    tpl.readonly = version ? !version.is_active : false;
    tpl.draft = version ? cloneConfig(version.config) : { groups: [] };
    renderVersions();
    renderEditor();
  }

  async function loadTemplatesForDialog() {
    const data = await FA.api(`/api/reports/bill-summary/templates?type=${encodeURIComponent(tpl.type)}`);
    tpl.list = data;
    const templates = data.templates || [];
    let id = tpl.selectedId;
    if (!id || !templates.some((t) => t.id === id)) {
      id = data.active_id || (templates[0] && templates[0].id) || null;
    }
    selectVersion(id);
  }

  async function openTemplates(type) {
    tpl.type = type;
    tpl.list = null;
    tpl.selectedId = null;
    tpl.draft = null;
    tpl.readonly = false;
    tpl.busy = false;
    document.getElementById('tplTypeName').textContent = type === 'expense' ? '（支出子组）' : '（收入子组）';
    setTplError('');
    document.getElementById('tplDlg').showModal();
    try {
      await ensureRefs();
      await loadTemplatesForDialog();
    } catch (err) {
      setTplError(`加载失败：${err.message}`);
      FA.toast(`加载模板失败：${err.message}`, true);
    }
  }

  async function saveTemplate() {
    if (tpl.busy || tpl.readonly) return;
    setTplError('');
    tpl.busy = true;
    document.getElementById('tplSave').disabled = true;
    try {
      const data = await FA.api(`/api/reports/bill-summary/templates?type=${encodeURIComponent(tpl.type)}`, {
        method: 'POST',
        body: { groups: tpl.draft.groups || [] },
      });
      tpl.list = data;
      tpl.selectedId = data.active_id;
      tpl.busy = false;
      const active = (data.templates || []).find((t) => t.is_active);
      FA.toast(`模板已保存（v${active ? active.version : '?'}），重刷所有汇总后生效`);
      selectVersion(tpl.selectedId);
    } catch (err) {
      tpl.busy = false;
      document.getElementById('tplSave').disabled = false;
      showTplError(err);
      FA.toast(err.message, true);
    }
  }

  async function activateSelectedTemplate() {
    if (tpl.busy || !tpl.selectedId) return;
    setTplError('');
    tpl.busy = true;
    const btn = document.getElementById('tplActivate');
    btn.disabled = true;
    try {
      const data = await FA.api(`/api/reports/bill-summary/templates/${encodeURIComponent(tpl.selectedId)}/activate`, { method: 'POST' });
      tpl.list = data;
      tpl.selectedId = data.active_id;
      tpl.busy = false;
      const active = (data.templates || []).find((t) => t.is_active);
      FA.toast(`已设为当前版本（v${active ? active.version : '?'}）`);
      selectVersion(tpl.selectedId);
      await loadReport();
    } catch (err) {
      tpl.busy = false;
      btn.disabled = false;
      showTplError(err);
      FA.toast(err.message, true);
    }
  }

  function addGroup() {
    if (tpl.readonly || tpl.busy || !tpl.draft) return;
    const n = (tpl.draft.groups || []).length + 1;
    tpl.draft.groups.push({ key: `新子组${n}`, conditions: [] });
    setTplError('');
    renderEditor();
    const keys = document.querySelectorAll('#tplEditor .rep-group-key');
    if (keys.length) keys[keys.length - 1].focus();
  }

  // ---------- 页签与事件绑定 ----------

  const REPORT_TABS = ['bill', 'expense', 'asset'];

  function reportTabFromUrl() {
    try {
      const tab = new URLSearchParams(window.location.search).get('tab');
      return REPORT_TABS.indexOf(tab) >= 0 ? tab : 'bill';
    } catch (err) {
      return 'bill';
    }
  }

  function showReportTab(tab) {
    const next = REPORT_TABS.indexOf(tab) >= 0 ? tab : 'bill';
    document.querySelectorAll('#reportTabs button').forEach((b) => {
      b.classList.toggle('active', b.dataset.tab === next);
    });
    document.getElementById('tab-bill').style.display = next === 'bill' ? '' : 'none';
    document.getElementById('tab-expense').style.display = next === 'expense' ? '' : 'none';
    document.getElementById('tab-asset').style.display = next === 'asset' ? '' : 'none';
    return next;
  }

  function updateReportTabUrl(tab) {
    try {
      const url = new URL(window.location.href);
      url.searchParams.set('tab', tab);
      window.history.replaceState(null, '', url.pathname + url.search + url.hash);
    } catch (err) {
      // URL 同步失败不影响页签切换
    }
  }

  document.querySelectorAll('#reportTabs button').forEach((btn) => {
    btn.addEventListener('click', () => {
      const tab = showReportTab(btn.dataset.tab);
      updateReportTabUrl(tab);
    });
  });

  window.addEventListener('popstate', () => {
    showReportTab(reportTabFromUrl());
  });

  // 首次进入按 URL 的 tab 参数选中页签，刷新后保持当前页签
  showReportTab(reportTabFromUrl());

  document.getElementById('btnExpenseTpl').addEventListener('click', () => openTemplates('expense'));
  document.getElementById('btnIncomeTpl').addEventListener('click', () => openTemplates('income'));
  document.getElementById('btnRefresh').addEventListener('click', () => handleRefresh(
    '/api/reports/bill-summary/refresh',
    '更新汇总',
    (r) => (r.processed > 0
      ? `更新汇总完成：处理 ${r.processed} 个月（新增 ${r.inserted}，更新 ${r.updated}）${(r.months || []).length ? `：${(r.months || []).join('、')}` : ''}`
      : `更新汇总完成：无可补充月份（处理 0 个月，新增 0，更新 0）`)
  ));
  document.getElementById('btnRefreshAll').addEventListener('click', () => handleRefresh(
    '/api/reports/bill-summary/refresh-all',
    '重刷所有汇总',
    (r) => `重刷完成：共 ${r.processed} 个月（新增 ${r.inserted}，更新 ${r.updated}）`
  ));

  document.getElementById('tplAddGroup').addEventListener('click', addGroup);
  document.getElementById('tplSave').addEventListener('click', saveTemplate);
  document.getElementById('tplActivate').addEventListener('click', activateSelectedTemplate);
  document.getElementById('tplCancel').addEventListener('click', () => document.getElementById('tplDlg').close());

  bindYearToggle();
  bindDetailPopover();
  loadReport();
  ensureRefs().catch((err) => FA.toast(`加载基础数据失败：${err.message}`, true));
})();