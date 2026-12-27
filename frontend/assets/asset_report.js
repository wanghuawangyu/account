/* 报表汇总-资产负债页面脚本：仅渲染接口返回结果，前端不做金额汇总/增量/排序计算 */
(function initAssetReportPage() {
  let loaded = false;
  let loading = false;
  let refreshBusy = false;
  // 请求序号令牌：每次 loadAssetReport 自增，渲染前比对，丢弃过期响应（避免旧 GET 覆盖刷新后的新数据）
  let loadSeq = 0;

  // 数据区 14 个金额列：顺序与接口字段、表头叶子列一致；groupEnd 对应大类末列（第 5/11/12/13/14 列）
  const ASSET_COLUMNS = [
    { key: 'monetary_asset', groupEnd: false },
    { key: 'financial_asset', groupEnd: false },
    { key: 'fixed_asset', groupEnd: false },
    { key: 'receivable', groupEnd: true },
    { key: 'currency_debt_short', groupEnd: false },
    { key: 'currency_debt_y1', groupEnd: false },
    { key: 'currency_debt_y2', groupEnd: false },
    { key: 'currency_debt_y3', groupEnd: false },
    { key: 'currency_debt_y4', groupEnd: false },
    { key: 'payable', groupEnd: true },
    { key: 'total_asset', groupEnd: true },
    { key: 'total_liability', groupEnd: true },
    { key: 'net_asset', groupEnd: true },
    { key: 'net_asset_delta', groupEnd: false },
  ];

  // ---------- 表格渲染 ----------

  function safeAmount(value) {
    const n = Number(value == null ? 0 : value);
    return Number.isFinite(n) ? n : 0;
  }

  function amountCellHtml(value, groupEnd) {
    const fen = safeAmount(value);
    const text = FA.fen2yuan(fen);
    const cls = ['rep-cell', 'rep-num'];
    if (fen < 0) cls.push('amount-neg');
    if (groupEnd) cls.push('rep-group-end');
    return `<td class="${cls.join(' ')}" title="${FA.esc(text)}">${FA.esc(text)}</td>`;
  }

  function textCellHtml(text, extraCls) {
    const full = text == null ? '' : String(text);
    const cls = ['rep-cell', 'rep-text', extraCls || ''].filter(Boolean).join(' ');
    return `<td class="${cls}" title="${FA.esc(full)}"><div class="rep-clip">${FA.esc(full)}</div></td>`;
  }

  function yearToggleCellHtml(year, expanded) {
    const label = `${year} 年`;
    const tip = expanded ? `${label}（点击折叠）` : `${label}（点击展开）`;
    const cls = 'rep-cell rep-text rep-sticky-col rep-month';
    return `<td class="${cls}"><button type="button" class="rep-year-toggle" data-year="${FA.esc(year)}" aria-expanded="${expanded}" title="${FA.esc(tip)}"><span class="rep-year-arrow">${expanded ? '▾' : '▸'}</span><span>${FA.esc(label)}</span></button></td>`;
  }

  function amountCellsHtml(row) {
    const source = row || {};
    const cells = [];
    for (let i = 0; i < ASSET_COLUMNS.length; i += 1) {
      const col = ASSET_COLUMNS[i];
      cells.push(amountCellHtml(source[col.key], col.groupEnd));
    }
    return cells.join('');
  }

  function renderAssetReport(data) {
    const table = document.getElementById('assetSummaryTable');
    const tbody = table.querySelector('tbody');
    const wrap = document.getElementById('assetWrap');
    const empty = document.getElementById('assetEmpty');
    const years = (data && data.years) || [];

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
    for (let yi = 0; yi < years.length; yi += 1) {
      const y = years[yi];
      const expanded = Number(y.year) === currentYear;
      const current = y.current || {};
      const months = y.months || [];
      // 年度行「净资产增量」使用后端年度口径（本年度最新月 − 上一年度最新月），月份行仍用月度值
      const currentView = Object.assign({}, current, {
        net_asset_delta: y.annual_net_asset_delta == null ? 0 : y.annual_net_asset_delta,
      });
      const currentCells = [yearToggleCellHtml(y.year, expanded)]
        .concat(amountCellsHtml(currentView))
        .join('');
      rows.push(`<tr class="rep-total-row rep-year-current-row rep-year-start rep-year-toggle-row" data-year="${FA.esc(y.year)}">${currentCells}</tr>`);
      for (let mi = 0; mi < months.length; mi += 1) {
        const m = months[mi];
        const label = `${y.year}-${String(m.month).padStart(2, '0')}`;
        const cells = [textCellHtml(label, 'rep-sticky-col rep-month')]
          .concat(amountCellsHtml(m))
          .join('');
        rows.push(`<tr class="rep-month-row" data-year="${FA.esc(y.year)}" data-month="${FA.esc(m.month)}"${expanded ? '' : ' hidden'}>${cells}</tr>`);
      }
    }
    tbody.innerHTML = rows.join('');
  }

  function toggleAssetYear(btn) {
    const tbody = document.querySelector('#assetSummaryTable tbody');
    if (!tbody) return;
    const year = btn.dataset.year;
    const expanded = btn.getAttribute('aria-expanded') === 'true';
    const next = !expanded;
    btn.setAttribute('aria-expanded', String(next));
    const arrow = btn.querySelector('.rep-year-arrow');
    if (arrow) arrow.textContent = next ? '▾' : '▸';
    const label = `${year} 年`;
    btn.title = next ? `${label}（点击折叠）` : `${label}（点击展开）`;
    const monthRows = tbody.querySelectorAll('tr.rep-month-row');
    for (let i = 0; i < monthRows.length; i += 1) {
      const row = monthRows[i];
      if (row.dataset.year === year) row.hidden = !next;
    }
  }

  function bindAssetYearToggle() {
    const tbody = document.querySelector('#assetSummaryTable tbody');
    if (!tbody || tbody.dataset.assetYearToggleBound === '1') return;
    tbody.dataset.assetYearToggleBound = '1';
    tbody.addEventListener('click', (ev) => {
      const btn = ev.target && ev.target.closest ? ev.target.closest('.rep-year-toggle') : null;
      if (btn) toggleAssetYear(btn);
    });
  }

  // force=true 时不受 loading 守卫阻塞（刷新成功后的重载，见 design §9.6）；
  // 序号令牌丢弃过期响应：旧请求晚到时不渲染、不弹错，也不复位新请求的 loading
  async function loadAssetReport(force) {
    if (loading && !force) return false;
    const seq = ++loadSeq;
    loading = true;
    try {
      const data = await FA.api('/api/reports/asset-summary');
      if (seq !== loadSeq) return false;
      renderAssetReport(data);
      loaded = true;
      return true;
    } catch (err) {
      if (seq !== loadSeq) return false;
      FA.toast(`加载资产负债失败：${err.message}`, true);
      return false;
    } finally {
      if (seq === loadSeq) loading = false;
    }
  }

  // ---------- 刷新按钮 ----------

  function setAssetRefreshBusy(busy) {
    refreshBusy = busy;
    const ids = ['btnAssetRefresh', 'btnAssetRefreshAll', 'btnAssetConfig', 'btnLiabilityConfig'];
    for (let i = 0; i < ids.length; i += 1) {
      const btn = document.getElementById(ids[i]);
      if (btn) btn.disabled = busy;
    }
  }

  async function handleAssetRefresh(url, actionName, okText) {
    if (refreshBusy) return;
    setAssetRefreshBusy(true);
    try {
      const result = await FA.api(url, { method: 'POST' });
      FA.toast(okText(result || {}));
      // 强制重载：不受在途懒加载的 loading 守卫阻塞（design §9.6），序号令牌防止旧 GET 覆盖新数据
      await loadAssetReport(true);
    } catch (err) {
      FA.toast(`${actionName}失败：${err.message}`, true);
    } finally {
      setAssetRefreshBusy(false);
    }
  }

  // ---------- 设置弹层与渠道多选组件 ----------

  const ASSET_CFG_FIELDS = [
    { field: 'monetary_funds', label: '货币资金' },
    { field: 'financial_assets', label: '金融资产' },
    { field: 'fixed_assets', label: '固定资产' },
    { field: 'receivables', label: '应收账款' },
  ];
  const LIABILITY_CFG_FIELDS = [
    { field: 'payable', label: '应付账款' },
  ];

  function closeAllMultiPanels(root) {
    const scope = root || document;
    const panels = scope.querySelectorAll('.rep-multi-panel');
    for (let i = 0; i < panels.length; i += 1) {
      panels[i].hidden = true;
      const trigger = panels[i].parentElement
        ? panels[i].parentElement.querySelector('.rep-multi-trigger')
        : null;
      if (trigger) trigger.setAttribute('aria-expanded', 'false');
    }
  }

  function multiOptionHtml(card, checked) {
    const rawName = card.card_name == null ? '' : String(card.card_name);
    const label = card.is_card_active === 0 ? `${rawName}（已停用）` : rawName;
    return `<label class="rep-multi-option" data-name="${FA.esc(rawName.toLowerCase())}">` +
      `<input type="checkbox" value="${FA.esc(card.id)}" data-name="${FA.esc(rawName)}"${checked ? ' checked' : ''} />` +
      `<span class="rep-multi-name">${FA.esc(label)}</span></label>`;
  }

  function multiRowHtml(field, label, cards, selectedIds) {
    const options = cards.map((card) => multiOptionHtml(card, selectedIds.has(String(card.id)))).join('');
    return `<div class="rep-asset-cfg-row" data-field="${FA.esc(field)}">` +
      `<div class="rep-asset-cfg-label">${FA.esc(label)}</div>` +
      `<div class="rep-multi" data-field="${FA.esc(field)}">` +
      `<button type="button" class="rep-multi-trigger" aria-expanded="false">` +
      `<span class="rep-multi-summary">未选择</span><span class="rep-multi-arrow">▾</span></button>` +
      `<div class="rep-multi-panel" hidden>` +
      `<div class="rep-multi-tools">` +
      `<input type="search" class="rep-multi-search" placeholder="搜索渠道名称" />` +
      `<button type="button" class="rep-multi-clear">清空</button>` +
      `</div>` +
      `<div class="rep-multi-options">${options}</div>` +
      `</div></div></div>`;
  }

  function updateMultiSummary(multi) {
    if (!multi) return;
    const boxes = multi.querySelectorAll('.rep-multi-option input[type="checkbox"]');
    const names = [];
    for (let i = 0; i < boxes.length; i += 1) {
      if (boxes[i].checked) names.push(boxes[i].dataset.name || '');
    }
    const summaryEl = multi.querySelector('.rep-multi-summary');
    if (!summaryEl) return;
    if (!names.length) {
      summaryEl.textContent = '未选择';
      summaryEl.title = '';
      return;
    }
    const text = `已选 ${names.length} 个：${names.join('、')}`;
    summaryEl.textContent = text;
    summaryEl.title = text;
  }

  // 渠道多选组件（局部辅助，design §3）：选项渲染、整行渲染、摘要同步、面板收起
  const ChannelMultiSelect = {
    optionHtml: multiOptionHtml,
    rowHtml: multiRowHtml,
    updateSummary: updateMultiSummary,
    closeAllPanels: closeAllMultiPanels,
  };

  // 单个设置弹层：固定条目行 + 渠道多选（搜索/多选/清空），保存 PUT 对应配置接口
  function createConfigDialog(opts) {
    const dlg = document.getElementById(opts.dlgId);
    const rowsEl = document.getElementById(opts.rowsId);
    const errorEl = document.getElementById(opts.errorId);
    const saveBtn = document.getElementById(opts.saveId);
    const cancelBtn = document.getElementById(opts.cancelId);
    let cards = [];
    let ready = false;
    let saving = false;

    function setError(text) {
      if (errorEl) errorEl.textContent = text || '';
    }

    function updateButtons() {
      if (saveBtn) saveBtn.disabled = !ready || saving;
      if (cancelBtn) cancelBtn.disabled = saving;
    }

    function collectConfig() {
      const out = {};
      for (let i = 0; i < opts.fields.length; i += 1) {
        const field = opts.fields[i].field;
        const multi = rowsEl.querySelector(`.rep-multi[data-field="${field}"]`);
        const boxes = multi ? multi.querySelectorAll('.rep-multi-option input[type="checkbox"]') : [];
        const ids = [];
        for (let j = 0; j < boxes.length; j += 1) {
          if (boxes[j].checked) ids.push(boxes[j].value);
        }
        out[field] = ids;
      }
      return out;
    }

    function renderRows(cfg) {
      const html = [];
      for (let i = 0; i < opts.fields.length; i += 1) {
        const f = opts.fields[i];
        const list = (cfg && Array.isArray(cfg[f.field])) ? cfg[f.field] : [];
        const selectedIds = new Set(list.map((id) => String(id)));
        html.push(ChannelMultiSelect.rowHtml(f.field, f.label, cards, selectedIds));
      }
      rowsEl.innerHTML = html.join('');
      const multis = rowsEl.querySelectorAll('.rep-multi');
      for (let i = 0; i < multis.length; i += 1) ChannelMultiSelect.updateSummary(multis[i]);
    }

    async function open() {
      if (refreshBusy) return;
      ready = false;
      saving = false;
      cards = [];
      rowsEl.innerHTML = '';
      setError('');
      if (saveBtn) saveBtn.textContent = '保存';
      updateButtons();
      if (!dlg.open) dlg.showModal();
      try {
        const results = await Promise.all([
          FA.api('/api/cards'),
          FA.api(opts.endpoint),
        ]);
        cards = Array.isArray(results[0]) ? results[0] : [];
        renderRows(results[1] || {});
        ready = true;
      } catch (err) {
        setError(`加载设置失败：${err.message}`);
        FA.toast(`加载设置失败：${err.message}`, true);
        ready = false;
      }
      updateButtons();
    }

    async function save() {
      if (!ready || saving) return;
      saving = true;
      setError('');
      if (saveBtn) {
        saveBtn.textContent = '保存中…';
      }
      updateButtons();
      try {
        await FA.api(opts.endpoint, { method: 'PUT', body: collectConfig() });
        saving = false;
        ready = false;
        if (saveBtn) saveBtn.textContent = '保存';
        updateButtons();
        dlg.close();
        FA.toast('配置已保存，刷新汇总后生效');
      } catch (err) {
        saving = false;
        if (saveBtn) saveBtn.textContent = '保存';
        updateButtons();
        const detail = err.field ? `${err.message}（${err.field}）` : err.message;
        setError(detail);
        FA.toast(`保存失败：${err.message}`, true);
      }
    }

    rowsEl.addEventListener('click', (ev) => {
      const target = ev.target;
      if (!target || !target.closest) return;
      const trigger = target.closest('.rep-multi-trigger');
      if (trigger) {
        const multi = trigger.closest('.rep-multi');
        const panel = multi ? multi.querySelector('.rep-multi-panel') : null;
        if (!panel) return;
        const willOpen = panel.hidden;
        ChannelMultiSelect.closeAllPanels(dlg);
        if (willOpen) {
          panel.hidden = false;
          trigger.setAttribute('aria-expanded', 'true');
        }
        return;
      }
      const clearBtn = target.closest('.rep-multi-clear');
      if (clearBtn) {
        const multi = clearBtn.closest('.rep-multi');
        if (!multi) return;
        const boxes = multi.querySelectorAll('.rep-multi-option input[type="checkbox"]');
        for (let i = 0; i < boxes.length; i += 1) boxes[i].checked = false;
        ChannelMultiSelect.updateSummary(multi);
      }
    });

    rowsEl.addEventListener('change', (ev) => {
      const target = ev.target;
      if (!target || target.type !== 'checkbox') return;
      const multi = target.closest ? target.closest('.rep-multi') : null;
      ChannelMultiSelect.updateSummary(multi);
    });

    rowsEl.addEventListener('input', (ev) => {
      const target = ev.target;
      if (!target || !target.classList || !target.classList.contains('rep-multi-search')) return;
      const multi = target.closest('.rep-multi');
      if (!multi) return;
      const q = String(target.value || '').trim().toLowerCase();
      const options = multi.querySelectorAll('.rep-multi-option');
      for (let i = 0; i < options.length; i += 1) {
        const name = options[i].dataset.name || '';
        options[i].hidden = !!q && !name.includes(q);
      }
    });

    if (saveBtn) saveBtn.addEventListener('click', save);
    if (cancelBtn) cancelBtn.addEventListener('click', () => {
      if (saving) return;
      dlg.close();
    });
    dlg.addEventListener('cancel', (ev) => {
      if (saving) ev.preventDefault();
    });
    dlg.addEventListener('keydown', (ev) => {
      if (ev.key === 'Escape') ChannelMultiSelect.closeAllPanels(dlg);
    });
    dlg.addEventListener('close', () => {
      ready = false;
      saving = false;
      ChannelMultiSelect.closeAllPanels(dlg);
    });

    return { open };
  }

  const assetConfigDialog = createConfigDialog({
    dlgId: 'assetConfigDlg',
    rowsId: 'assetConfigRows',
    errorId: 'assetConfigError',
    saveId: 'assetConfigSave',
    cancelId: 'assetConfigCancel',
    endpoint: '/api/reports/asset-config/assets',
    fields: ASSET_CFG_FIELDS,
  });
  const liabilityConfigDialog = createConfigDialog({
    dlgId: 'liabilityConfigDlg',
    rowsId: 'liabilityConfigRows',
    errorId: 'liabilityConfigError',
    saveId: 'liabilityConfigSave',
    cancelId: 'liabilityConfigCancel',
    endpoint: '/api/reports/asset-config/liabilities',
    fields: LIABILITY_CFG_FIELDS,
  });

  // 关键符号（design §3）：两个弹层的打开入口
  function openAssetConfigDialog() {
    assetConfigDialog.open();
  }

  function openLiabilityConfigDialog() {
    liabilityConfigDialog.open();
  }

  // 点击组件外部区域关闭已展开的渠道多选面板
  document.addEventListener('click', (ev) => {
    const target = ev.target;
    if (target && target.closest && target.closest('.rep-multi')) return;
    ChannelMultiSelect.closeAllPanels(document);
  });

  // ---------- 页签懒加载与事件绑定 ----------

  const tabButtons = document.querySelectorAll('#reportTabs button');
  let assetTabActive = false;
  for (let i = 0; i < tabButtons.length; i += 1) {
    const btn = tabButtons[i];
    if (btn.dataset.tab === 'asset' && btn.classList && btn.classList.contains('active')) {
      assetTabActive = true;
    }
    btn.addEventListener('click', () => {
      if (btn.dataset.tab === 'asset' && !loaded && !loading) {
        loadAssetReport();
      }
    });
  }
  // 带 ?tab=asset 刷新进入时 report.js 已选中资产负债页签，首次直接懒加载
  if (assetTabActive && !loaded && !loading) {
    loadAssetReport();
  }

  const btnAssetConfig = document.getElementById('btnAssetConfig');
  if (btnAssetConfig) btnAssetConfig.addEventListener('click', openAssetConfigDialog);
  const btnLiabilityConfig = document.getElementById('btnLiabilityConfig');
  if (btnLiabilityConfig) btnLiabilityConfig.addEventListener('click', openLiabilityConfigDialog);

  document.getElementById('btnAssetRefresh').addEventListener('click', () => handleAssetRefresh(
    '/api/reports/asset-summary/refresh',
    '更新汇总',
    (r) => (r.processed > 0
      ? `更新汇总完成：处理 ${r.processed} 个月（新增 ${r.inserted}，更新 ${r.updated}）${(r.months || []).length ? `：${(r.months || []).join('、')}` : ''}`
      : `更新汇总完成：无可补充月份（处理 0 个月，新增 0，更新 0）`)
  ));
  document.getElementById('btnAssetRefreshAll').addEventListener('click', () => handleAssetRefresh(
    '/api/reports/asset-summary/refresh-all',
    '重刷所有汇总',
    (r) => (r.processed > 0
      ? `重刷完成：共 ${r.processed} 个月（新增 ${r.inserted}，更新 ${r.updated}）`
      : `重刷完成：无可重算月份（处理 0 个月，新增 0，更新 0）`)
  ));

  bindAssetYearToggle();
})();