/* 家庭账单 V0 公共脚本：顶部导航 + 用户下拉 + 接口封装 + 金额换算 */

const FA = (() => {
  const NAV = [
    { href: 'overview.html', label: '账户总览', key: 'overview' },
    { href: 'detail_add.html', label: '添加明细', key: 'add' },
    { href: 'detail_list.html', label: '明细列表', key: 'list' },
  ];

  const SETTINGS = [
    { href: 'setting_trade.html', label: '账目设置', key: 'trade' },
    { href: 'setting_card.html', label: '渠道设置', key: 'card' },
    { href: 'setting_subject.html', label: '科目设置', key: 'subject' },
    { href: 'setting_project.html', label: '项目设置', key: 'project' },
  ];

  function header(activeKey) {
    const holder = document.getElementById('app-header');
    if (!holder) return;
    const nav = NAV.map(
      (n) => `<a href="${n.href}" class="${n.key === activeKey ? 'active' : ''}">${n.label}</a>`
    ).join('');
    const menu = SETTINGS.map(
      (s) => `<a href="${s.href}" class="${s.key === activeKey ? 'active' : ''}">${s.label}</a>`
    ).join('');
    holder.innerHTML = `
      <div class="topbar">
        <div class="brand">家庭<span>账单</span></div>
        <nav class="nav">${nav}</nav>
        <div class="spacer"></div>
        <div class="user-menu" id="userMenu">
          <button type="button" id="userMenuBtn">默认用户 ▾</button>
          <div class="dropdown">
            ${menu}
            <hr />
            <span class="disabled">家庭管理 / 密码修改 / 退出（V2）</span>
          </div>
        </div>
      </div>`;
    const menuEl = document.getElementById('userMenu');
    document.getElementById('userMenuBtn').addEventListener('click', (e) => {
      e.stopPropagation();
      menuEl.classList.toggle('open');
    });
    document.addEventListener('click', () => menuEl.classList.remove('open'));
  }

  async function api(path, options = {}) {
    const opts = Object.assign({ headers: {} }, options);
    if (opts.body && typeof opts.body !== 'string') {
      opts.headers['Content-Type'] = 'application/json';
      opts.body = JSON.stringify(opts.body);
    }
    const res = await fetch(path, opts);
    if (res.status === 204) return null;
    const text = await res.text();
    let data = null;
    if (text) {
      try { data = JSON.parse(text); } catch (e) { data = text; }
    }
    if (!res.ok) {
      const msg = (data && data.error) || `请求失败（HTTP ${res.status}）`;
      throw new Error(msg);
    }
    return data;
  }

  let toastTimer = null;
  function toast(message, isError = false) {
    let el = document.getElementById('toast');
    if (!el) {
      el = document.createElement('div');
      el.id = 'toast';
      document.body.appendChild(el);
    }
    el.textContent = message;
    el.className = isError ? 'show error' : 'show';
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { el.className = ''; }, isError ? 3600 : 2000);
  }

  /** 分 → 元（含千分位，两位小数） */
  function fen2yuan(fen) {
    const n = Number(fen || 0);
    const neg = n < 0;
    const abs = Math.abs(n);
    const [i, d] = (abs / 100).toFixed(2).split('.');
    return (neg ? '-' : '') + i.replace(/\B(?=(\d{3})+(?!\d))/g, ',') + '.' + d;
  }

  /** 元（字符串/数字） → 分；非法返回 NaN */
  function yuan2fen(value) {
    let s = String(value == null ? '' : value).trim().replace(/,/g, '');
    if (!/^-?\d+(\.\d{1,2})?$/.test(s)) return NaN;
    const neg = s.startsWith('-');
    if (neg) s = s.slice(1);
    const [i, d = ''] = s.split('.');
    const fen = Number(i) * 100 + Number((d + '00').slice(0, 2));
    return neg ? -fen : fen;
  }

  function esc(v) {
    return String(v == null ? '' : v).replace(/[&<>"']/g, (c) => ({
      '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
    }[c]));
  }

  function today() {
    const d = new Date();
    const p = (n) => String(n).padStart(2, '0');
    return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
  }

  function currentMonth() {
    return today().slice(0, 7);
  }

  /** 下拉选项：rows + 名称字段 + id 字段 */
  function options(rows, idKey, nameKey, { placeholder = '', emptyLabel = '' } = {}) {
    let html = '';
    if (placeholder) html += `<option value="">${esc(placeholder)}</option>`;
    if (emptyLabel) html += `<option value="__daily__">${esc(emptyLabel)}</option>`;
    rows.forEach((r) => {
      html += `<option value="${r[idKey]}">${esc(r[nameKey])}</option>`;
    });
    return html;
  }

  function amountCell(fen) {
    const cls = fen < 0 ? 'amount-neg' : (fen > 0 ? 'amount-pos' : '');
    const sign = fen > 0 ? '+' : '';
    return `<span class="${cls}">${sign}${fen2yuan(fen)}</span>`;
  }

  // ---------- 明细表格组件（明细列表页 / 添加明细页共用） ----------

  const DETAIL_PAGE_SIZES = [10, 20, 50, 100, 200, 1000];

  /** 列定义：两页共用，新增列只改这里 */
  function detailColumns() {
    return [
      {
        label: '编号',
        cell: (r, view) => (view.isNew(r)
          ? `<td class="cell-new" title="本次新增">${r.trade_number}</td>`
          : `<td>${r.trade_number}</td>`),
      },
      {
        label: '日期',
        sort: 'date',
        cell: (r, view) => (view.isNew(r)
          ? `<td class="cell-new" title="本次新增">${esc(r.trade_date)}</td>`
          : `<td>${esc(r.trade_date)}</td>`),
      },
      {
        label: '说明',
        cell: (r) => `<td>${esc(r.detail_desc || '')}${r.installment ? ' <span style="color:var(--muted)">(分期)</span>' : ''}</td>`,
      },
      { label: '金额', cls: 'num', cell: (r) => `<td class="num">${amountCell(r.detail_amount || 0)}</td>` },
      { label: '账目', cell: (r) => `<td>${esc(r.trade_name || '')}</td>` },
      { label: '科目', cell: (r) => `<td>${esc(r.subject_name || '')}</td>` },
      { label: '项目', cell: (r) => `<td>${esc(r.project_name || '')}</td>` },
      { label: '渠道', cell: (r) => `<td>${esc(r.card_name || '')}</td>` },
      {
        label: '操作',
        cell: () => '<td><button class="link" data-act="edit">编辑</button><button class="link danger" data-act="del">删除</button></td>',
      },
    ];
  }

  function detailEl(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text != null) node.textContent = text;
    return node;
  }

  function buildDetailPager(o) {
    const bar = detailEl('div', 'toolbar pager');
    bar.appendChild(detailEl('span', '', '每页'));
    const size = detailEl('select');
    size.setAttribute('data-role', 'pageSize');
    o.pageSizeOptions.forEach((n) => {
      const op = detailEl('option', '', String(n));
      op.value = String(n);
      size.appendChild(op);
    });
    const prev = detailEl('button', '', '上一页');
    prev.setAttribute('data-role', 'prev');
    const info = detailEl('span', '', '第 1 / 1 页');
    info.setAttribute('data-role', 'pageInfo');
    const next = detailEl('button', '', '下一页');
    next.setAttribute('data-role', 'next');
    const total = detailEl('span');
    total.setAttribute('data-role', 'totalInfo');
    // 弹簧占位：让翻页控件整体靠右
    const spacer = detailEl('span', 'spacer');
    [size, spacer, prev, info, next, total].forEach((n) => bar.appendChild(n));
    return { bar, size, prev, info, next, total };
  }

  function buildDetailTable(container, o) {
    const card = detailEl('div', 'card');
    if (o.title) card.appendChild(detailEl('h3', '', o.title));
    const pager = buildDetailPager(o);
    const wrap = detailEl('div', 'table-wrap');
    const table = detailEl('table', 'grid');
    const thead = detailEl('thead');
    const headRow = detailEl('tr');
    thead.appendChild(headRow);
    const tbody = detailEl('tbody');
    table.appendChild(thead);
    table.appendChild(tbody);
    wrap.appendChild(table);
    card.appendChild(wrap);
    const empty = detailEl('div', 'empty', o.emptyText);
    empty.style.display = 'none';
    card.appendChild(empty);
    // 分页栏固定在表格下方（空态时位于空态文案之后）
    card.appendChild(pager.bar);
    container.appendChild(card);
    return { card, pager, table, headRow, tbody, empty };
  }

  function detailPages(st) {
    return Math.max(1, Math.ceil((st.total || 0) / (st.pageSize || 1)));
  }

  function detailUrl(ctx) {
    const st = ctx.state;
    const params = new URLSearchParams();
    const extra = (typeof ctx.o.extraParams === 'function' ? ctx.o.extraParams() : ctx.o.extraParams) || {};
    Object.keys(extra).forEach((k) => {
      const v = extra[k];
      if (v !== '' && v != null) params.set(k, v);
    });
    params.set('page', st.page);
    params.set('page_size', st.pageSize);
    if (st.sort === 'date') params.set('sort', 'date');
    return `/api/details?${params.toString()}`;
  }

  function detailIsNew(ctx, row) {
    return Boolean(ctx.o.highlightNew) && ctx.state.baseline !== null
      && Number(row.trade_number) > ctx.state.baseline;
  }

  /** 基线只降不升：仅在默认排序 + 第 1 页 + 请求成功时更新 */
  function detailUpdateBaseline(ctx) {
    const st = ctx.state;
    if (!ctx.o.highlightNew || st.sort !== 'number' || st.page !== 1) return;
    if (!st.rows.length) {
      if (st.baseline === null) st.baseline = 0;
      return;
    }
    const max = st.rows.reduce((m, r) => Math.max(m, Number(r.trade_number) || 0), 0);
    st.baseline = st.baseline === null ? max : Math.min(st.baseline, max);
  }

  function renderDetailHead(ctx) {
    ctx.el.headRow.innerHTML = ctx.columns.map((c) => {
      const cls = [c.cls || '', c.sort ? 'sortable' : ''].join(' ').trim();
      const attr = c.sort ? ` data-sort="${c.sort}"` : '';
      const arrow = c.sort && ctx.state.sort === c.sort ? ' ▼' : '';
      return `<th${cls ? ` class="${cls}"` : ''}${attr}>${c.label}${arrow}</th>`;
    }).join('');
  }

  function renderDetailRows(ctx) {
    const rows = ctx.state.rows;
    ctx.el.tbody.innerHTML = rows.map((r) => {
      const cells = ctx.columns.map((c) => c.cell(r, { isNew: (row) => detailIsNew(ctx, row) })).join('');
      return `<tr data-id="${esc(r.id)}">${cells}</tr>`;
    }).join('');
    ctx.el.table.style.display = rows.length ? '' : 'none';
    ctx.el.empty.style.display = rows.length ? 'none' : 'block';
  }

  function renderDetailPager(ctx) {
    const pages = detailPages(ctx.state);
    ctx.el.pager.info.textContent = `第 ${ctx.state.page} / ${pages} 页`;
    ctx.el.pager.total.textContent = `共 ${ctx.state.total} 条`;
    ctx.el.pager.prev.disabled = ctx.state.page <= 1;
    ctx.el.pager.next.disabled = ctx.state.page >= pages;
    if (ctx.el.pager.size.value !== String(ctx.state.pageSize)) {
      ctx.el.pager.size.value = String(ctx.state.pageSize);
    }
  }

  /** 取数：分页、排序、条数均由后端决定，前端只渲染返回的这一页 */
  async function detailFetch(ctx, reentry) {
    const st = ctx.state;
    if (st.loading) return;
    st.loading = true;
    let retry = false;
    try {
      const data = await api(detailUrl(ctx));
      st.rows = data.list || [];
      st.total = data.total || 0;
      if (data.page) st.page = Number(data.page);
      if (data.page_size) st.pageSize = Number(data.page_size);
      detailUpdateBaseline(ctx);
      renderDetailHead(ctx);
      renderDetailRows(ctx);
      renderDetailPager(ctx);
      if (!reentry && st.page > detailPages(st)) {
        st.page = detailPages(st);
        retry = true;
      }
      if (typeof ctx.o.onLoaded === 'function') {
        ctx.o.onLoaded({ total: st.total, page: st.page, pageSize: st.pageSize, sort: st.sort });
      }
    } catch (err) {
      toast(err.message, true);
    } finally {
      st.loading = false;
    }
    if (retry) await detailFetch(ctx, true);
  }

  function detailReload(ctx, opts) {
    if (opts && opts.resetPage) ctx.state.page = 1;
    return detailFetch(ctx, false);
  }

  // ---------- 编辑弹窗与删除（两页共用） ----------

  let detailEditDlg = null;
  let detailEditHook = null;

  function detailEditOptions(rows, idKey, nameKey, emptyLabel) {
    const head = emptyLabel ? `<option value="">${esc(emptyLabel)}</option>` : '';
    return head + (rows || []).map((r) => `<option value="${r[idKey]}">${esc(r[nameKey])}</option>`).join('');
  }

  function ensureDetailEditDialog() {
    if (detailEditDlg) return detailEditDlg;
    const dlg = document.createElement('dialog');
    dlg.id = 'faEditDlg';
    dlg.innerHTML = `
      <form id="faEditForm" method="dialog">
        <div class="dlg-head">修改流水 <span id="faNumber" style="color: var(--muted); font-weight: 400"></span></div>
        <div class="dlg-body">
          <label for="fa-date">日期</label><input type="date" id="fa-date" required />
          <label for="fa-desc">说明</label><input id="fa-desc" />
          <label for="fa-amount">金额(元)</label><input id="fa-amount" inputmode="decimal" required />
          <label for="fa-trade">账目</label><select id="fa-trade"></select>
          <label for="fa-subject">科目</label><select id="fa-subject"></select>
          <label for="fa-project">项目</label><select id="fa-project"></select>
          <label for="fa-card">渠道</label><select id="fa-card"></select>
          <label for="fa-remark">备注</label><input id="fa-remark" />
          <div class="hint">金额：支出为负、收入为正；项目留空即「日常生活」。</div>
        </div>
        <div class="dlg-foot">
          <button type="button" id="faCancel">取消</button>
          <button type="submit" class="primary" id="faSave">保存</button>
        </div>
      </form>`;
    document.body.appendChild(dlg);
    dlg.querySelector('#faCancel').addEventListener('click', () => dlg.close());
    dlg.querySelector('#faEditForm').addEventListener('submit', submitDetailEdit);
    detailEditDlg = dlg;
    return dlg;
  }

  function fillDetailEditForm(row, cfg) {
    const dlg = ensureDetailEditDialog();
    const pick = (id) => dlg.querySelector(id);
    dlg.dataset.id = row.id;
    pick('#faNumber').textContent = `（编号 ${row.trade_number}）`;
    pick('#fa-trade').innerHTML = detailEditOptions(cfg.trades, 'id', 'trade_name');
    pick('#fa-subject').innerHTML = detailEditOptions(cfg.subjects, 'id', 'subject_name', '（不选）');
    pick('#fa-card').innerHTML = detailEditOptions(cfg.cards, 'id', 'card_name');
    pick('#fa-project').innerHTML = detailEditOptions(cfg.projects, 'id', 'project_name', '日常生活');
    pick('#fa-date').value = row.trade_date || '';
    pick('#fa-desc').value = row.detail_desc || '';
    pick('#fa-amount').value = fen2yuan(row.detail_amount).replace(/,/g, '');
    pick('#fa-trade').value = row.trade_id || '';
    pick('#fa-subject').value = row.subject_id || '';
    pick('#fa-card').value = row.card_id || '';
    pick('#fa-project').value = row.project_id || '';
    pick('#fa-remark').value = row.detail_remark || '';
  }

  function openDetailEdit(row, cfg, afterSave) {
    fillDetailEditForm(row || {}, cfg || {});
    detailEditHook = afterSave || null;
    ensureDetailEditDialog().showModal();
  }

  async function submitDetailEdit(ev) {
    ev.preventDefault();
    const dlg = ensureDetailEditDialog();
    const get = (id) => dlg.querySelector(id).value;
    const fen = yuan2fen(get('#fa-amount'));
    if (Number.isNaN(fen) || fen === 0) { toast('金额格式不正确或为 0', true); return; }
    if (!get('#fa-trade') || !get('#fa-card')) { toast('请选择账目与渠道', true); return; }
    const body = {
      trade_date: get('#fa-date'),
      detail_desc: get('#fa-desc') || null,
      detail_amount: fen,
      trade_id: get('#fa-trade'),
      subject_id: get('#fa-subject') || null,
      card_id: get('#fa-card'),
      project_id: get('#fa-project') || null,
      detail_remark: get('#fa-remark') || null,
    };
    try {
      await api(`/api/details/${dlg.dataset.id}`, { method: 'PUT', body });
      toast('已保存');
      dlg.close();
      if (detailEditHook) await detailEditHook();
    } catch (err) {
      toast(err.message, true);
    }
  }

  async function deleteDetailRow(row, after) {
    if (!confirm(`确认删除流水「${row.detail_desc || row.id}」？\n双次/分期会联动删除同一笔记账的关联流水。`)) return;
    try {
      await api(`/api/details/${row.id}`, { method: 'DELETE' });
      toast('已删除');
      if (after) await after();
    } catch (err) {
      toast(err.message, true);
    }
  }

  // ---------- 事件与挂载 ----------

  async function onDetailTableClick(ctx, ev) {
    const th = ev.target.closest ? ev.target.closest('th[data-sort]') : null;
    if (th) {
      ctx.state.sort = ctx.state.sort === th.dataset.sort ? 'number' : th.dataset.sort;
      ctx.state.page = 1;
      await detailReload(ctx);
      return;
    }
    const btn = ev.target.closest ? ev.target.closest('button[data-act]') : null;
    if (!btn) return;
    const tr = btn.closest('tr');
    const row = ctx.state.rows.find((r) => String(r.id) === String(tr.dataset.id));
    if (!row) return;
    if (btn.dataset.act === 'edit') {
      openDetailEdit(row, ctx.o.config, () => detailReload(ctx));
      return;
    }
    await deleteDetailRow(row, () => detailReload(ctx));
  }

  function bindDetailEvents(ctx) {
    ctx.el.pager.size.addEventListener('change', () => {
      const val = Number(ctx.el.pager.size.value);
      const allowed = ctx.o.pageSizeOptions.indexOf(val) >= 0 ? val : ctx.o.pageSizeOptions[0];
      ctx.state.pageSize = allowed;
      ctx.state.page = 1;
      detailReload(ctx);
    });
    ctx.el.pager.prev.addEventListener('click', () => {
      if (ctx.state.page > 1) {
        ctx.state.page -= 1;
        detailReload(ctx);
      }
    });
    ctx.el.pager.next.addEventListener('click', () => {
      if (ctx.state.page < detailPages(ctx.state)) {
        ctx.state.page += 1;
        detailReload(ctx);
      }
    });
    ctx.el.table.addEventListener('click', (ev) => onDetailTableClick(ctx, ev));
  }

  function mountDetailTable(container, rawOpts) {
    const o = Object.assign({
      title: '',
      emptyText: '暂无流水，去「添加明细」记第一笔吧。',
      pageSize: 20,
      pageSizeOptions: DETAIL_PAGE_SIZES.slice(),
      extraParams: () => ({}),
      highlightNew: false,
      config: { trades: [], cards: [], subjects: [], projects: [] },
      onLoaded: null,
    }, rawOpts || {});
    if (o.pageSizeOptions.indexOf(o.pageSize) < 0) o.pageSize = o.pageSizeOptions[0];
    const el = buildDetailTable(container, o);
    const state = {
      page: 1,
      pageSize: o.pageSize,
      sort: 'number',
      total: 0,
      rows: [],
      baseline: null,
      loading: false,
    };
    el.pager.size.value = String(state.pageSize);
    const ctx = { container, o, state, el, columns: detailColumns() };
    bindDetailEvents(ctx);
    renderDetailHead(ctx);
    renderDetailPager(ctx);
    detailFetch(ctx, false);
    return {
      reload: (opts) => detailReload(ctx, opts),
      getState: () => Object.assign({}, state),
    };
  }

  return {
    header, api, toast, fen2yuan, yuan2fen, esc, today, currentMonth, options, amountCell,
    detailTable: { mount: mountDetailTable },
  };
})();
