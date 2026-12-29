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
  const submitErrorEl = document.getElementById('submitError');
  const pDateEl = document.getElementById('pDate');
  const pPrincipalEl = document.getElementById('pPrincipal');
  const pModeEl = document.getElementById('pMode');
  const pRecalcWrap = document.getElementById('pRecalcWrap');
  const pQuoteHint = document.getElementById('pQuoteHint');

  function showSubmitError(msg) {
    submitErrorEl.textContent = msg;
    submitErrorEl.style.display = 'block';
    FA.toast(msg, true);
  }

  function clearSubmitError() {
    submitErrorEl.textContent = '';
    submitErrorEl.style.display = 'none';
  }

  let loan = null;
  let rows = [];        // 当前展示行（预览结果或库内现值）
  let viewRows = [];    // 按 seq 合并后的展示行（同月本金+利息一行）
  let lastRateAdjust = null; // 利率调整（预览带过则提交沿用，防面板关闭丢参）
  let lastMethodAdjust = null; // 还款方式调整（预览带过则提交沿用，防面板关闭丢参）
  let currentMethod = ''; // 当前有效还款方式：加载取库内值，预览成功后取 summary 值
  const methodPanel = document.getElementById('methodPanel');

  function editableOf(row) {
    return !viewMode && row.editable !== false;
  }

  function rowHtml(r, idx) {
    const del = r.mark === 'delete';
    const ins = r.mark === 'insert';
    const cls = del ? ' class="row-del"' : ins ? ' class="row-ins"' : '';
    const amtCls = (r.principal < 0 || r.interest < 0) ? 'amount-neg' : '';
    const editBtn = editableOf(r)
      ? `<a href="#" data-act="edit" data-idx="${idx}">修改</a>`
      : `<span style="color:var(--muted);font-size:12px">${viewMode ? '只读' : '不可修改'}</span>`;
    return `
      <tr${cls} data-seq="${r.seq}">
        <td>${r.seq >= 100000 ? '提前还款' : r.seq}</td>
        <td>${FA.esc(r.book_date)}${del ? ' <span class="tag o">提交后删除</span>' : ''}</td>
        <td>${FA.esc(r.period_date)}</td>
        <td class="num ${amtCls}">${FA.fen2yuan(-r.principal)}</td>
        <td class="num ${amtCls}">${FA.fen2yuan(-r.interest)}</td>
        <td class="num ${amtCls}">${FA.fen2yuan(-r.period_due)}</td>
        <td class="num">${FA.fen2yuan(r.base_principal)}</td>
        <td class="num">${r.period_rate == null ? '-' : (r.period_rate / 100).toFixed(2) + '%'}</td>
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
      const kind = g.some((r) => r.kind === 'prepay') ? 'prepay' : 'period';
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
        period_due: p.period_due ?? i.period_due ?? 0,
        period_rate: p.period_rate ?? i.period_rate ?? null,
        is_repaid: g.some((r) => r.is_repaid),
        mark: del ? 'delete' : ins ? 'insert' : 'keep',
        kind,
        editable,
      };
    }).sort((a, b) =>
      // 按还款日升序（同日期再按 seq）：提前还款行落在提前还款日的位置，不按记账日排
      a.period_date < b.period_date ? -1 : a.period_date > b.period_date ? 1 : a.seq - b.seq);
    document.getElementById('planTitle').textContent = loan
      ? `${loan.loan_name} ${loan.loan_periods}期 放款${loan.loan_start_date}`
      : '';
    tbody.innerHTML = viewRows.map((r, idx) => rowHtml(r, idx)).join('');
    emptyEl.style.display = viewRows.length ? 'none' : 'block';
  }

  function setActualRate(actualRate) {
    // 实际年利率（万分位 → 两位小数百分比；后端实时计算，前端只格式化）
    document.getElementById('hActualRate').textContent =
      actualRate === undefined || actualRate === null ? '-' : (actualRate / 100).toFixed(2) + '%';
  }

  // 名义年利率（0.0001% 为 1 单位）：最多展示 4 位小数
  function nominalRatePercent(v) {
    return (v / 10000).toFixed(4).replace(/0+$/, '').replace(/\.$/, '');
  }

  function renderHead(head, actualRate) {
    if (!head) return;
    document.getElementById('hName').textContent = head.loan_name;
    document.getElementById('hCard').textContent = head.card_name;
    document.getElementById('hMethod').textContent = head.repayment_method || '-';
    document.getElementById('hPay').textContent = head.interest_pay_cycle || '按月';
    document.getElementById('hPeriods').textContent = head.loan_periods;
    document.getElementById('hRate').textContent = nominalRatePercent(head.interest_rate_year);
    document.getElementById('hFirstRepay').textContent = head.loan_first_repay_date ?? '-';
    document.getElementById('hRepayDay').textContent = head.loan_repay_day ?? '-';
    document.getElementById('hBillDay').textContent = head.loan_bill_day ?? '-';
    document.getElementById('hRemain').textContent = FA.fen2yuan(head.remain_principal || 0);
    document.getElementById('hInterestPeriods').textContent = head.interest_periods;
    document.getElementById('hFee').textContent = FA.fen2yuan(head.prepayment_fee || 0);
    document.getElementById('hPrepay').textContent = head.is_prepayment === 1 ? '是' : '否';
    // 实际年利率（万分位 → 两位小数百分比；后端计算，预览/编辑后按新数据刷新）
    if (actualRate !== undefined) setActualRate(actualRate);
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
      document.getElementById('methodBtn').style.display = 'none';
      methodPanel.style.display = 'none';
    }
  }

  async function load() {
    clearSubmitError();
    const data = await FA.api(`/api/loans/${id}/details`);
    rows = data;
    // 头部汇总（期数/利率/剩余取 loan 列表接口）
    const loans = await FA.api('/api/loans');
    loan = loans.find((l) => l.id === id);
    currentMethod = loan.repayment_method || '';
    renderHead({
      loan_name: loan.loan_name,
      card_name: loan.card_name,
      repayment_method: loan.repayment_method,
      interest_pay_cycle: loan.interest_pay_cycle,
      loan_periods: loan.loan_periods,
      interest_rate_year: loan.interest_rate_year,
      loan_first_repay_date: loan.loan_first_repay_date,
      loan_repay_day: loan.loan_repay_day,
      loan_bill_day: loan.loan_bill_day,
      remain_principal: loan.remain_principal,
      interest_periods: loan.interest_periods,
      prepayment_fee: loan.prepayment_fee,
      is_prepayment: loan.is_prepayment,
      change_log: loan.change_log || '',
    }, loan.actual_rate_year);
    render();
  }

  // 提前还款面板（日期接入 FA.date：失焦格式化 + 提交补全年份）
  document.getElementById('prepayBtn').addEventListener('click', () => {
    if (viewMode) return;
    prepayPanel.style.display = prepayPanel.style.display === 'none' ? 'block' : 'none';
    FA.date.bind(pDateEl);
  });

  // 结清本金自动试算：选择「结清」+ 日期 → 后端按该日期所在月月初剩余本金试算回填；
  // 人工修改后日期再变化时不静默覆盖，提示可点「按日期重新试算」
  let settleQuoteSeq = 0;
  function setQuoteHint(msg) {
    pQuoteHint.textContent = msg || '';
    pQuoteHint.style.display = msg ? 'inline' : 'none';
  }
  async function refreshSettlePrincipal(force) {
    if (pModeEl.value !== '结清') {
      pRecalcWrap.style.display = 'none';
      setQuoteHint('');
      return;
    }
    if (!pDateEl.value.trim()) return;
    const dateRes = FA.date.read(pDateEl, { allowEmpty: false });
    if (!dateRes.ok) return;
    if (!force && pPrincipalEl.dataset.manual === '1' && pPrincipalEl.value.trim() !== '') {
      pRecalcWrap.style.display = 'flex';
      setQuoteHint('已手动修正本金；日期变化后如需按当前日期重算，请点「按日期重新试算」。');
      return;
    }
    const seq = ++settleQuoteSeq;
    try {
      const out = await FA.api(`/api/loans/${id}/settle-quote`, {
        method: 'POST',
        body: { date: dateRes.value },
      });
      if (seq !== settleQuoteSeq || pModeEl.value !== '结清') return;
      pPrincipalEl.value = (out.principal / 100).toFixed(2);
      delete pPrincipalEl.dataset.manual;
      pRecalcWrap.style.display = 'none';
      setQuoteHint(`已按 ${dateRes.value} 所在月份试算剩余本金 ${FA.fen2yuan(out.principal)} 元（可人工修正）。`);
    } catch (err) {
      if (seq === settleQuoteSeq) FA.toast(err.message, true);
    }
  }
  pDateEl.addEventListener('change', () => refreshSettlePrincipal(false));
  pPrincipalEl.addEventListener('input', () => {
    // 仅用户输入触发；程序自动回填不触发 input，不置手动标记
    pPrincipalEl.dataset.manual = '1';
    pRecalcWrap.style.display = 'none';
    setQuoteHint('');
  });
  document.getElementById('pRecalc').addEventListener('click', () => refreshSettlePrincipal(true));

  // 利率调整面板（增量 IV：生效日期 + 新年利率，日期接入 FA.date）
  const ratePanel = document.getElementById('ratePanel');
  document.getElementById('rateBtn').addEventListener('click', () => {
    if (viewMode) return;
    ratePanel.style.display = ratePanel.style.display === 'none' ? 'block' : 'none';
    FA.date.bind(document.getElementById('rDate'));
  });
  pModeEl.addEventListener('change', () => {
    document.getElementById('pRemainWrap').style.display =
      pModeEl.value === '缩短期限' ? 'flex' : 'none';
    if (pModeEl.value === '结清') {
      delete pPrincipalEl.dataset.manual;
      refreshSettlePrincipal(true);
    } else {
      pRecalcWrap.style.display = 'none';
      setQuoteHint('');
    }
  });

  // 还款方式调整面板（生效日期 + 新还款方式 + 可选调整月真实本金/利息）
  function updateMethodRealHint() {
    const rp = document.getElementById('mPrincipal').value.trim();
    const ri = document.getElementById('mInterest').value.trim();
    document.getElementById('mRealHint').style.display =
      ((rp && !ri) || (!rp && ri)) ? 'inline' : 'none';
  }
  function syncMethodSelectToCurrent() {
    const sel = document.getElementById('mMethod');
    if (!sel) return;
    const m = currentMethod || '';
    if (Array.from(sel.options).some((o) => o.value === m)) sel.value = m;
  }
  document.getElementById('methodBtn').addEventListener('click', () => {
    if (viewMode) return;
    const opening = methodPanel.style.display === 'none';
    methodPanel.style.display = opening ? 'block' : 'none';
    if (opening) syncMethodSelectToCurrent();
    FA.date.bind(document.getElementById('mDate'));
    updateMethodRealHint();
  });
  document.getElementById('mPrincipal').addEventListener('input', updateMethodRealHint);
  document.getElementById('mInterest').addEventListener('input', updateMethodRealHint);

  // 读取面板当前还款方式调整参数；面板未展开返回 null
  function collectMethodAdjust() {
    if (methodPanel.style.display === 'none') return null;
    const dateRes = FA.date.read(document.getElementById('mDate'), { allowEmpty: false });
    if (!dateRes.ok) throw new Error(FA.date.hint || '请填写还款方式调整生效日期');
    const method = document.getElementById('mMethod').value;
    if (!method) throw new Error('请选择新还款方式');
    const input = { date: dateRes.value, repayment_method: method };
    const rp = document.getElementById('mPrincipal').value.trim();
    const ri = document.getElementById('mInterest').value.trim();
    if (rp) {
      const fen = FA.yuan2fen(rp);
      if (Number.isNaN(fen)) throw new Error('调整月真实本金格式不正确（元）');
      input.real_principal = fen;
    }
    if (ri) {
      const fen = FA.yuan2fen(ri);
      if (Number.isNaN(fen)) throw new Error('调整月真实利息格式不正确（元）');
      input.real_interest = fen;
    }
    return input;
  }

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
    clearSubmitError();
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
      const ra = { date: d, interest_rate_year: Math.round(Number(rt) * 10000) };
      const rp = document.getElementById('rPrincipal').value.trim();
      const ri = document.getElementById('rInterest').value.trim();
      if (rp) ra.real_principal = FA.yuan2fen(rp);
      if (ri) ra.real_interest = FA.yuan2fen(ri);
      body.rate_adjust = ra;
    }
    // 还款方式调整：面板展开且填写参数时随预览一起提交
    let ma = null;
    try {
      ma = collectMethodAdjust();
    } catch (err) {
      return FA.toast(err.message, true);
    }
    if (ma) body.method_adjust = ma;
    lastRateAdjust = body.rate_adjust || null;
    try {
      const out = await FA.api(`/api/loans/${id}/detail-preview`, { method: 'POST', body });
      lastMethodAdjust = ma || null;
      currentMethod = out.summary.repayment_method || loan.repayment_method || currentMethod;
      rows = out.rows;
      renderHead({
        loan_name: loan.loan_name,
        card_name: loan.card_name,
        // 头部展示预览后的有效还款方式（未提交只展示预览值，不落库）
        repayment_method: out.summary.repayment_method || loan.repayment_method,
        interest_pay_cycle: out.summary.interest_pay_cycle || loan.interest_pay_cycle,
        // 头部展示用户本次输入的期数/年利率（未提交不落库，提交前展示输入值）
        loan_periods: body.loan_periods ?? loan.loan_periods,
        interest_rate_year: body.interest_rate_year ?? loan.interest_rate_year,
        remain_principal: out.summary.remain_principal,
        interest_periods: out.summary.interest_periods,
        prepayment_fee: out.summary.prepayment_fee,
        is_prepayment: loan.is_prepayment ? 1 : 0,
        change_log: loan ? (loan.change_log || '') : '',
      }, out.summary.actual_rate_year);
      render();
      FA.toast(`预览完成：${rows.length} 行，剩余本金 ${FA.fen2yuan(out.summary.remain_principal)}`);
    } catch (err) {
      showSubmitError(err.message);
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

  rowForm.addEventListener('submit', async (e) => {
    e.preventDefault();
    const r = viewRows[editingIdx];
    const dateRes = FA.date.read(document.getElementById('r_date'), { allowEmpty: false });
    if (!dateRes.ok) return FA.toast(FA.date.hint, true);
    const principal = FA.yuan2fen(document.getElementById('r_principal').value);
    const interest = FA.yuan2fen(document.getElementById('r_interest').value);
    if (isNaN(principal) || isNaN(interest)) return FA.toast('金额需为非负数（元）', true);
    // 同步回底层 rows（本金行/利息行）：render 每次从 rows 重建合并行，只改 viewRows 会被覆盖
    const seqRows = rows.filter((x) => x.seq === r.seq);
    const pRow = seqRows.find((x) => r.principal_detail_id && x.principal_detail_id === r.principal_detail_id)
      || seqRows.find((x) => x.principal !== 0) || seqRows[0];
    const iRow = seqRows.find((x) => r.interest_detail_id && x.interest_detail_id === r.interest_detail_id)
      || seqRows.find((x) => x.interest !== 0) || pRow;
    if (pRow) {
      pRow.book_date = dateRes.value;
      pRow.desc_principal = document.getElementById('r_descP').value.trim();
      pRow.principal = principal;
      pRow.mark = 'update';
    }
    if (iRow) {
      iRow.book_date = dateRes.value;
      iRow.desc_interest = document.getElementById('r_descI').value.trim();
      iRow.interest = interest;
      iRow.mark = 'update';
    }
    // 金额修改后由后端重算本月应还、本期利率、实际年利率等展示字段
    try {
      const out = await FA.api(`/api/loans/${id}/detail-metrics`, { method: 'POST', body: rows });
      rows = out.rows;
      setActualRate(out.actual_rate_year);
    } catch (err) {
      return FA.toast(err.message, true);
    }
    rowDlg.close();
    render();
  });

  // 提交：合并行还原为 API 拆分格式（每 seq 两条，seq 对齐校验要求）
  document.getElementById('submitBtn').addEventListener('click', async () => {
    clearSubmitError();
    if (!viewRows.length) return showSubmitError('请先「预览」生成明细');
    const body = {
      rows: viewRows.flatMap((r) => {
        if (r.kind === 'prepay') {
          return [{
            seq: r.seq,
            principal_detail_id: r.principal_detail_id,
            interest_detail_id: r.interest_detail_id,
            book_date: r.book_date,
            principal: r.principal,
            interest: r.interest,
            mark: r.mark,
            kind: 'prepay',
          }];
        }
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
      const ra = { date: d, interest_rate_year: Math.round(Number(rt) * 10000) };
      const rp = document.getElementById('rPrincipal').value.trim();
      const ri = document.getElementById('rInterest').value.trim();
      if (rp) ra.real_principal = FA.yuan2fen(rp);
      if (ri) ra.real_interest = FA.yuan2fen(ri);
      body.rate_adjust = ra;
    } else if (lastRateAdjust) {
      body.rate_adjust = lastRateAdjust;
    }
    // 还款方式调整：面板开着读面板；关了则沿用预览带过的 lastMethodAdjust
    // （防「预览→关面板→提交」丢 method_adjust 或绕过边界校验）
    let ma = null;
    if (methodPanel.style.display !== 'none') {
      try {
        ma = collectMethodAdjust();
      } catch (err) {
        return showSubmitError(err.message);
      }
    } else if (lastMethodAdjust) {
      ma = lastMethodAdjust;
    }
    if (ma) body.method_adjust = ma;
    try {
      body.prepayment = collectPrepay();
    } catch (err) {
      return showSubmitError(err.message);
    }
    let confirmMsg;
    if (body.prepayment && body.prepayment.mode === '结清') {
      let s = `结清日期 ${body.prepayment.date}，结清本金 ${FA.fen2yuan(body.prepayment.principal)} 元，手续费 ${FA.fen2yuan(body.prepayment.fee)} 元：结清当月计划本息清零、未来期次全部删除落库`;
      if (body.method_adjust) s += '；同时按还款方式调整重算';
      if (body.rate_adjust) s += '；同时按利率调整重算';
      confirmMsg = `确认提交？${s}。`;
    } else if (body.method_adjust) {
      let s = `还款方式调整为「${body.method_adjust.repayment_method}」（生效 ${body.method_adjust.date}）：调整月之前的明细保持不变，调整月及以后（含已过月份）按新还款方式重算落库`;
      if (body.rate_adjust) s += '；同时利率调整生效日之后的期次按新利率重算';
      if (body.prepayment) s += '；同时按提前还款的处置方式重算后续期次';
      confirmMsg = `确认提交？${s}。`;
    } else if (body.rate_adjust) {
      confirmMsg = '确认提交？利率调整生效日之后的全部期次（含已过月份）按新利率重算落库。';
    } else {
      confirmMsg = '确认提交？将按当前明细结果落库（含已手工修改的历史明细）。';
    }
    if (!confirm(confirmMsg)) return;
    try {
      const data = await FA.api(`/api/loans/${id}/details`, { method: 'PUT', body });
      rows = data;
      render();
      prepayPanel.style.display = 'none';
      ratePanel.style.display = 'none';
      methodPanel.style.display = 'none';
      lastRateAdjust = null;
      lastMethodAdjust = null;
      delete pPrincipalEl.dataset.manual;
      pRecalcWrap.style.display = 'none';
      setQuoteHint('');
      clearSubmitError();
      FA.toast('已保存，页面已回读数据库实时值');
      load();
    } catch (err) {
      showSubmitError(err.message);
    }
  });

  load();
})();
