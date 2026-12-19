/* 贷款明细页：查看 / 更新明细（预览、行内编辑、提前还款、提交） */

(function () {
  const params = new URLSearchParams(location.search);
  const id = params.get('id');
  const viewMode = params.get('mode') === 'view';

  FA.header(viewMode ? 'loan' : 'loan');
  document.getElementById('pageTitle').textContent =
    viewMode ? '查看明细（只读）' : '更新明细';

  const tbody = document.querySelector('#planTable tbody');
  const emptyEl = document.getElementById('empty');
  const headCard = document.getElementById('headCard');
  const prepayPanel = document.getElementById('prepayPanel');

  let loan = null;
  let rows = [];        // 当前展示行（预览结果或库内现值）
  let viewRows = [];    // 按 seq 合并后的展示行（同月本金+利息一行）
  let prepay = null;    // 提前还款输入（预览前为 null）
  let lastRateAdjust = null; // 利率调整（预览带过则提交沿用，防面板关闭丢参）

  const thisMonthFirst = FA.today().slice(0, 8) + '01';

  function editableOf(row) {
    return !viewMode && row.editable !== false && String(row.book_date || '') >= thisMonthFirst;
  }

  // 本期利率（年化）= 当期利息 ÷ 本期本金（计息基数）× 12；基数为 0 显示「-」
  function periodRate(r) {
    if (!r.base_principal) return '-';
    const annual = (r.interest / r.base_principal) * 12 * 100;
    return annual.toFixed(2) + '%';
  }

  function rowHtml(r, idx) {
    const del = r.mark === 'delete';
    const ins = r.mark === 'insert';
    const cls = del ? ' class="row-del"' : ins ? ' class="row-ins"' : '';
    const amtCls = (r.principal < 0 || r.interest < 0) ? 'amount-neg' : '';
    const editBtn = editableOf(r)
      ? `<a href="#" data-act="edit" data-idx="${idx}">修改</a>`
      : `<span style="color:var(--muted);font-size:12px">历史明细不可修改</span>`;
    return `
      <tr${cls} data-seq="${r.seq}">
        <td>${r.seq >= 100000 ? '提前还款' : r.seq}</td>
        <td>${FA.esc(r.book_date)}${del ? ' <span class="tag o">提交后删除</span>' : ''}</td>
        <td>${FA.esc(r.period_date)}</td>
        <td class="num ${amtCls}">${FA.fen2yuan(-r.principal)}</td>
        <td class="num ${amtCls}">${FA.fen2yuan(-r.interest)}</td>
        <td class="num ${amtCls}">${FA.fen2yuan(-(r.principal + r.interest))}</td>
        <td class="num">${FA.fen2yuan(r.base_principal)}</td>
        <td class="num">${periodRate(r)}</td>
        <td>${r.is_repaid ? '<span class="tag g">已还</span>' : '<span style="color:var(--muted)">未还</span>'}</td>
        <td>${editBtn}</td>
      </tr>`;
  }

  // 同 seq 的本金行 + 利息行合并为一期一行（增量 II：API 按 seq 拆两条，展示合并）
  function render() {
    const groups = new Map();
    for (const r of rows) {
      if (!groups.has(r.seq)) groups.set(r.seq, []);
      groups.get(r.seq).push(r);
    }
    viewRows = [...groups.values()].map((g) => {
      const p = g.find((r) => r.principal !== 0) || g[0];
      const i = g.find((r) => r.interest !== 0) || g[0];
      // 待删除行保留原位标红；其余行取金额与标记
      const del = g.some((r) => r.mark === 'delete');
      const ins = g.some((r) => r.mark === 'insert');
      const editable = g.some((r) => editableOf(r));
      return {
        seq: p.seq,
        period_date: p.period_date,
        book_date: p.book_date,
        principal: p.principal,
        interest: i.interest,
        desc_principal: p.desc_principal,
        desc_interest: i.desc_interest,
        principal_detail_id: p.principal_detail_id,
        interest_detail_id: i.interest_detail_id,
        base_principal: p.base_principal || i.base_principal || 0,
        is_repaid: g.some((r) => r.is_repaid),
        mark: del ? 'delete' : ins ? 'insert' : 'keep',
        kind: 'period',
        editable,
      };
    }).sort((a, b) =>
      a.book_date < b.book_date ? -1 : a.book_date > b.book_date ? 1 : a.seq - b.seq);
    document.getElementById('planTitle').textContent = loan
      ? `${loan.loan_name} ${loan.loan_periods}期 放款${loan.loan_start_date}`
      : '';
    tbody.innerHTML = viewRows.map((r, idx) => rowHtml(r, idx)).join('');
    emptyEl.style.display = viewRows.length ? 'none' : 'block';
  }

  function renderHead(head, actualRate) {
    if (!head) return;
    document.getElementById('hName').textContent = head.loan_name;
    document.getElementById('hCard').textContent = head.card_name;
    document.getElementById('hPeriods').textContent = head.loan_periods;
    document.getElementById('hRate').textContent = (head.interest_rate_year / 100).toFixed(2);
    document.getElementById('hBillDay').textContent = head.loan_bill_day ?? '-';
    document.getElementById('hRemain').textContent = FA.fen2yuan(head.remain_principal || 0);
    document.getElementById('hInterestPeriods').textContent = head.interest_periods;
    document.getElementById('hFee').textContent = FA.fen2yuan(head.prepayment_fee || 0);
    document.getElementById('hPrepay').textContent = head.is_prepayment === 1 ? '是' : '否';
    // 实际年利率（万分位 → 两位小数百分比；预览后可见，信用卡分期后期高于名义利率）
    if (actualRate !== undefined && actualRate !== null) {
      document.getElementById('hActualRate').textContent = (actualRate / 100).toFixed(2) + '%';
    }
    // 变更记录（change_log：改期数/改利率/提前还款等历史）
    const logEl = document.getElementById('hChangeLog');
    if (head.change_log) {
      logEl.textContent = head.change_log;
      logEl.style.display = 'block';
    } else {
      logEl.style.display = 'none';
    }
    if (viewMode) {
      document.getElementById('previewBtn').style.display = 'none';
      document.getElementById('submitBtn').style.display = 'none';
      document.getElementById('prepayBtn').style.display = 'none';
      document.getElementById('rateBtn').style.display = 'none';
    }
  }

  async function load() {
    const data = await FA.api(`/api/loans/${id}/details`);
    rows = data;
    // 头部汇总（期数/利率/剩余取 loan 列表接口）
    const loans = await FA.api('/api/loans');
    loan = loans.find((l) => l.id === id);
    renderHead({
      loan_name: loan.loan_name,
      card_name: loan.card_name,
      loan_periods: loan.loan_periods,
      interest_rate_year: loan.interest_rate_year,
      loan_bill_day: loan.loan_bill_day,
      remain_principal: loan.remain_principal,
      interest_periods: loan.interest_periods,
      prepayment_fee: loan.prepayment_fee,
      is_prepayment: loan.is_prepayment,
      change_log: loan.change_log || '',
    });
    render();
  }

  // 提前还款面板（日期接入 FA.date：失焦格式化 + 提交补全年份）
  document.getElementById('prepayBtn').addEventListener('click', () => {
    if (viewMode) return;
    prepayPanel.style.display = prepayPanel.style.display === 'none' ? 'block' : 'none';
    FA.date.bind(document.getElementById('pDate'));
  });

  // 利率调整面板（增量 IV：生效日期 + 新年利率，日期接入 FA.date）
  const ratePanel = document.getElementById('ratePanel');
  document.getElementById('rateBtn').addEventListener('click', () => {
    if (viewMode) return;
    ratePanel.style.display = ratePanel.style.display === 'none' ? 'block' : 'none';
    FA.date.bind(document.getElementById('rDate'));
  });
  document.getElementById('pMode').addEventListener('change', () => {
    document.getElementById('pRemainWrap').style.display =
      document.getElementById('pMode').value === '缩短期限' ? 'flex' : 'none';
  });

  function collectPrepay() {
    if (prepayPanel.style.display === 'none') return null;
    const dateRes = FA.date.read(document.getElementById('pDate'), { allowEmpty: false });
    if (!dateRes.ok) throw new Error(FA.date.hint);
    const principal = FA.yuan2fen(document.getElementById('pPrincipal').value);
    if (!principal || principal <= 0) throw new Error('本次本金必须为正数');
    const fee = FA.yuan2fen(document.getElementById('pFee').value) || 0;
    const mode = document.getElementById('pMode').value;
    const input = { date: dateRes.value, principal, fee, mode };
    if (mode === '缩短期限') {
      const rp = Number(document.getElementById('pRemain').value);
      if (!(rp >= 1)) throw new Error('缩短期限时剩余期数必须 ≥ 1');
      input.remain_periods = rp;
    }
    return input;
  }

  // 预览：全部参数取自界面当前状态（提前还款/利率调整/行编辑），不用库内旧值
  document.getElementById('previewBtn').addEventListener('click', async () => {
    const body = {
      rows: [],
    };
    try {
      body.prepayment = collectPrepay();
    } catch (err) {
      return FA.toast(err.message, true);
    }
    // 利率调整面板（增量 IV）：填了就带上（生效日期 + 新年利率）
    const ratePanel = document.getElementById('ratePanel');
    if (ratePanel.style.display !== 'none') {
      const d = document.getElementById('rDate').value.trim();
      const rt = document.getElementById('rRate').value.trim();
      if (!d) return FA.toast('请填写利率调整生效日期', true);
      if (!(Number(rt) >= 0 && Number(rt) <= 100)) return FA.toast('年利率必须在 0~100% 之间', true);
      const ra = { date: d, interest_rate_year: Math.round(Number(rt) * 100) };
      const rp = document.getElementById('rPrincipal').value.trim();
      const ri = document.getElementById('rInterest').value.trim();
      if (rp) ra.real_principal = FA.yuan2fen(rp);
      if (ri) ra.real_interest = FA.yuan2fen(ri);
      body.rate_adjust = ra;
    }
    lastRateAdjust = body.rate_adjust || null;
    try {
      const out = await FA.api(`/api/loans/${id}/detail-preview`, { method: 'POST', body });
      rows = out.rows;
      renderHead({
        loan_name: loan.loan_name,
        card_name: loan.card_name,
        // 头部展示用户本次输入的期数/年利率（未提交不落库，提交前展示输入值）
        loan_periods: body.loan_periods ?? loan.loan_periods,
        interest_rate_year: body.interest_rate_year ?? loan.interest_rate_year,
        remain_principal: out.summary.remain_principal,
        interest_periods: out.summary.interest_periods,
        prepayment_fee: out.summary.prepayment_fee,
        is_prepayment: prepay ? 1 : loan.is_prepayment,
        change_log: loan ? (loan.change_log || '') : '',
      }, out.summary.actual_rate_year);
      render();
      FA.toast(`预览完成：${rows.length} 行，剩余本金 ${FA.fen2yuan(out.summary.remain_principal)}`);
    } catch (err) {
      FA.toast(err.message, true);
    }
  });

  // 行内编辑
  const rowDlg = document.getElementById('rowDlg');
  const rowForm = document.getElementById('rowForm');
  let editingIdx = -1;

  tbody.addEventListener('click', (e) => {
    const a = e.target.closest('a[data-act="edit"]');
    if (!a) return;
    e.preventDefault();
    const r = viewRows[Number(a.dataset.idx)];
    if (!editableOf(r)) return;
    editingIdx = Number(a.dataset.idx);
    FA.date.bind(document.getElementById('r_date'));
    document.getElementById('r_date').value = r.book_date;
    document.getElementById('r_descP').value = r.desc_principal;
    document.getElementById('r_descI').value = r.desc_interest;
    document.getElementById('r_principal').value = (r.principal / 100).toFixed(2);
    document.getElementById('r_interest').value = (r.interest / 100).toFixed(2);
    rowDlg.showModal();
  });

  rowForm.addEventListener('submit', (e) => {
    e.preventDefault();
    const r = viewRows[editingIdx];
    const dateRes = FA.date.read(document.getElementById('r_date'), { allowEmpty: false });
    if (!dateRes.ok) return FA.toast(FA.date.hint, true);
    const principal = FA.yuan2fen(document.getElementById('r_principal').value);
    const interest = FA.yuan2fen(document.getElementById('r_interest').value);
    if (isNaN(principal) || isNaN(interest)) return FA.toast('金额需为非负数（元）', true);
    r.book_date = dateRes.value;
    r.desc_principal = document.getElementById('r_descP').value.trim();
    r.desc_interest = document.getElementById('r_descI').value.trim();
    r.principal = principal;
    r.interest = interest;
    r.mark = 'update';
    rowDlg.close();
    render();
  });

  // 提交：合并行还原为 API 拆分格式（每 seq 两条，seq 对齐校验要求）
  document.getElementById('submitBtn').addEventListener('click', async () => {
    if (!viewRows.length) return FA.toast('请先「预览」生成明细', true);
    const body = {
      rows: viewRows.flatMap((r) => {
        const out = [];
        if (r.principal !== 0) {
          out.push({ seq: r.seq, principal_detail_id: r.principal_detail_id, interest_detail_id: null, book_date: r.book_date, principal: r.principal, interest: 0, mark: r.mark });
        }
        if (r.interest !== 0) {
          out.push({ seq: r.seq, principal_detail_id: null, interest_detail_id: r.interest_detail_id, book_date: r.book_date, principal: 0, interest: r.interest, mark: r.mark });
        }
        return out;
      }),
    };
    // 利率调整：面板开着读面板；关了则沿用预览带过的 lastRateAdjust
    // （防「预览→关面板→提交」丢 rate_adjust 被历史保护拦截、金额不落库）
    const ratePanel = document.getElementById('ratePanel');
    if (ratePanel.style.display !== 'none') {
      const d = document.getElementById('rDate').value.trim();
      const rt = document.getElementById('rRate').value.trim();
      if (!d) return FA.toast('请填写利率调整生效日期', true);
      if (!(Number(rt) >= 0 && Number(rt) <= 100)) return FA.toast('年利率必须在 0~100% 之间', true);
      const ra = { date: d, interest_rate_year: Math.round(Number(rt) * 100) };
      const rp = document.getElementById('rPrincipal').value.trim();
      const ri = document.getElementById('rInterest').value.trim();
      if (rp) ra.real_principal = FA.yuan2fen(rp);
      if (ri) ra.real_interest = FA.yuan2fen(ri);
      body.rate_adjust = ra;
    } else if (lastRateAdjust) {
      body.rate_adjust = lastRateAdjust;
    }
    try {
      body.prepayment = collectPrepay();
    } catch (err) {
      return FA.toast(err.message, true);
    }
    if (!confirm(
      body.rate_adjust
        ? '确认提交？利率调整生效日之后的全部期次（含已过月份）按新利率重算落库。'
        : '确认提交？上月及以前的明细不会改动，本月及以后按预览结果落库。',
    )) return;
    try {
      const data = await FA.api(`/api/loans/${id}/details`, { method: 'PUT', body });
      rows = data;
      render();
      prepayPanel.style.display = 'none';
      ratePanel.style.display = 'none';
      prepay = null;
      lastRateAdjust = null;
      FA.toast('已保存，页面已回读数据库实时值');
      load();
    } catch (err) {
      FA.toast(err.message, true);
    }
  });

  load();
})();
