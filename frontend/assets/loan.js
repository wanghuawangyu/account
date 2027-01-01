/* 贷款管理页：列表、新增、状态切换、删除（20261216-1248_贷款管理） */

(function () {
  FA.header('loan');

  const table = document.getElementById('loanTable');
  const tbody = table.querySelector('tbody');
  const emptyEl = document.getElementById('empty');
  const dlg = document.getElementById('dlg');
  const form = document.getElementById('dlgForm');

  let cards = [];
  let subjects = [];
  let projects = [];
  let loans = [];      // 列表行（含全字段），编辑弹层回填用
  const delDlg = document.getElementById('delDlg');
  let pendingDelId = null;

  const tabsEl = document.getElementById('loanTabs');
  const filterName = document.getElementById('filterName');
  const filterCard = document.getElementById('filterCard');
  const filterMethod = document.getElementById('filterMethod');
  const state = {
    tab: new URLSearchParams(window.location.search).get('tab') === 'settled' ? 'settled' : 'active',
    sort: 'default',
    filters: { loan_name: '', card_id: '', repayment_method: '' },
  };
  let loadSeq = 0;
  let nameTimer = null;

  async function doDelete(url, okMsg) {
    const res = await FA.api(url, { method: 'DELETE' });
    if (res !== null) FA.toast('删除失败：' + (res.error || '未知错误'), true);
    else {
      delDlg.close();
      FA.toast(okMsg);
    }
    loadLoans();
  }

  document.getElementById('delCancel').addEventListener('click', () => delDlg.close());
  document.getElementById('delDetails').addEventListener('click', () => {
    if (pendingDelId) doDelete(`/api/loans/${pendingDelId}/details`, '明细已删除');
  });
  document.getElementById('delLoan').addEventListener('click', () => {
    if (pendingDelId) doDelete(`/api/loans/${pendingDelId}`, '贷款已删除');
  });

  // 名义年利率：后端按 0.0001% 为 1 单位存储，最多展示 4 位小数
  function ratePercent(v) {
    return (v / 10000).toFixed(4).replace(/0+$/, '').replace(/\.$/, '') + '%';
  }

  // 实际年利率：后端按 0.01% 为 1 单位存储，展示 2 位小数
  function actualRatePercent(v) {
    return (v / 100).toFixed(2) + '%';
  }

  function statusCell(loan) {
    const settled = loan.is_repaid === 1;
    const mark = loan.is_prepayment === 1 ? ' <span class="tag g">提前还款</span>' : '';
    return `<span class="${settled ? 'tag' : ''}" style="${settled ? 'color:var(--muted)' : ''}">${settled ? '已结清' : '进行中'}</span>${mark}`;
  }

  function rowActions(loan) {
    // 有明细的贷款也可删除（用户裁定需二次确认防误删），明细随贷款一并删除
    return `
      <a href="loan_detail.html?id=${loan.id}&mode=view">查看</a>
      <a href="loan_detail.html?id=${loan.id}">更新明细</a>
      <a href="#" data-act="edit" data-id="${loan.id}" data-subject="${FA.esc(loan.subject_id || '')}" data-project="${FA.esc(loan.project_id || '')}">编辑</a>
      <a href="#" data-act="toggle" data-id="${loan.id}" data-repaid="${loan.is_repaid === 1 ? 0 : 1}">${loan.is_repaid === 1 ? '取消已结清' : '标记已结清'}</a>
      <a href="#" data-act="del" data-id="${loan.id}" data-name="${FA.esc(loan.loan_name)}" data-details="${(loan.has_schedule || loan.detail_no) ? 1 : 0}">删除</a>`;
  }

  function fillSelect(sel, list, value, labelOf) {
    sel.innerHTML = '<option value="">未设置</option>' + list
      .map((x) => `<option value="${x.id}" ${x.id === value ? 'selected' : ''}>${FA.esc(labelOf(x))}</option>`)
      .join('');
  }

  function syncTabUrl() {
    const url = new URL(window.location.href);
    url.searchParams.set('tab', state.tab);
    window.history.replaceState(null, '', url.pathname + url.search + url.hash);
  }

  function syncTabs() {
    tabsEl.querySelectorAll('button[data-tab]').forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.tab === state.tab);
    });
  }

  function syncSortHeaders() {
    table.querySelectorAll('th[data-sort]').forEach((th) => {
      const col = th.dataset.sort;
      const label = col === 'rate' ? '年利率' : '实际年利率';
      let arrow = '';
      if (col === 'rate') {
        if (state.sort === 'rate_desc') arrow = ' ▼';
        else if (state.sort === 'rate_asc') arrow = ' ▲';
      } else if (col === 'actual_rate') {
        if (state.sort === 'actual_rate_desc') arrow = ' ▼';
        else if (state.sort === 'actual_rate_asc') arrow = ' ▲';
      }
      th.textContent = label + arrow;
    });
  }

  async function loadMetadata() {
    cards = await FA.api('/api/cards');
    if (!subjects.length) {
      subjects = await FA.api('/api/subjects?active=1');
      projects = await FA.api('/api/projects');
    }
    const loanCards = cards.filter((c) => ['贷款', '信用卡'].includes((c.card_type || '').trim()));
    if (state.filters.card_id && !loanCards.some((c) => c.id === state.filters.card_id)) {
      state.filters.card_id = '';
    }
    filterCard.innerHTML = '<option value="">全部渠道</option>' + loanCards
      .map((c) => `<option value="${c.id}">${FA.esc(c.card_name)}（${FA.esc(c.card_type)}）</option>`)
      .join('');
    filterCard.value = state.filters.card_id;
  }

  async function loadLoans() {
    const seq = ++loadSeq;
    const params = new URLSearchParams();
    params.set('status', state.tab);
    if (state.filters.loan_name) params.set('loan_name', state.filters.loan_name);
    if (state.filters.card_id) params.set('card_id', state.filters.card_id);
    if (state.filters.repayment_method) params.set('repayment_method', state.filters.repayment_method);
    if (state.sort !== 'default') params.set('sort', state.sort);
    try {
      const data = await FA.api(`/api/loans?${params.toString()}`);
      if (seq !== loadSeq) return;
      loans = data;
      renderLoans();
    } catch (err) {
      if (seq !== loadSeq) return;
      FA.toast(err.message, true);
    }
  }

  function renderLoans() {
    syncSortHeaders();
    tbody.innerHTML = loans.map((l) => `
      <tr>
        <td>${FA.esc(l.loan_name)}</td>
        <td>${FA.esc(l.loan_start_date)}</td>
        <td>${FA.esc(l.loan_first_repay_date)}</td>
        <td>${l.loan_repay_day}</td>
        <td>${l.loan_bill_day}</td>
        <td>${l.loan_periods}</td>
        <td class="num">${FA.fen2yuan(l.loan_amount)}</td>
        <td>${FA.esc(l.card_name)}</td>
        <td>${l.interest_periods}</td>
        <td>${FA.esc(l.interest_method)}</td>
        <td>${FA.esc(l.interest_pay_cycle || '按月')}</td>
        <td>${ratePercent(l.interest_rate_year)}</td>
        <td>${l.is_occupy_credits === 1 ? '是' : '否'}</td>
        <td>${FA.esc(l.repayment_method)}</td>
        <td>${FA.esc(l.repayment_cycle)}</td>
        <td>${statusCell(l)}</td>
        <td class="num">${FA.fen2yuan(l.repaid_principal)}</td>
        <td class="num amount-neg">${FA.fen2yuan(l.remain_principal_today)}</td>
        <td class="num">${FA.fen2yuan(l.repaid_interest)}</td>
        <td class="num amount-neg">${FA.fen2yuan(l.remain_interest_today)}</td>
        <td class="num">${FA.fen2yuan(l.prepayment_fee)}</td>
        <td class="num">${actualRatePercent(l.actual_rate_year)}</td>
        <td class="ops">${rowActions(l)}</td>
      </tr>`).join('');
    emptyEl.style.display = loans.length ? 'none' : 'block';
    if (!loans.length) {
      const hasFilter = Boolean(state.filters.loan_name || state.filters.card_id || state.filters.repayment_method);
      emptyEl.textContent = hasFilter
        ? '没有符合条件的贷款'
        : (state.tab === 'settled' ? '暂无已结清的贷款' : '暂无进行中的贷款');
    }
  }

  // 页签：两页共用筛选与排序状态，切换仅改 status 并重新拉取
  tabsEl.addEventListener('click', (e) => {
    const btn = e.target.closest('button[data-tab]');
    if (!btn || btn.dataset.tab === state.tab) return;
    state.tab = btn.dataset.tab;
    syncTabs();
    syncTabUrl();
    loadLoans();
  });

  // 筛选：名称防抖 200ms；渠道/还款方式变更立即拉取；过滤由后端完成
  filterName.addEventListener('input', () => {
    const val = filterName.value.trim();
    if (val === state.filters.loan_name) return;
    state.filters.loan_name = val;
    clearTimeout(nameTimer);
    nameTimer = setTimeout(loadLoans, 200);
  });
  filterCard.addEventListener('change', () => {
    state.filters.card_id = filterCard.value;
    loadLoans();
  });
  filterMethod.addEventListener('change', () => {
    state.filters.repayment_method = filterMethod.value;
    loadLoans();
  });

  // 排序：点击年利率 / 实际年利率表头三态循环（降序 → 升序 → 默认）
  table.querySelector('thead').addEventListener('click', (e) => {
    const th = e.target.closest('th[data-sort]');
    if (!th) return;
    const col = th.dataset.sort;
    const desc = col === 'rate' ? 'rate_desc' : 'actual_rate_desc';
    const asc = col === 'rate' ? 'rate_asc' : 'actual_rate_asc';
    if (state.sort === desc) state.sort = asc;
    else if (state.sort === asc) state.sort = 'default';
    else state.sort = desc;
    syncSortHeaders();
    loadLoans();
  });

  // 行内操作（事件委托）
  tbody.addEventListener('click', async (e) => {
    const a = e.target.closest('a[data-act]');
    if (!a) return;
    e.preventDefault();
    const id = a.dataset.id;
    if (a.dataset.act === 'edit') {
      const loan = loans.find((l) => l.id === id);
      if (!loan) return;
      openEdit(loan);
      return;
    }
    if (a.dataset.act === 'del') {
      const name = a.dataset.name;
      pendingDelId = id;
      document.getElementById('delMsg').textContent = `请选择删除方式：「${name}」`;
      delDlg.showModal();
      return;
    }
    if (a.dataset.act === 'toggle') {
      try {
        await FA.api(`/api/loans/${id}`, {
          method: 'PUT',
          body: { is_repaid: Number(a.dataset.repaid) },
        });
        FA.toast(a.dataset.repaid === '1' ? '已标记为已结清' : '已标记为进行中');
        loadLoans();
      } catch (err) {
        FA.toast(err.message, true);
      }
    }
  });

  // 新增表单
  document.getElementById('addBtn').addEventListener('click', () => {
    const loanCards = cards.filter((c) => ['贷款', '信用卡'].includes((c.card_type || '').trim()));
    document.getElementById('f_card').innerHTML = loanCards
      .map((c) => `<option value="${c.id}">${FA.esc(c.card_name)}（${FA.esc(c.card_type)}）</option>`)
      .join('');
    applyDaysFromCard(fCardEl, fBillDayEl, fRepayDayEl, fFirstRepayEl, true);
    form.querySelector('.dlg-head').textContent = '新增贷款';
    // 起算日期：接入 FA.date（失焦格式化 + 提交时补全年份，与其他页面口径一致）
    FA.date.bind(document.getElementById('f_start'));
    FA.date.bind(document.getElementById('f_first_repay'));
    fillSelect(document.getElementById('f_subject'), subjects, '', (x) => x.subject_name);
    fillSelect(document.getElementById('f_project'), projects, '', (x) => x.project_name);
    dlg.showModal();
  });

  // 编辑弹层：名称始终可改；无明细贷款可改全部属性，有明细仅名称/科目/项目
  const editDlg = document.getElementById('editDlg');
  const editForm = document.getElementById('editForm');
  const editFullWrap = document.getElementById('editFull');
  const editHint = document.getElementById('editHint');
  let editingId = null;
  let editingFull = false;

  function openEdit(loan) {
    editingId = loan.id;
    // 与后端锁定条件一致：有计划行或已有利息批次号 → 仅名称/科目/项目/是否占用额度；否则全字段可编辑
    editingFull = !(loan.has_schedule || loan.detail_no);
    document.getElementById('editTitle').textContent = editingFull
      ? '编辑贷款'
      : '编辑贷款 · 名称/科目/项目/是否占用额度';
    editFullWrap.style.display = editingFull ? '' : 'none';
    editHint.textContent = editingFull
      ? '该贷款尚未产生明细，全部属性可修改；保存后进入「更新明细」按新参数生成期次明细。'
      : '仅可编辑贷款名称、利息科目、项目与是否占用额度；期数、金额、利率等其余核心参数不可修改。保存后该贷款存量明细说明与科目/项目同步更新。';
    document.getElementById('e_name').value = loan.loan_name;
    document.getElementById('e_occupy').value = String(loan.is_occupy_credits);
    if (editingFull) {
      document.getElementById('e_start').value = loan.loan_start_date;
      document.getElementById('e_first_repay').value = loan.loan_first_repay_date;
      document.getElementById('e_periods').value = loan.loan_periods;
      document.getElementById('e_amount').value = (loan.loan_amount / 100).toFixed(2);
      const loanCards = cards.filter((c) => ['贷款', '信用卡'].includes((c.card_type || '').trim()));
      document.getElementById('e_card').innerHTML = loanCards
        .map((c) => `<option value="${c.id}" ${c.id === loan.card_id ? 'selected' : ''}>${FA.esc(c.card_name)}（${FA.esc(c.card_type)}）</option>`)
        .join('');
      eRepayDayEl.value = loan.loan_repay_day;
      eBillDayEl.value = loan.loan_bill_day;
      delete eRepayDayEl.dataset.auto;
      delete eBillDayEl.dataset.auto;
      document.getElementById('e_method').value = loan.interest_method;
      document.getElementById('e_rate').value = rateToInput(loan.rate_type, loan.interest_rate_year);
      document.getElementById('e_rate_type').value = loan.rate_type;
      document.getElementById('e_repay').value = loan.repayment_method;
      document.getElementById('e_cycle').value = loan.repayment_cycle;
      document.getElementById('e_pay').value = loan.interest_pay_cycle || '按月';
      syncEditRateLabel();
      FA.date.bind(document.getElementById('e_start'));
      FA.date.bind(document.getElementById('e_first_repay'));
    }
    fillSelect(document.getElementById('e_subject'), subjects, loan.subject_id || '', (x) => x.subject_name);
    fillSelect(document.getElementById('e_project'), projects, loan.project_id || '', (x) => x.project_name);
    editDlg.showModal();
  }

  // 利率方式联动标签：年/月/日/季利率（新增与编辑弹层共用）
  function bindRateLabel(selectId, inputId) {
    const label = document.querySelector(`label[for="${inputId}"]`);
    const sync = () => {
      const rt = document.getElementById(selectId).value;
      label.textContent = rt === '年利率' ? '年利率（%）*' : `${rt}（%）*`;
    };
    document.getElementById(selectId).addEventListener('change', sync);
    return sync;
  }
  const syncRateLabel = bindRateLabel('f_rate_type', 'f_rate');
  const syncEditRateLabel = bindRateLabel('e_rate_type', 'e_rate');
  syncRateLabel();

  // 贷款自身每月还款日/账单日：默认带出渠道配置，缺失或非法时回退首期还款日
  function parseCardDay(v, fallback) {
    const m = String(v ?? '').trim().replace(/\s/g, '').match(/^(\d{1,2})日?$/);
    if (!m) return fallback;
    const n = Number(m[1]);
    return n >= 1 && n <= 31 ? n : fallback;
  }

  function dayFromDateInput(el) {
    const m = String(el?.value || '').trim().match(/(\d{1,2})$/);
    const n = m ? Number(m[1]) : NaN;
    return n >= 1 && n <= 31 ? n : 1;
  }

  function channelDays(cardId, firstRepayEl) {
    const card = cards.find((c) => c.id === cardId);
    const firstDay = dayFromDateInput(firstRepayEl);
    const repay = parseCardDay(card?.card_repayment_day, firstDay);
    const bill = parseCardDay(card?.card_bill_day, repay);
    return { bill, repay };
  }

  function applyDaysFromCard(cardEl, billEl, repayEl, firstRepayEl, force) {
    const { bill, repay } = channelDays(cardEl.value, firstRepayEl);
    if (force || !billEl.value || billEl.value === billEl.dataset.auto) billEl.value = String(bill);
    if (force || !repayEl.value || repayEl.value === repayEl.dataset.auto) repayEl.value = String(repay);
    billEl.dataset.auto = String(bill);
    repayEl.dataset.auto = String(repay);
  }

  function readDayInput(id, label) {
    const raw = document.getElementById(id).value.trim();
    if (!/^\d{1,2}$/.test(raw)) {
      FA.toast(`${label}必须为 1~31 的整数`, true);
      return null;
    }
    const n = Number(raw);
    if (n < 1 || n > 31) {
      FA.toast(`${label}必须在 1~31 之间`, true);
      return null;
    }
    return n;
  }

  const fCardEl = document.getElementById('f_card');
  const fBillDayEl = document.getElementById('f_bill_day');
  const fRepayDayEl = document.getElementById('f_repay_day');
  const fFirstRepayEl = document.getElementById('f_first_repay');
  const eCardEl = document.getElementById('e_card');
  const eBillDayEl = document.getElementById('e_bill_day');
  const eRepayDayEl = document.getElementById('e_repay_day');
  const eFirstRepayEl = document.getElementById('e_first_repay');
  fCardEl.addEventListener('change', () => applyDaysFromCard(fCardEl, fBillDayEl, fRepayDayEl, fFirstRepayEl, true));
  fFirstRepayEl.addEventListener('change', () => applyDaysFromCard(fCardEl, fBillDayEl, fRepayDayEl, fFirstRepayEl, false));
  eCardEl.addEventListener('change', () => applyDaysFromCard(eCardEl, eBillDayEl, eRepayDayEl, eFirstRepayEl, true));
  eFirstRepayEl.addEventListener('change', () => applyDaysFromCard(eCardEl, eBillDayEl, eRepayDayEl, eFirstRepayEl, false));

  // 存储年利率（0.0001% 为 1 单位）回填为录入单位（年×1、月×12、日×360、季×4）
  function rateToInput(rateType, annualFen) {
    const div = { '年利率': 1, '月利率': 12, '日利率': 360, '季利率': 4 }[rateType] || 1;
    return (annualFen / 10000 / div).toFixed(4).replace(/0+$/, '').replace(/\.$/, '');
  }

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const fen = FA.yuan2fen(document.getElementById('f_amount').value);
    if (!fen || fen <= 0) return FA.toast('贷款金额必须为正数', true);
    const rate = Math.round(Number(document.getElementById('f_rate').value) * 10000);
    const periods = Number(document.getElementById('f_periods').value);
    if (!(periods >= 1 && periods <= 600)) return FA.toast('期数必须在 1~600 之间', true);
    if (!(rate >= 0 && rate <= 1000000)) return FA.toast('年利率必须在 0~100% 之间', true);
    const startRes = FA.date.read(document.getElementById('f_start'), { allowEmpty: false });
    if (!startRes.ok) return FA.toast(FA.date.hint, true);
    const firstRes = FA.date.read(document.getElementById('f_first_repay'), { allowEmpty: false });
    if (!firstRes.ok) return FA.toast(FA.date.hint, true);
    if (firstRes.value <= startRes.value) return FA.toast('首期还款日必须晚于起算日期', true);
    const billDay = readDayInput('f_bill_day', '账单日');
    if (billDay === null) return;
    const repayDay = readDayInput('f_repay_day', '每月还款日');
    if (repayDay === null) return;
    try {
      await FA.api('/api/loans', {
        method: 'POST',
        body: {
          loan_name: document.getElementById('f_name').value.trim(),
          loan_start_date: startRes.value,
          loan_first_repay_date: firstRes.value,
          loan_periods: periods,
          loan_amount: fen,
          loan_bill_day: billDay,
          loan_repay_day: repayDay,
          card_id: document.getElementById('f_card').value,
          interest_method: document.getElementById('f_method').value,
          interest_rate_year: rate,
          rate_type: document.getElementById('f_rate_type').value,
          repayment_method: document.getElementById('f_repay').value,
          repayment_cycle: document.getElementById('f_cycle').value,
          interest_pay_cycle: document.getElementById('f_pay').value,
          is_occupy_credits: Number(document.getElementById('f_occupy').value),
          subject_id: document.getElementById('f_subject').value || null,
          project_id: document.getElementById('f_project').value || null,
        },
      });
      FA.toast('贷款已创建，点「更新明细」生成期次明细');
      dlg.close();
      loadLoans();
    } catch (err) {
      FA.toast(err.message, true);
    }
  });

  // 编辑弹层提交：无明细走全字段；有明细仅名称/科目/项目/是否占用额度
  editForm.addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      if (editingFull) {
        const name = document.getElementById('e_name').value.trim();
        if (!name) return FA.toast('贷款名称不能为空', true);
        const fen = FA.yuan2fen(document.getElementById('e_amount').value);
        if (!fen || fen <= 0) return FA.toast('贷款金额必须为正数', true);
        const rate = Math.round(Number(document.getElementById('e_rate').value) * 10000);
        const periods = Number(document.getElementById('e_periods').value);
        if (!(periods >= 1 && periods <= 600)) return FA.toast('期数必须在 1~600 之间', true);
        if (!(rate >= 0 && rate <= 1000000)) return FA.toast('年利率必须在 0~100% 之间', true);
        const startRes = FA.date.read(document.getElementById('e_start'), { allowEmpty: false });
        if (!startRes.ok) return FA.toast(FA.date.hint, true);
        const firstRes = FA.date.read(document.getElementById('e_first_repay'), { allowEmpty: false });
        if (!firstRes.ok) return FA.toast(FA.date.hint, true);
        if (firstRes.value <= startRes.value) return FA.toast('首期还款日必须晚于起算日期', true);
        const billDay = readDayInput('e_bill_day', '账单日');
        if (billDay === null) return;
        const repayDay = readDayInput('e_repay_day', '每月还款日');
        if (repayDay === null) return;
        await FA.api(`/api/loans/${editingId}/basic`, {
          method: 'PUT',
          body: {
            loan_name: name,
            loan_start_date: startRes.value,
            loan_first_repay_date: firstRes.value,
            loan_periods: periods,
            loan_amount: fen,
            loan_bill_day: billDay,
            loan_repay_day: repayDay,
            card_id: document.getElementById('e_card').value,
            interest_method: document.getElementById('e_method').value,
            interest_rate_year: rate,
            rate_type: document.getElementById('e_rate_type').value,
            repayment_method: document.getElementById('e_repay').value,
            repayment_cycle: document.getElementById('e_cycle').value,
            interest_pay_cycle: document.getElementById('e_pay').value,
            is_occupy_credits: Number(document.getElementById('e_occupy').value),
            subject_id: document.getElementById('e_subject').value || null,
            project_id: document.getElementById('e_project').value || null,
          },
        });
        FA.toast('贷款属性已更新，点「更新明细」按新参数生成期次');
      } else {
        const name = document.getElementById('e_name').value.trim();
        if (!name) return FA.toast('贷款名称不能为空', true);
        await FA.api(`/api/loans/${editingId}/basic`, {
          method: 'PUT',
          body: {
            loan_name: name,
            subject_id: document.getElementById('e_subject').value || null,
            project_id: document.getElementById('e_project').value || null,
            is_occupy_credits: Number(document.getElementById('e_occupy').value),
          },
        });
        FA.toast('名称/科目/项目/是否占用额度已更新，存量明细说明已同步');
      }
      editDlg.close();
      loadLoans();
    } catch (err) {
      FA.toast(err.message, true);
    }
  });

  async function init() {
    syncTabs();
    syncTabUrl();
    syncSortHeaders();
    try {
      await loadMetadata();
    } catch (err) {
      FA.toast(err.message, true);
    }
    await loadLoans();
  }

  init();
})();
