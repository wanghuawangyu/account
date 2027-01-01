/* 账单管理页：滚动 12 个月窗口网格 + 行内编辑 + 还款标记 + 账期提醒
   窗口定义（proposal 20261213-1330）：以所选末月为起始最新列向左→右反向展示 12 个月（首列最新、末列最早） */
(function () {
  const state = {
    cards: [],
    bills: [], // 两年宽表行合并（每行含 year 字段）
    summary: [],
    months: [], // 窗口 12 列 [{y, m}]，从左到右由新到旧：首列 = 所选末月
    editing: null, // { cardId, y, m }
  };

  const pad2 = (n) => String(n).padStart(2, '0');
  const billCards = () => state.cards;
  const billOf = (cardId, y) => state.bills.find((b) => b.card_id === cardId && b.year === y) || null;
  const sumOf = (cardId) => state.summary.find((r) => r.card_id === cardId) || null;
  const daysInMonth = (y, m) => new Date(y, m, 0).getDate();
  const daysUntil = (y, m, d) => {
    const t = new Date();
    t.setHours(0, 0, 0, 0);
    return Math.round((new Date(y, m - 1, d) - t) / 86400000);
  };
  const parseDay = (v, y, m) => {
    const n = parseInt(String(v || '').replace('日', ''), 10);
    if (!n || n < 1 || n > 31) return null;
    return Math.min(n, daysInMonth(y, m));
  };

  // 窗口：以「窗口末月」（默认当前月，可选）为最新列，从左到右依次向前推 11 个月
  // 返回顺序即表格列顺序：最新月份在最左，最旧月份在最右
  function computeMonths(anchor) {
    const months = [];
    for (let i = 0; i <= 11; i++) {
      const d = new Date(anchor.y, anchor.m - 1 - i, 1);
      months.push({ y: d.getFullYear(), m: d.getMonth() + 1 });
    }
    return months;
  }

  // 三天数（账/还/用）：后端时间轴推导（接口 next_bill_days / next_repay_days / next_use_days），前端只渲染
  function dayMetrics(card, sumRow) {
    if (!sumRow) return { acc: null, repay: null, use: null };
    return {
      acc: sumRow.next_bill_days ?? null,
      repay: sumRow.next_repay_days ?? null,
      use: sumRow.next_use_days ?? null,
    };
  }

  // 推荐标识（仅信用卡类）：占比 = 可用额度 / 固定额度，与「用」天数
  function recommend(card, sumRow) {
    if (card.card_type !== '信用卡' || !sumRow) return { icon: '', cls: '', title: '' };
    const total = card.card_fixed_credits || 0;
    const avail = sumRow.fixed_credits || 0;
    if (total <= 0 || avail <= 0) {
      return { icon: '↘', cls: 'rec-d', title: '不推荐：无可用固定额度或已超额' };
    }
    const ratio = avail / total;
    const u = dayMetrics(card, sumRow).use;
    if (u === null) return { icon: '↘', cls: 'rec-d', title: '不推荐：账期无法推算' };
    if (ratio > 0.6 && u >= 40) return { icon: '◎', cls: 'rec-g', title: '优先推荐：额度充裕、还款窗口宽' };
    if ((ratio > 0.6 && u >= 30 && u < 40) || (ratio > 0.4 && u >= 40)) {
      return { icon: '☆', cls: 'rec-y', title: '次级推荐' };
    }
    return { icon: '↘', cls: 'rec-d', title: '不推荐' };
  }

  // 格的推算日期：账单日 date 与 还款日 date（repay>bill → 同月；repay<bill → 次月，跨年进位）
  function cellDates(card, y, m) {
    const bd = parseDay(card.card_bill_day, y, m);
    const rdRaw = parseDay(card.card_repayment_day, y, m);
    const gt = gtBy(card);
    let rd = null;
    if (rdRaw !== null) {
      rd = gt
        ? { y, m, d: rdRaw }
        : (m === 12 ? { y: y + 1, m: 1, d: rdRaw } : { y, m: m + 1, d: rdRaw });
    }
    return { bd: bd === null ? null : { y, m, d: bd }, rd };
  }

  function gtBy(card) {
    // 还款日>账单日（按 1 月日号近似判定；仅用于格内小字与高亮）
    const b = parseDay(card.card_bill_day, state.months[0].y, 1);
    const r = parseDay(card.card_repayment_day, state.months[0].y, 1);
    if (b === null || r === null) return true;
    return r > b;
  }

  // 渠道的最新登记月：窗口内最晚 bill_mX 非 NULL 的月份；无任何登记 → null（仅当月提醒待登记）
  // 不依赖 state.months 的遍历顺序（列已反向展示），显式按年月比较取最大值
  function latestMonthOf(cardId) {
    let latest = null;
    for (const col of state.months) {
      const r = billOf(cardId, col.y);
      const v = r ? r['bill_m' + col.m] : null;
      if (v === null || v === undefined) continue;
      if (!latest || col.y > latest.y || (col.y === latest.y && col.m > latest.m)) {
        latest = { y: col.y, m: col.m };
      }
    }
    return latest;
  }

  // 格状态（窗口任一月格）：三态 + 待登记/待还款/未来判定，全部基于格所属 (y, m) 与今天比较
  function cellState(card, y, m) {
    const t = new Date();
    const row = billOf(card.id, y);
    const amount = row ? row['bill_m' + m] : null;
    const repaid = row ? row['repaid_m' + m] : 0;
    const dates = cellDates(card, y, m);
    const billDate = dates.bd;
    const rdDate = dates.rd;
    const billPassed = billDate !== null
      && (billDate.y < t.getFullYear() || (billDate.y === t.getFullYear() && (billDate.m < (t.getMonth() + 1) || (billDate.m === (t.getMonth() + 1) && billDate.d < t.getDate()))));
    const repayPassed = rdDate !== null
      && (rdDate.y < t.getFullYear() || (rdDate.y === t.getFullYear() && (rdDate.m < (t.getMonth() + 1) || (rdDate.m === (t.getMonth() + 1) && rdDate.d < t.getDate()))));
    const registered = amount !== null;
    // 最新登记月边界：渠道最新已录到某月，该月之前的历史空格不提醒待登记
    // （如录了 1/2/3/12 月 → 4~11 月不提醒；无任何登记 → 仅当月提醒）
    const latest = latestMonthOf(card.id);
    const afterLatest = latest === null
      ? (y === t.getFullYear() && m === t.getMonth() + 1)
      : (y > latest.y || (y === latest.y && m > latest.m));
    const needRegister = billPassed && !registered && afterLatest;
    // 待还款同规则：仅最新登记月及之后的未标记格高亮（历史月保留「未还」标签但不提醒）
    const atLatest = latest === null
      ? true
      : (y > latest.y || (y === latest.y && m >= latest.m));
    const needRepay = repayPassed && registered && repaid === 0 && atLatest;
    const futureBill = billDate !== null && !billPassed;
    const futureRepay = rdDate !== null && !repayPassed;
    return { y, m, cardId: card.id, amount, repaid, registered, needRegister, needRepay, billPassed, futureBill, futureRepay, billDate, rdDate };
  }

  // 四类高亮：待登记/待还款可多格；出账预告/还款预告在全渠道未来节点中各取最近 1 格
  function highlightAll() {
    const h = { green: new Set(), orange: new Set(), gPrev: null, oPrev: null };
    const gCand = [];
    const oCand = [];
    for (const card of billCards()) {
      for (const col of state.months) {
        const s = cellState(card, col.y, col.m);
        const key = card.id + ':' + col.y + ':' + col.m;
        if (s.needRegister) h.green.add(key);
        if (s.needRepay) h.orange.add(key);
        if (s.futureBill && !s.needRegister) gCand.push({ key, date: s.billDate });
        if (s.futureRepay && s.registered && s.repaid === 0) oCand.push({ key, date: s.rdDate });
      }
    }
    const byDate = (a, b) => (a.date.y - b.date.y) || (a.date.m - b.date.m) || (a.date.d - b.date.d);
    // 出账预告/还款预告优先按后端时间轴（接口 next_bill_date / next_repay_date 最早渠道，
    // 绿框/橙框落在该渠道当月格）；接口无数据时回退本地窗口逻辑
    const t = new Date();
    const curKey = (cardId) => cardId + ':' + t.getFullYear() + ':' + (t.getMonth() + 1);
    const billRow = state.summary
      .filter((r) => r.next_bill_date)
      .sort((a, b) => (a.next_bill_date || '9999') < (b.next_bill_date || '9999') ? -1 : 1)[0];
    if (billRow) h.gPrev = curKey(billRow.card_id);
    else if (h.green.size === 0 && gCand.length) {
      gCand.sort(byDate);
      h.gPrev = gCand[0].key;
    }
    const repayRow = state.summary
      .filter((r) => r.next_repay_date)
      .sort((a, b) => (a.next_repay_date || '9999') < (b.next_repay_date || '9999') ? -1 : 1)[0];
    if (repayRow) h.oPrev = curKey(repayRow.card_id);
    else if (h.orange.size === 0 && oCand.length) {
      oCand.sort(byDate);
      h.oPrev = oCand[0].key;
    }
    return h;
  }

  function monthCellHtml(card, col, hl) {
    const s = cellState(card, col.y, col.m);
    const key = card.id + ':' + col.y + ':' + col.m;
    const amtCls = s.amount < 0 ? 'amt amount-neg' : 'amt';
    const body = s.registered
      ? (s.repaid
        ? `<span class="nowrap"><span class="${amtCls}">${FA.fen2yuan(s.amount)}</span><span class="repaid" title="点击撤销还款标记" data-repaid="1" data-card="${card.id}" data-y="${col.y}" data-month="${col.m}">✓</span></span>`
        : `<span class="nowrap"><span class="${amtCls}" data-amount="1" data-card="${card.id}" data-y="${col.y}" data-month="${col.m}">${FA.fen2yuan(s.amount)}</span><span class="tag o" title="点击标记已还款（未还，还款日 MM-DD）" data-repaid="0" data-card="${card.id}" data-y="${col.y}" data-month="${col.m}">未还${pad2(s.rdDate ? s.rdDate.m : col.m)}-${pad2(s.rdDate ? s.rdDate.d : 1)}</span></span>`)
      : `<span class="nowrap" data-register="1" data-card="${card.id}" data-y="${col.y}" data-month="${col.m}" style="cursor:pointer"><span class="amt">-</span>${s.needRegister ? '<span class="tag g">待登记</span>' : ''}</span>${s.billPassed ? `<span class="payday">出${pad2(s.billDate ? s.billDate.m : col.m)}-${pad2(s.billDate ? s.billDate.d : 1)}</span>` : `<span class="tag g" style="display:block;width:max-content;margin:1px 0 0 auto">未到${pad2(s.billDate ? s.billDate.m : col.m)}-${pad2(s.billDate ? s.billDate.d : 1)}</span>`}`;
    const cls = s.needRegister || hl.green.has(key) ? 'hl-green'
      : s.needRepay || hl.orange.has(key) ? 'hl-orange'
        : hl.gPrev === key ? 'preview-green'
          : hl.oPrev === key ? 'preview-orange'
            : '';
    return `<td class="mcell ${cls}">${body}</td>`;
  }

  function render() {
    const filterId = document.getElementById('cardSel').value;
    const cards = billCards()
      .filter((c) => !filterId || c.id === filterId)
      .sort((a, b) => (a.card_order_number == null) - (b.card_order_number == null) || (a.card_order_number || 0) - (b.card_order_number || 0));
    const hl = highlightAll();
    const t = new Date();
    const head = `<tr><th style="width:110px">渠道</th><th style="width:92px">账|还|用<small>剩余天数</small></th><th style="width:80px">本月未还<small>该还的</small></th><th style="width:80px">下月未还<small>将还的</small></th><th style="width:88px">可用额度<small>固定+短期总负债</small></th>${state.months.map((col) => `<th>${col.m}月${col.y !== t.getFullYear() ? `<small>${col.y}</small>` : ''}</th>`).join('')}</tr>`;
    document.querySelector('#billTable thead').innerHTML = head;

    const body = cards
      .map((card, idx) => {
        const prev = idx > 0 ? cards[idx - 1] : null;
        const boundary = !!prev && String(prev.card_type || '') !== String(card.card_type || '');
        const sum = sumOf(card.id);
        const rec = recommend(card, sum);
        const met = dayMetrics(card, sum);
        const days = met.acc === null ? '-' : `${pad2(met.acc)}|${pad2(met.repay)}|${pad2(met.use)}`;
        const availHtml = sum
          ? `<span style="${(sum.fixed_credits || 0) < 0 ? 'color:var(--danger)' : ''}">${FA.fen2yuan(sum.fixed_credits || 0)}</span>`
          : '-';
        const cells = state.months.map((col) => monthCellHtml(card, col, hl)).join('');
        const dayPair = sum && sum.next_bill_date && sum.next_repay_date
          ? `${Number(sum.next_bill_date.slice(8, 10))}|${Number(sum.next_repay_date.slice(8, 10))}`
          : '--|--';
        const curNeg = sum && (sum.current_month_unpaid || 0) < 0 ? ' style="color:var(--danger)"' : '';
        const nextNeg = sum && (sum.next_month_unpaid || 0) < 0 ? ' style="color:var(--danger)"' : '';
        return `<tr${boundary ? ' class="type-boundary"' : ''} data-id="${card.id}"><td class="chan"><span class="${rec.cls}">${rec.icon}</span><span class="name ${rec.cls}">${FA.esc(card.card_name)}</span><span class="sub">${FA.esc(card.card_type)} · ${dayPair}</span></td><td class="day"><b>${days}</b></td><td class="num-carry"${curNeg}>${sum ? FA.fen2yuan(sum.current_month_unpaid || 0) : '0.00'}</td><td class="num-carry"${nextNeg}>${sum ? FA.fen2yuan(sum.next_month_unpaid || 0) : '0.00'}</td><td class="num-carry">${availHtml}</td>${cells}</tr>`;
      })
      .join('');
    document.querySelector('#billTable tbody').innerHTML = body;
    document.getElementById('empty').style.display = cards.length ? 'none' : 'block';
    // 工具栏汇总：Σ 各渠道本月未还 / 下月未还（负数红色）
    const curTotal = state.summary.reduce((acc, r) => acc + (r.current_month_unpaid || 0), 0);
    const nextTotal = state.summary.reduce((acc, r) => acc + (r.next_month_unpaid || 0), 0);
    document.getElementById('unpaidCurLabel').textContent = FA.fen2yuan(curTotal);
    document.getElementById('unpaidNextLabel').textContent = FA.fen2yuan(nextTotal);
    // 最近还款 / 最近账单：后端时间轴推导（接口字段 next_repay_date / next_bill_date），前端只渲染
    const mk = FA.billState.marks(state.cards, state.bills, state.summary);
    const repayRows = state.summary.filter((r) => r.next_repay_date);
    const repayRow = repayRows.sort((a, b) => a.next_repay_date < b.next_repay_date ? -1 : 1)[0];
    const repayDate = repayRow ? repayRow.next_repay_date : null;
    document.getElementById('nextRepayLabel').textContent = repayDate
      ? `${Number(repayDate.slice(5, 7))}月${Number(repayDate.slice(8, 10))}日 ${repayRow.card_name} ${FA.fen2yuan(repayRow.next_repay_amount || 0)}`
      : '-';
    const billRows = state.summary.filter((r) => r.next_bill_date);
    const billRow = billRows.sort((a, b) => a.next_bill_date < b.next_bill_date ? -1 : 1)[0];
    document.getElementById('nextBillLabel').textContent = billRow && billRow.next_bill_date
      ? `${Number(billRow.next_bill_date.slice(5, 7))}月${Number(billRow.next_bill_date.slice(8, 10))}日 ${billRow.card_name}`
      : '-';
  }

  async function load() {
    try {
      state.months = computeMonths(state.anchor);
      // 以所选年月为末月请求 12 个月账单窗口；跨年时由接口根据 year+month 返回覆盖到的年度账单
      const [summary, bills] = await Promise.all([
        FA.api(`/api/summary/channel?month=${FA.currentMonth()}`),
        FA.api(`/api/bill-years?year=${state.anchor.y}&month=${state.anchor.m}`),
      ]);
      state.bills = bills;
      state.summary = summary || [];
      const seen = new Set();
      state.cards = [];
      for (const b of state.bills) {
        if (seen.has(b.card_id)) continue;
        seen.add(b.card_id);
        state.cards.push({
          id: b.card_id,
          card_name: b.card_name,
          card_type: b.card_type,
          card_order_number: b.card_order_number,
          is_card_active: b.is_card_active,
          card_fixed_credits: b.card_fixed_credits,
          card_bill_day: b.card_bill_day,
          card_repayment_day: b.card_repayment_day,
        });
      }
      render();
    } catch (err) {
      FA.toast(err.message, true);
    }
  }

  function startEdit(cardId, y, m) {
    if (state.editing) return;
    const td = document.querySelector(`[data-register="1"][data-card="${cardId}"][data-y="${y}"][data-month="${m}"]`)?.closest('td')
      || document.querySelector(`[data-amount="1"][data-card="${cardId}"][data-y="${y}"][data-month="${m}"]`)?.closest('td');
    if (!td) return;
    const cur = billOf(cardId, y);
    const raw = cur ? cur['bill_m' + m] : null;
    const val = raw !== null && raw !== undefined ? FA.fen2yuan(raw).replace(/-/g, '') : '';
    // 输入框绝对覆盖月格：宽高等于月格且不参与表格布局，列宽/行高不因输入而跳动
    const input = document.createElement('input');
    input.id = 'cellInput';
    input.className = 'cell-edit-input';
    input.inputMode = 'decimal';
    input.value = val;
    input.placeholder = '正数录入';
    td.classList.add('cell-editing');
    td.appendChild(input);
    input.focus();
    input.select();
    const finish = () => { input.remove(); td.classList.remove('cell-editing'); };
    const save = async () => {
      const res = FA.amount.parse(input.value, { allowZero: true });
      if (!res.ok) {
        if (res.reason === 'empty') {
          state.editing = null;
          finish();
          render();
          return;
        }
        FA.toast('金额不合法：' + res.reason, true);
        return;
      }
      const fen = res.fen === 0 ? 0 : -Math.abs(res.fen); // 录入正数，存储转负
      try {
        await FA.api(`/api/bill-years/${cardId}/${y}`, { method: 'PUT', body: { month: m, amount: fen } });
        state.editing = null;
        finish();
        await load();
      } catch (err) {
        FA.toast(err.message, true);
      }
    };
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') { e.preventDefault(); save(); }
      if (e.key === 'Escape') { state.editing = null; finish(); render(); }
    });
    input.addEventListener('focusout', () => { if (state.editing) save(); });
    state.editing = { cardId, y, m };
  }

  function bindEvents() {
    document.getElementById('billTable').addEventListener('click', async (e) => {
      const repaidEl = e.target.closest('[data-repaid]');
      if (repaidEl) {
        // data-repaid 存当前值，点击后翻转（未还0→已还1；已还1→未还0）
        const cur = Number(repaidEl.dataset.repaid);
        try {
          await FA.api(`/api/bill-years/${repaidEl.dataset.card}/${repaidEl.dataset.y}`, {
            method: 'PUT',
            body: { month: Number(repaidEl.dataset.month), repaid: cur === 1 ? 0 : 1 },
          });
          await load();
        } catch (err) {
          FA.toast(err.message, true);
        }
        return;
      }
      const regEl = e.target.closest('[data-register]');
      if (regEl) {
        startEdit(regEl.dataset.card, Number(regEl.dataset.y), Number(regEl.dataset.month));
        return;
      }
      const amtEl = e.target.closest('[data-amount]');
      if (amtEl) {
        startEdit(amtEl.dataset.card, Number(amtEl.dataset.y), Number(amtEl.dataset.month));
      }
    });

    document.getElementById('addBtn').addEventListener('click', () => {
      fillDialog(); // 重建渠道/月份下拉并恢复默认（渠道第一项、月份=当月）
      document.getElementById('f_amount').value = '';
      document.getElementById('dlg').showModal();
    });
    document.getElementById('cardSel').addEventListener('change', () => render());
    document.getElementById('dlgForm').addEventListener('submit', async (e) => {
      e.preventDefault();
      const cardId = document.getElementById('f_card').value;
      const y = Number(document.getElementById('f_year').value);
      const m = Number(document.getElementById('f_month').value);
      const res = FA.amount.parse(document.getElementById('f_amount').value, { allowZero: true });
      if (!res.ok) {
        FA.toast('金额不合法：' + res.reason, true);
        return;
      }
      try {
        await FA.api(`/api/bill-years/${cardId}/${y}`, { method: 'PUT', body: { month: m, amount: res.fen === 0 ? 0 : -Math.abs(res.fen) } });
        document.getElementById('dlg').close();
        await load();
      } catch (err) {
        FA.toast(err.message, true);
      }
    });
  }

  function fillDialog() {
    document.getElementById('f_card').innerHTML = billCards()
      .map((c) => `<option value="${c.id}">${FA.esc(c.card_name)}（${FA.esc(c.card_type)}）</option>`)
      .join('');
    // 账单年月分开选择：年=2009 起 ~ 明年（覆盖补账），月=1~12；默认今年今月
    const t = new Date();
    const endYear = t.getFullYear() + 1;
    const years = [];
    for (let y = 2009; y <= endYear; y++) {
      years.push(`<option value="${y}"${y === state.anchor.y ? ' selected' : ''}>${y} 年</option>`);
    }
    document.getElementById('f_year').innerHTML = years.join('');
    const selMonth = state.anchor.m;
    document.getElementById('f_month').innerHTML = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
      .map((m, i, arr) => `<option value="${m}"${m === selMonth ? ' selected' : ''}>${m} 月</option>`)
      .join('');
  }

  function init() {
    FA.header('bill');
    initToolbar();
    bindEvents();
    document.getElementById('cardSel').innerHTML = '<option value="">全部</option>';
    load().then(() => {
      document.getElementById('cardSel').innerHTML =
        '<option value="">全部</option>' + billCards()
          .map((c) => `<option value="${c.id}">${FA.esc(c.card_name)}</option>`)
          .join('');
    });
  }

  function initToolbar() {
    const t = new Date();
    state.anchor = { y: t.getFullYear(), m: t.getMonth() + 1 };
    state.months = computeMonths(state.anchor);
    // 窗口末月：年（2009 起 ~ 明年）与月独立选择，组合自由、覆盖补账年份
    const years = [];
    for (let y = 2009; y <= t.getFullYear() + 1; y++) {
      years.push(`<option value="${y}"${y === state.anchor.y ? ' selected' : ''}>${y} 年</option>`);
    }
    document.getElementById('anchorYearSel').innerHTML = years.join('');
    const months = [];
    for (let m = 1; m <= 12; m++) {
      months.push(`<option value="${m}"${m === state.anchor.m ? ' selected' : ''}>${m} 月</option>`);
    }
    document.getElementById('anchorMonthSel').innerHTML = months.join('');
    const onAnchorChange = () => {
      const y = Number(document.getElementById('anchorYearSel').value);
      const m = Number(document.getElementById('anchorMonthSel').value);
      state.anchor = { y, m };
      state.months = computeMonths(state.anchor);
      updateRangeLabel();
      load();
    };
    document.getElementById('anchorYearSel').addEventListener('change', onAnchorChange);
    document.getElementById('anchorMonthSel').addEventListener('change', onAnchorChange);
    document.getElementById('todayLabel').textContent = FA.today();
    // 刷新贷款账单（20261216-1248）：按当前所选年月刷新；只补该月 NULL，已有金额跳过
    document.getElementById('refreshLoanBtn').addEventListener('click', async () => {
      try {
        const { y, m } = state.anchor;
        const res = await FA.api(`/api/bill-years/refresh-loan?year=${y}&month=${m}`, { method: 'POST' });
        FA.toast(`${y}年${m}月贷款账单：刷新 ${res.refreshed} 个渠道，跳过 ${res.skipped} 个已有金额`);
        await load();
      } catch (err) {
        FA.toast(err.message, true);
      }
    });
    updateRangeLabel();
  }

  function updateRangeLabel() {
    // 范围标签按时间升序表达窗口起止（列顺序为最新→最旧，不跟随反转）
    const first = state.months[11];
    const last = state.months[0];
    document.getElementById('rangeLabel').textContent =
      `${first.y}年${first.m}月 ~ ${last.y}年${last.m}月`;
  }

  init();
})();
