/* 月底结账页（20261220-1740_月底结账）：
   两页签（余额录入默认 / 结转查看）+ 月结核算视图（仅所选月三列表）。
   网格：渠道 × 12 个月（以所选末月向前推 12 个月），双击编辑即时保存。 */
(function () {
  const state = {
    tab: 'settle', // settle | carry
    anchor: { y: 0, m: 0 },
    months: [],
    cards: [],
    rows: [], // 宽表行（合并窗口各年，按渠道）
    preview: null, // { rows, year, month } 核算视图数据
    editing: null, // { cardId, y, m, kind }
    previewEditing: null, // 核算视图正在编辑的行索引
    inferMode: null, // settle | carry（打开弹窗的页签模式）
    inferKind: null, // settle | carry | external（当前推算目标）
    inferStage: 'params', // params | preview
    inferPreview: null, // 预览响应（含区间全部月份）
    infering: false,
  };

  const isCreditCard = (card) => String(card.card_type || '').trim() === '信用卡';
  const isLoanCard = (card) => String(card.card_type || '').trim() === '贷款';
  const creditLike = (card) => isCreditCard(card) || card.card_type === '贷款';
  const rowOf = (cardId, y) => state.rows.find((r) => r.card_id === cardId && r.year === y) || null;

  const SETTLEMENT_TABS = ['settle', 'carry'];

  function tabFromUrl() {
    try {
      const tab = new URLSearchParams(window.location.search).get('tab');
      return SETTLEMENT_TABS.indexOf(tab) >= 0 ? tab : 'settle';
    } catch (err) {
      return 'settle';
    }
  }

  function updateTabUrl(tab) {
    try {
      const url = new URL(window.location.href);
      url.searchParams.set('tab', tab);
      window.history.replaceState(null, '', url.pathname + url.search + url.hash);
    } catch (err) {
      // URL 同步失败不影响页签切换
    }
  }

  // 窗口：以「末月」向前推 12 个月
  function computeMonths(anchor) {
    const months = [];
    for (let i = 11; i >= 0; i--) {
      const d = new Date(anchor.y, anchor.m - 1 - i, 1);
      months.push({ y: d.getFullYear(), m: d.getMonth() + 1 });
    }
    return months;
  }

  // 年月默认：当月；日号 ≤ 15 时默认上月（proposal §5.1）
  function defaultAnchor() {
    const t = new Date();
    let y = t.getFullYear();
    let m = t.getMonth() + 1;
    if (t.getDate() <= 15) {
      if (m === 1) { y -= 1; m = 12; } else { m -= 1; }
    }
    return { y, m };
  }

  async function load() {
    try {
      state.months = computeMonths(state.anchor);
      const years = [...new Set(state.months.map((x) => x.y))];
      const requests = [FA.api('/api/cards'), ...years.map((y) => FA.api(`/api/settlements?year=${y}`))];
      const [cards, ...lists] = await Promise.all(requests);
      state.cards = cards || []; // 全部渠道（含停用渠道与贷款类），停用只影响账户总览当前自然月
      state.rows = lists.flat();
      render();
    } catch (err) {
      FA.toast(err.message, true);
    }
  }

  // ---------- 网格渲染 ----------

  function render() {
    if (document.getElementById('previewDlg').open) return;
    renderTabs();
    const head = `<tr><th>渠道</th>${state.months
      .map((col) => `<th>${col.y}/${String(col.m).padStart(2, '0')}</th>`)
      .join('')}</tr>`;
    document.querySelector('#gridTable thead').innerHTML = head;
    const body = state.cards
      .map((card, idx) => gridRowHtml(card, idx))
      .join('');
    document.querySelector('#gridTable tbody').innerHTML = body;
    document.getElementById('empty').style.display = state.cards.length ? 'none' : 'block';
    document.getElementById('empty').textContent = state.tab === 'settle'
      ? '暂无渠道，请先在渠道设置中添加'
      : '暂无渠道，请先在渠道设置中添加';
  }

  function renderTabs() {
    document.querySelectorAll('#tabs button').forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.tab === state.tab);
    });
    document.getElementById('rangeLabel').textContent =
      `${state.months[0].y}年${state.months[0].m}月 ~ ${state.months[11].y}年${state.months[11].m}月`;
    // 「月结核算」仅余额录入页签提供，切换到结转查看时隐藏
    document.getElementById('previewBtn').style.display = state.tab === 'settle' ? '' : 'none';
    // 表头推算按钮文案随页签切换
    document.getElementById('inferBtn').textContent = state.tab === 'settle' ? '余额推算' : '结转推算';
  }

  function gridRowHtml(card, idx) {
    const prev = idx > 0 ? state.cards[idx - 1] : null;
    const boundary = !!prev && String(prev.card_type || '') !== String(card.card_type || '');
    const cells = state.months
      .map((col) => gridCellHtml(card, col))
      .join('');
    // 余额录入页保留区分（信用卡为可用额度）；结转查看页记录的是结转余额，所有类型统一显示「余额」
    const showQuota = state.tab === 'settle' && isCreditCard(card);
    return `<tr${boundary ? ' class="type-boundary"' : ''} data-id="${card.id}"><td class="chan"><span class="s-name">${FA.esc(card.card_name)}</span><span class="badge ${showQuota ? 'badge-quota' : 'badge-balance'}">${showQuota ? '额度' : '余额'}</span></td>${cells}</tr>`;
  }

  // 单元格：A 类页签显示 settle_mX，结转页签显示 carry_mX（信用卡有非零外额时同格双行：余额录入页为 额/外，结转查看页为 短/外）；双击进入编辑
  function gridCellHtml(card, col) {
    const row = rowOf(card.id, col.y);
    const key = state.tab === 'settle' ? 'settle' : 'carry';
    const fen = row ? row[key + '_m' + col.m] : null;
    const cls = fen < 0 ? 'amt amount-neg' : 'amt';
    if (isCreditCard(card)) {
      const ext = row ? row['external_m' + col.m] : null;
      if (ext !== null && ext !== undefined && ext !== 0) {
        const primaryHtml = fen === null || fen === undefined ? '<span class="amt">-</span>' : `<span class="${cls}">${FA.fen2yuan(fen)}</span>`;
        const extCls = ext < 0 ? 'amt amount-neg' : 'amt';
        if (state.tab === 'settle') {
          return `<td class="cell cell-dual" data-card="${card.id}" data-y="${col.y}" data-m="${col.m}" data-kind="settle" title="双击编辑可用额度"><span class="cell-line" data-line="settle"><span class="line-tag">额</span>${primaryHtml}</span><span class="cell-line" data-line="external"><span class="line-tag">外</span><span class="${extCls}">${FA.fen2yuan(ext)}</span></span></td>`;
        }
        return `<td class="cell cell-dual" data-card="${card.id}" data-y="${col.y}" data-m="${col.m}" data-kind="carry" title="双击编辑短期结转"><span class="cell-line" data-line="short"><span class="line-tag">短</span>${primaryHtml}</span><span class="cell-line" data-line="external"><span class="line-tag">外</span><span class="${extCls}">${FA.fen2yuan(ext)}</span></span></td>`;
      }
    }
    return `<td class="cell" data-card="${card.id}" data-y="${col.y}" data-m="${col.m}" data-kind="${state.tab}" title="双击编辑">${fen === null || fen === undefined ? '<span class="amt">-</span>' : `<span class="${cls}">${FA.fen2yuan(fen)}</span>`}</td>`;
  }

  // ---------- 双击编辑即时保存 ----------

  function cellHint(card, kind, hasExternal) {
    if (kind === 'carry') return hasExternal ? '请录入短期结转金额' : '请录入月末结转金额';
    return isCreditCard(card) ? '请录入该渠道可用额度' : '请录入渠道内卡片余额';
  }

  function startEdit(cardId, y, m, kind, line) {
    if (state.editing) return;
    if (line === 'external') return;
    const td = document.querySelector(`td.cell[data-card="${cardId}"][data-y="${y}"][data-m="${m}"]`);
    if (!td || td.dataset.kind !== kind) return;
    const card = state.cards.find((c) => c.id === cardId);
    if (!card) return;
    const row = rowOf(cardId, y);
    const raw = row ? row[kind + '_m' + m] : null;
    const ext = row ? row['external_m' + m] : null;
    const hasExternal = kind === 'carry' && isCreditCard(card) && ext !== null && ext !== undefined && ext !== 0;
    const val = raw === null || raw === undefined ? '' : FA.fen2yuan(raw).replace(/,/g, '');
    // 输入框绝对覆盖月格：宽高等于月格且不参与表格布局，列宽/行高不因输入而跳动
    const input = document.createElement('input');
    input.id = 'cellInput';
    input.className = 'cell-edit-input';
    input.inputMode = 'decimal';
    input.value = val;
    input.placeholder = cellHint(card, kind, hasExternal);
    td.classList.add('cell-editing');
    td.appendChild(input);
    input.focus();
    input.select();
    const finish = () => { input.remove(); td.classList.remove('cell-editing'); };
    const save = async () => {
      // 空输入 = 清除该月值；非空走金额校验
      let value = null;
      if (input.value.trim() !== '') {
        const res = FA.amount.parse(input.value, { allowZero: true });
        if (!res.ok) {
          FA.toast('金额不合法：' + FA.amount.hint(res.reason), true);
          return;
        }
        value = res.fen;
      }
      try {
        const path = kind === 'settle'
          ? `/api/settlements/${cardId}`
          : `/api/settlements/${cardId}/carry`;
        await FA.api(path, { method: 'PUT', body: { year: y, month: m, value } });
        state.editing = null;
        finish();
        patchCell(cardId, y, m, kind, value);
        render();
      } catch (err) {
        FA.toast(err.message, true);
      }
    };
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') { e.preventDefault(); save(); }
      if (e.key === 'Escape') { state.editing = null; finish(); render(); }
    });
    input.addEventListener('focusout', () => { if (state.editing) save(); });
    state.editing = { cardId, y, m, kind };
  }

  // 保存后只回填该格（避免整表重拉）
  function patchCell(cardId, y, m, kind, value) {
    let row = rowOf(cardId, y);
    if (!row) {
      row = {
        id: '', card_id: cardId, card_name: '', card_type: '', year: y,
        settle_m1: null, settle_m2: null, settle_m3: null, settle_m4: null,
        settle_m5: null, settle_m6: null, settle_m7: null, settle_m8: null,
        settle_m9: null, settle_m10: null, settle_m11: null, settle_m12: null,
        carry_m1: null, carry_m2: null, carry_m3: null, carry_m4: null,
        carry_m5: null, carry_m6: null, carry_m7: null, carry_m8: null,
        carry_m9: null, carry_m10: null, carry_m11: null, carry_m12: null,
        external_m1: null, external_m2: null, external_m3: null, external_m4: null,
        external_m5: null, external_m6: null, external_m7: null, external_m8: null,
        external_m9: null, external_m10: null, external_m11: null, external_m12: null,
      };
      state.rows.push(row);
    }
    row[kind + '_m' + m] = value;
  }

  // ---------- 月结核算视图 ----------

  async function openPreview() {
    try {
      state.preview = await FA.api('/api/settlements/preview', {
        method: 'POST',
        body: { year: state.anchor.y, month: state.anchor.m },
      });
      renderPreview();
      const dlg = document.getElementById('previewDlg');
      if (!dlg.open) dlg.showModal();
    } catch (err) {
      FA.toast(err.message, true);
    }
  }

  function renderPreview() {
    state.previewEditing = null;
    document.getElementById('previewMonthLabel').textContent =
      `${state.preview.year}年${state.preview.month}月`;
    const head = '<tr><th>渠道</th><th>月末余额</th><th>月末结转</th><th>月末差值</th></tr>';
    document.querySelector('#previewTable thead').innerHTML = head;
    document.querySelector('#previewTable tbody').innerHTML =
      (state.preview.rows || []).map((r, idx) => previewRowHtml(r, idx)).join('') ||
      '<tr><td colspan="4" class="sub">暂无渠道</td></tr>';
  }

  // 金额 span：负数红色（严格 < 0），复用 FA.fen2yuan 万分位展示
  function amtSpan(v) {
    return `<span class="${v < 0 ? 'amt amount-neg' : 'amt'}">${FA.fen2yuan(v)}</span>`;
  }

  // 月末余额 span：实时来源灰色优先（含负值），人工来源负数红标/其余默认色
  function settleSpan(settle) {
    if (settle.source === 'realtime') {
      return `<span class="amt" style="color:var(--muted)">${FA.fen2yuan(settle.value)}</span>`;
    }
    return amtSpan(settle.value);
  }

  // 双击修改结转后的即时重算：按生效月末余额 r.settle.value 套用两类公式
  function previewDiff(r) {
    const isCredit = r.card_type === '信用卡' || r.card_type === '贷款';
    const diff = isCredit ? r.settle.value - (r.fixed_credits + r.carry) : r.settle.value - r.carry;
    const note = isCredit ? '信用卡类：月末余额-(固定额度+月末结转)' : '其他类：月末余额-月末结转';
    return { diff, note };
  }

  // 核算视图单行：初次渲染直接用后端 diff/diff_note；双击修改结转后按新 carry 即时重算
  function previewRowHtml(r, idx) {
    const rows = state.preview.rows || [];
    const prev = idx > 0 ? rows[idx - 1] : null;
    const boundary = !!prev && String(prev.card_type || '') !== String(r.card_type || '');
    const settleHtml = settleSpan(r.settle);
    const diffHtml = `<span class="${r.diff < 0 ? 'amt amount-neg' : 'amt'}" title="${FA.esc(r.diff_note)}">${FA.fen2yuan(r.diff)}</span>`;
    return `<tr${boundary ? ' class="type-boundary"' : ''} data-idx="${idx}"><td class="chan"><span class="s-name">${FA.esc(r.card_name)}</span><span class="badge ${isCreditCard(r) ? 'badge-quota' : 'badge-balance'}">${isCreditCard(r) ? '额度' : '余额'}</span></td><td class="num">${settleHtml}</td><td class="cell preview-carry" data-idx="${idx}" title="双击修改">${amtSpan(r.carry)}</td><td class="preview-diff">${diffHtml}</td></tr>`;
  }

  // 双击「月末结转」进入编辑：回车/失焦保存，改后立即用新 carry 重算该行差值
  function startPreviewCarryEdit(idx) {
    if (state.previewEditing !== null) return;
    const r = state.preview.rows[idx];
    const td = document.querySelector(`td.preview-carry[data-idx="${idx}"]`);
    if (!r || !td) return;
    const val = FA.fen2yuan(r.carry).replace(/,/g, '');
    // 输入框绝对覆盖月格：宽高等于月格，不改变列宽/行高
    const input = document.createElement('input');
    input.id = 'previewCarryInput';
    input.className = 'cell-edit-input';
    input.inputMode = 'decimal';
    input.value = val;
    input.placeholder = '请录入月末结转金额';
    td.classList.add('cell-editing');
    td.appendChild(input);
    input.focus();
    input.select();
    const save = () => {
      const res = FA.amount.parse(input.value, { allowZero: true });
      if (!res.ok) {
        FA.toast('金额不合法：' + FA.amount.hint(res.reason), true);
        return;
      }
      r.carry = res.fen;
      state.previewEditing = null;
      patchPreviewRow(idx);
    };
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') { e.preventDefault(); save(); }
      if (e.key === 'Escape') { state.previewEditing = null; renderPreview(); }
    });
    input.addEventListener('focusout', () => { if (state.previewEditing !== null) save(); });
    state.previewEditing = idx;
  }

  // 保存后只回填该行结转与差值（避免整表重拉）
  function patchPreviewRow(idx) {
    const r = state.preview.rows[idx];
    const tr = document.querySelector(`#previewTable tr[data-idx="${idx}"]`);
    if (!r || !tr) return;
    const { diff, note } = previewDiff(r);
    r.diff = diff;
    r.diff_note = note;
    const carryTd = tr.querySelector('td.preview-carry');
    carryTd.classList.remove('cell-editing');
    carryTd.innerHTML = amtSpan(r.carry);
    tr.querySelector('td.preview-diff').innerHTML =
      `<span class="${diff < 0 ? 'amt amount-neg' : 'amt'}" title="${FA.esc(note)}">${FA.fen2yuan(diff)}</span>`;
  }

  function closePreview() {
    state.previewEditing = null;
    const dlg = document.getElementById('previewDlg');
    if (dlg.open) dlg.close();
  }

  async function submitSettlement() {
    try {
      // 提交以界面最终值为准：每行携带当前 carry（含双击修改后的值），后端优先采用
      const res = await FA.api('/api/settlements/submit', {
        method: 'POST',
        body: {
          year: state.anchor.y,
          month: state.anchor.m,
          rows: (state.preview.rows || []).map((r) => ({ card_id: r.card_id, carry: r.carry })),
        },
      });
      FA.toast(`已提交 ${res.year}年${res.month}月月结，回填 ${res.carry} 个渠道结转`);
      state.tab = 'carry';
      updateTabUrl(state.tab);
      closePreview();
      await load();
    } catch (err) {
      FA.toast(err.message, true);
    }
  }

  // ---------- 余额/结转推算：先预览后提交（design §15.5） ----------

  const INFER_KIND_LABELS = { settle: '余额推算', carry: '短期结转', external: '额度外结转' };

  function inferCardById(id) {
    return state.cards.find((c) => c.id === id) || null;
  }

  function fillInferCardOptions(kind, preferredId) {
    const sel = document.getElementById('inferCardSel');
    const cards = kind === 'external' ? state.cards.filter(isCreditCard) : state.cards;
    const current = preferredId !== undefined ? preferredId : sel.value;
    const chosen = cards.some((c) => c.id === current) ? current : (cards[0] ? cards[0].id : '');
    sel.innerHTML = cards.length
      ? cards.map((c) => `<option value="${FA.esc(c.id)}"${c.id === chosen ? ' selected' : ''}>${FA.esc(c.card_name)}（${FA.esc(c.card_type || '')}）</option>`).join('')
      : `<option value="">${kind === 'external' ? '暂无信用卡渠道' : '暂无渠道'}</option>`;
  }

  function showInferErr(message) {
    const errEl = document.getElementById('inferErr');
    errEl.textContent = message || '';
    errEl.style.display = message ? 'block' : 'none';
  }

  function updateInferRisk() {
    const riskEl = document.getElementById('inferRisk');
    const card = inferCardById(document.getElementById('inferCardSel').value);
    const show = state.inferMode === 'settle' && !!card && !isLoanCard(card);
    riskEl.style.display = show ? '' : 'none';
    document.getElementById('inferRiskText').textContent = show
      ? '风险提示：非贷款渠道推算可能覆盖已有余额，请核对预览后再提交。'
      : '';
  }

  function updateInferStage() {
    const preview = state.inferStage === 'preview';
    const isSettle = state.inferMode === 'settle';
    document.getElementById('inferParams').style.display = preview ? 'none' : '';
    document.getElementById('inferPreviewPane').style.display = preview ? '' : 'none';
    const visible = {
      inferCancelBtn: !preview,
      inferConfirmBtn: !preview && isSettle,
      inferCarryBtn: !preview && !isSettle,
      inferExternalBtn: !preview && !isSettle,
      inferBackBtn: preview,
      inferSubmitBtn: preview,
    };
    Object.keys(visible).forEach((id) => {
      const btn = document.getElementById(id);
      btn.style.display = visible[id] ? '' : 'none';
      btn.disabled = state.infering;
    });
  }

  function renderInferPreview() {
    const res = state.inferPreview;
    if (!res) return;
    const card = inferCardById(res.card_id);
    const kindLabel = INFER_KIND_LABELS[res.kind] || res.kind;
    document.getElementById('inferRangeHint').textContent =
      `${res.from_year}年${res.from_month}月 ~ ${res.to_year}年${res.to_month}月`;
    const notes = [];
    if (card) notes.push(`${card.card_name}（${card.card_type || ''}）`);
    notes.push(kindLabel);
    notes.push(`共 ${res.updated} 个月（含无变化月份）`);
    if (res.kind === 'settle' && card && !isLoanCard(card)) {
      notes.push('风险提示：非贷款渠道推算可能覆盖已有余额，请核对后提交');
    }
    document.getElementById('inferPreviewHint').textContent = notes.join(' · ');
    const html = (res.rows || []).map((r) => {
      const diff = !!r.changed;
      const cell = (v) => {
        if (v === null || v === undefined || v === 0) {
          return `<td class="num${diff ? ' infer-diff' : ''}">-</td>`;
        }
        const cls = ['num', v < 0 ? 'amount-neg' : '', diff ? 'infer-diff' : ''].filter(Boolean).join(' ');
        return `<td class="${cls}">${FA.fen2yuan(v)}</td>`;
      };
      return `<tr><td>${r.year}/${String(r.month).padStart(2, '0')}</td>${cell(r.existing)}${cell(r.inferred)}</tr>`;
    }).join('');
    document.querySelector('#inferPreviewTable tbody').innerHTML = html;
  }

  function openInferDlg() {
    const mode = state.tab === 'settle' ? 'settle' : 'carry';
    state.inferMode = mode;
    state.inferKind = mode;
    state.inferStage = 'params';
    state.inferPreview = null;
    state.infering = false;
    fillInferCardOptions(mode);
    const ySel = document.getElementById('inferYearSel');
    const t = new Date();
    const years = [];
    for (let y = 2009; y <= t.getFullYear() + 1; y++) years.push(y);
    ySel.innerHTML = years.map((y) => `<option value="${y}"${y === state.anchor.y ? ' selected' : ''}>${y} 年</option>`).join('');
    document.getElementById('inferMonthSel').innerHTML = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
      .map((m) => `<option value="${m}"${m === state.anchor.m ? ' selected' : ''}>${m} 月</option>`).join('');
    document.getElementById('inferTitle').textContent = mode === 'settle' ? '余额推算' : '结转推算';
    document.getElementById('inferRangeHint').textContent = '起始月 ~ 当前自然月';
    document.getElementById('inferHint').textContent = mode === 'settle'
      ? '以上月结转（缺失按 0）为基线，逐月叠加当月明细推算：信用卡额度=固定额度+结转，其他渠道（含贷款）余额=结转。点击「推算」先生成预览，确认后提交才写入。'
      : '短期结转：所有渠道按「上月结转+当月明细」简单滚动（信用卡不参与外额）；额度外结转：仅信用卡，按不占额度贷款未来未还本金计算。点击对应按钮先生成预览，确认后提交才写入。';
    showInferErr('');
    updateInferRisk();
    updateInferStage();
    const dlg = document.getElementById('inferDlg');
    if (!dlg.open) dlg.showModal();
  }

  function closeInferDlg() {
    const dlg = document.getElementById('inferDlg');
    if (dlg.open) dlg.close();
  }

  function backToInferParams() {
    if (state.infering) return;
    state.inferStage = 'params';
    state.inferPreview = null;
    if (state.inferMode === 'carry' && state.inferKind === 'external') {
      state.inferKind = 'carry';
      fillInferCardOptions('carry', document.getElementById('inferCardSel').value);
    }
    document.getElementById('inferRangeHint').textContent = '起始月 ~ 当前自然月';
    showInferErr('');
    updateInferRisk();
    updateInferStage();
  }

  async function previewInfer(kind) {
    if (state.infering) return;
    showInferErr('');
    const sel = document.getElementById('inferCardSel');
    const prevCardId = sel.value;
    if (kind === 'external') {
      const credits = state.cards.filter(isCreditCard);
      const preferred = credits.some((c) => c.id === prevCardId) ? prevCardId : '';
      fillInferCardOptions('external', preferred);
      if (!credits.length) {
        state.inferKind = 'external';
        updateInferRisk();
        showInferErr('暂无信用卡渠道，无法执行额度外结转');
        return;
      }
    } else {
      fillInferCardOptions(kind, prevCardId);
    }
    state.inferKind = kind;
    updateInferRisk();
    const cardId = sel.value;
    const year = Number(document.getElementById('inferYearSel').value);
    const month = Number(document.getElementById('inferMonthSel').value);
    if (!cardId) {
      showInferErr('请选择渠道');
      return;
    }
    state.infering = true;
    updateInferStage();
    try {
      const res = await FA.api('/api/settlements/infer/preview', {
        method: 'POST',
        body: { kind, card_id: cardId, year, month },
      });
      state.inferPreview = res;
      state.inferStage = 'preview';
      renderInferPreview();
      showInferErr('');
    } catch (err) {
      showInferErr(err.message);
    } finally {
      state.infering = false;
      updateInferStage();
    }
  }

  async function submitInfer() {
    if (state.infering || !state.inferPreview) return;
    const preview = state.inferPreview;
    state.infering = true;
    updateInferStage();
    try {
      const res = await FA.api('/api/settlements/infer', {
        method: 'POST',
        body: { kind: preview.kind, card_id: preview.card_id, year: preview.from_year, month: preview.from_month },
      });
      closeInferDlg();
      FA.toast(`已推算 ${res.from_year}年${res.from_month}月 ~ ${res.to_year}年${res.to_month}月，更新 ${res.updated} 个月`);
      await load();
    } catch (err) {
      showInferErr(err.message);
    } finally {
      state.infering = false;
      updateInferStage();
    }
  }

  // ---------- 事件与初始化 ----------

  function bindEvents() {
    document.querySelectorAll('#tabs button').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.tab = btn.dataset.tab;
        updateTabUrl(state.tab);
        render();
      });
    });
    document.getElementById('gridTable').addEventListener('dblclick', (e) => {
      const td = e.target.closest('td.cell');
      if (!td || state.editing) return;
      const lineEl = e.target.closest('[data-line]');
      const line = lineEl ? lineEl.dataset.line : 'short';
      if (line === 'external') return;
      startEdit(td.dataset.card, Number(td.dataset.y), Number(td.dataset.m), td.dataset.kind, line);
    });
    document.getElementById('previewTable').addEventListener('dblclick', (e) => {
      const td = e.target.closest('td.preview-carry');
      if (!td || state.previewEditing !== null) return;
      startPreviewCarryEdit(Number(td.dataset.idx));
    });
    document.getElementById('previewBtn').addEventListener('click', openPreview);
    document.getElementById('repreviewBtn').addEventListener('click', openPreview);
    document.getElementById('inferBtn').addEventListener('click', openInferDlg);
    document.getElementById('inferCancelBtn').addEventListener('click', closeInferDlg);
    document.getElementById('inferConfirmBtn').addEventListener('click', () => previewInfer('settle'));
    document.getElementById('inferCarryBtn').addEventListener('click', () => previewInfer('carry'));
    document.getElementById('inferExternalBtn').addEventListener('click', () => previewInfer('external'));
    document.getElementById('inferBackBtn').addEventListener('click', backToInferParams);
    document.getElementById('inferSubmitBtn').addEventListener('click', submitInfer);
    document.getElementById('inferCardSel').addEventListener('change', updateInferRisk);
    document.getElementById('inferDlg').addEventListener('close', () => {
      state.inferStage = 'params';
      state.inferPreview = null;
      state.infering = false;
    });
    document.getElementById('submitBtn').addEventListener('click', submitSettlement);
    document.getElementById('backBtn').addEventListener('click', () => {
      closePreview();
      state.tab = 'settle';
      updateTabUrl(state.tab);
      render();
    });
    // ESC 关闭弹窗时同步清理预览编辑态并刷新网格
    document.getElementById('previewDlg').addEventListener('close', () => {
      state.previewEditing = null;
      render();
    });
    const onAnchorChange = () => {
      state.anchor = {
        y: Number(document.getElementById('anchorYearSel').value),
        m: Number(document.getElementById('anchorMonthSel').value),
      };
      load();
    };
    document.getElementById('anchorYearSel').addEventListener('change', onAnchorChange);
    document.getElementById('anchorMonthSel').addEventListener('change', onAnchorChange);
  }

  function initToolbar() {
    const anchor = defaultAnchor();
    state.anchor = anchor;
    state.months = computeMonths(anchor);
    const t = new Date();
    const years = [];
    for (let y = 2009; y <= t.getFullYear() + 1; y++) {
      years.push(`<option value="${y}"${y === anchor.y ? ' selected' : ''}>${y} 年</option>`);
    }
    document.getElementById('anchorYearSel').innerHTML = years.join('');
    document.getElementById('anchorMonthSel').innerHTML = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
      .map((m, i, arr) => `<option value="${m}"${m === anchor.m ? ' selected' : ''}>${m} 月</option>`)
      .join('');
    document.getElementById('todayLabel').textContent = FA.today();
  }

  function init() {
    FA.header('settlement');
    state.tab = tabFromUrl();
    initToolbar();
    renderTabs();
    bindEvents();
    load();
  }

  init();
})();
