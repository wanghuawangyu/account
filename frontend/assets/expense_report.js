/* 报表汇总-费用汇总页面脚本：仅渲染接口返回结果，前端不做金额汇总计算 */
(function initExpenseReportPage() {
  let loaded = false;
  let loading = false;
  let refreshBusy = false;

  // ---------- 表格渲染 ----------

  function safeAmount(value) {
    const n = Number(value == null ? 0 : value);
    return Number.isFinite(n) ? n : 0;
  }

  function amountCellHtml(value) {
    const fen = safeAmount(value);
    const text = FA.fen2yuan(fen);
    const cls = fen < 0 ? 'rep-cell rep-num amount-neg' : 'rep-cell rep-num';
    return `<td class="${cls}" title="${FA.esc(text)}">${FA.esc(text)}</td>`;
  }

  function textCellHtml(text, extraCls) {
    const full = text == null ? '' : String(text);
    const cls = ['rep-cell', 'rep-text', extraCls || ''].filter(Boolean).join(' ');
    return `<td class="${cls}" title="${FA.esc(full)}"><div class="rep-clip">${FA.esc(full)}</div></td>`;
  }

  function yearToggleCellHtml(year, expanded) {
    const label = `${year} 年合计`;
    const tip = expanded ? `${label}（点击折叠）` : `${label}（点击展开）`;
    const cls = 'rep-cell rep-text rep-sticky-col rep-month';
    return `<td class="${cls}"><button type="button" class="rep-year-toggle" data-year="${FA.esc(year)}" aria-expanded="${expanded}" title="${FA.esc(tip)}"><span class="rep-year-arrow">${expanded ? '▾' : '▸'}</span><span>${FA.esc(label)}</span></button></td>`;
  }

  function renderExpenseReport(data) {
    const table = document.getElementById('expenseSummaryTable');
    const thead = table.querySelector('thead');
    const tbody = table.querySelector('tbody');
    const wrap = document.getElementById('expenseWrap');
    const empty = document.getElementById('expenseEmpty');
    const subjects = (data && data.subjects) || [];
    const years = (data && data.years) || [];

    const headCells = `<th class="rep-cell rep-text rep-sticky-col rep-month">年月</th>` + subjects.map((s) =>
      `<th class="rep-cell rep-num rep-th" title="${FA.esc(s.subject_name)}"><div class="rep-clip">${FA.esc(s.subject_name)}</div></th>`
    ).join('');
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
    for (let yi = 0; yi < years.length; yi += 1) {
      const y = years[yi];
      const year = Number(y.year);
      const expanded = year === currentYear;
      const months = y.months || [];
      const total = y.total || {};
      const totalCells = [yearToggleCellHtml(y.year, expanded)].concat(subjects.map((s) =>
        amountCellHtml(total[s.subject_id])
      )).join('');
      rows.push(`<tr class="rep-total-row rep-year-start rep-year-toggle-row" data-year="${FA.esc(y.year)}">${totalCells}</tr>`);
      for (let mi = 0; mi < months.length; mi += 1) {
        const m = months[mi];
        const label = `${y.year}-${String(m.month).padStart(2, '0')}`;
        const monthValues = m.values || {};
        const cells = [textCellHtml(label, 'rep-sticky-col rep-month')].concat(subjects.map((s) =>
          amountCellHtml(monthValues[s.subject_id])
        )).join('');
        rows.push(`<tr class="rep-month-row" data-year="${FA.esc(y.year)}" data-month="${FA.esc(m.month)}"${expanded ? '' : ' hidden'}>${cells}</tr>`);
      }
    }
    tbody.innerHTML = rows.join('');
  }

  function toggleExpenseYear(btn) {
    const tbody = document.querySelector('#expenseSummaryTable tbody');
    if (!tbody) return;
    const year = btn.dataset.year;
    const expanded = btn.getAttribute('aria-expanded') === 'true';
    const next = !expanded;
    btn.setAttribute('aria-expanded', String(next));
    const arrow = btn.querySelector('.rep-year-arrow');
    if (arrow) arrow.textContent = next ? '▾' : '▸';
    const label = `${year} 年合计`;
    btn.title = next ? `${label}（点击折叠）` : `${label}（点击展开）`;
    const monthRows = tbody.querySelectorAll('tr.rep-month-row');
    for (let i = 0; i < monthRows.length; i += 1) {
      const row = monthRows[i];
      if (row.dataset.year === year) row.hidden = !next;
    }
  }

  function bindExpenseYearToggle() {
    const tbody = document.querySelector('#expenseSummaryTable tbody');
    if (!tbody || tbody.dataset.yearToggleBound === '1') return;
    tbody.dataset.yearToggleBound = '1';
    tbody.addEventListener('click', (ev) => {
      const btn = ev.target.closest ? ev.target.closest('.rep-year-toggle') : null;
      if (btn) toggleExpenseYear(btn);
    });
  }

  async function loadExpenseReport() {
    if (loading) return false;
    loading = true;
    try {
      const data = await FA.api('/api/reports/expense-summary');
      renderExpenseReport(data);
      loaded = true;
      return true;
    } catch (err) {
      FA.toast(`加载费用汇总失败：${err.message}`, true);
      return false;
    } finally {
      loading = false;
    }
  }

  // ---------- 刷新按钮 ----------

  function setExpenseRefreshBusy(busy) {
    refreshBusy = busy;
    const ids = ['btnExpenseRefresh', 'btnExpenseRefreshAll'];
    for (let i = 0; i < ids.length; i += 1) {
      const btn = document.getElementById(ids[i]);
      if (btn) btn.disabled = busy;
    }
  }

  async function handleExpenseRefresh(url, actionName, okText) {
    if (refreshBusy) return;
    setExpenseRefreshBusy(true);
    try {
      const result = await FA.api(url, { method: 'POST' });
      FA.toast(okText(result));
      await loadExpenseReport();
    } catch (err) {
      FA.toast(`${actionName}失败：${err.message}`, true);
    } finally {
      setExpenseRefreshBusy(false);
    }
  }

  // ---------- 页签懒加载与事件绑定 ----------

  const tabButtons = document.querySelectorAll('#reportTabs button');
  let expenseTabActive = false;
  for (let i = 0; i < tabButtons.length; i += 1) {
    const btn = tabButtons[i];
    if (btn.dataset.tab === 'expense' && btn.classList && btn.classList.contains('active')) {
      expenseTabActive = true;
    }
    btn.addEventListener('click', () => {
      if (btn.dataset.tab === 'expense' && !loaded && !loading) {
        loadExpenseReport();
      }
    });
  }
  // 带 ?tab=expense 刷新进入时 report.js 已选中费用汇总页签，首次直接懒加载
  if (expenseTabActive && !loaded && !loading) {
    loadExpenseReport();
  }

  document.getElementById('btnExpenseRefresh').addEventListener('click', () => handleExpenseRefresh(
    '/api/reports/expense-summary/refresh',
    '更新汇总',
    (r) => (r.processed > 0
      ? `更新汇总完成：处理 ${r.processed} 个月（新增 ${r.inserted}，更新 ${r.updated}）${(r.months || []).length ? `：${(r.months || []).join('、')}` : ''}`
      : `更新汇总完成：无可补充月份（处理 0 个月，新增 0，更新 0）`)
  ));
  document.getElementById('btnExpenseRefreshAll').addEventListener('click', () => handleExpenseRefresh(
    '/api/reports/expense-summary/refresh-all',
    '重刷所有汇总',
    (r) => (r.processed > 0
      ? `重刷完成：共 ${r.processed} 个月（新增 ${r.inserted}，更新 ${r.updated}）`
      : `重刷完成：无可重算月份（处理 0 个月，新增 0，更新 0）`)
  ));

  bindExpenseYearToggle();
})();