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
  };

  const creditLike = (card) => card.card_type === '信用卡' || card.card_type === '贷款';
  const rowOf = (cardId, y) => state.rows.find((r) => r.card_id === cardId && r.year === y) || null;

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
      state.cards = (cards || []).filter((c) => c.is_card_active === 1);
      state.rows = lists.filter(Boolean).flat();
      render();
    } catch (err) {
      FA.toast(err.message, true);
    }
  }

  // ---------- 网格渲染 ----------

  function render() {
    if (document.getElementById('previewSection').style.display !== 'none') return;
    renderTabs();
    const head = `<tr><th style="min-width:110px">渠道</th>${state.months
      .map((col) => `<th>${col.m}月${col.y !== state.anchor.y ? `<small>${col.y}</small>` : ''}</th>`)
      .join('')}</tr>`;
    document.querySelector('#gridTable thead').innerHTML = head;
    const body = state.cards
      .map((card) => gridRowHtml(card))
      .join('');
    document.querySelector('#gridTable tbody').innerHTML = body;
    document.getElementById('empty').style.display = state.cards.length ? 'none' : 'block';
    document.getElementById('empty').textContent = state.tab === 'settle'
      ? '暂无启用渠道，请先在渠道设置中添加'
      : '暂无启用渠道，请先在渠道设置中添加';
  }

  function renderTabs() {
    document.querySelectorAll('#tabs button').forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.tab === state.tab);
    });
    document.getElementById('rangeLabel').textContent =
      `${state.months[0].y}年${state.months[0].m}月 ~ ${state.months[11].y}年${state.months[11].m}月`;
    // 「月结核算」仅余额录入页签提供，切换到结转查看时隐藏
    document.getElementById('previewBtn').style.display = state.tab === 'settle' ? '' : 'none';
  }

  function gridRowHtml(card) {
    const cells = state.months
      .map((col) => gridCellHtml(card, col))
      .join('');
    return `<tr data-id="${card.id}"><td class="chan"><span class="s-name">${FA.esc(card.card_name)}</span><span class="badge">${creditLike(card) ? '额度' : '余额'}</span></td>${cells}</tr>`;
  }

  // 单元格：A 类页签显示 settle_mX，结转页签显示 carry_mX；双击进入编辑
  function gridCellHtml(card, col) {
    const row = rowOf(card.id, col.y);
    const key = state.tab === 'settle' ? 'settle' : 'carry';
    const fen = row ? row[key + '_m' + col.m] : null;
    const cls = fen < 0 ? 'amt amount-neg' : 'amt';
    return `<td class="cell" data-card="${card.id}" data-y="${col.y}" data-m="${col.m}" data-kind="${state.tab}" title="双击编辑">${fen === null || fen === undefined ? '<span class="amt">-</span>' : `<span class="${cls}">${FA.fen2yuan(fen)}</span>`}</td>`;
  }

  // ---------- 双击编辑即时保存 ----------

  function cellHint(card, kind) {
    if (kind === 'carry') return '请录入月末结转金额';
    return creditLike(card) ? '请录入该渠道可用额度' : '请录入渠道内卡片余额';
  }

  function startEdit(cardId, y, m, kind) {
    if (state.editing) return;
    const td = document.querySelector(`td.cell[data-card="${cardId}"][data-y="${y}"][data-m="${m}"]`);
    if (!td || td.dataset.kind !== kind) return;
    const card = state.cards.find((c) => c.id === cardId);
    if (!card) return;
    const row = rowOf(cardId, y);
    const raw = row ? row[kind + '_m' + m] : null;
    const val = raw === null || raw === undefined ? '' : FA.fen2yuan(raw).replace(/,/g, '');
    td.innerHTML = `<input id="cellInput" inputmode="decimal" value="${FA.esc(val)}" style="width:100%" placeholder="${cellHint(card, kind)}" />`;
    const input = document.getElementById('cellInput');
    input.focus();
    input.select();
    const save = async () => {
      // 空输入 = 清除该月值；非空走金额校验
      let value = null;
      if (input.value.trim() !== '') {
        const res = FA.amount.parse(input.value, kind === 'settle' ? { allowZero: true, positiveOnly: true } : { allowZero: true });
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
        patchCell(cardId, y, m, kind, value);
        render();
      } catch (err) {
        FA.toast(err.message, true);
      }
    };
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') { e.preventDefault(); save(); }
      if (e.key === 'Escape') { state.editing = null; render(); }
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
    } catch (err) {
      FA.toast(err.message, true);
    }
  }

  function renderPreview() {
    document.getElementById('tabsBar').style.display = 'none';
    document.getElementById('gridWrap').closest('.card').style.display = 'none';
    document.getElementById('previewSection').style.display = '';
    document.getElementById('previewMonthLabel').textContent =
      `${state.preview.year}年${state.preview.month}月`;
    const head = `<tr><th style="min-width:150px">渠道</th><th>月末余额<small>A 值</small></th><th>月末结转<small>核算值</small></th><th>月末差值</th></tr>`;
    document.querySelector('#previewTable thead').innerHTML = head;
    const body = (state.preview.rows || [])
      .map((r) => {
        const settleHtml = r.settle === null
          ? '<span class="amt">-</span>'
          : `<span class="${r.settle < 0 ? 'amt amount-neg' : 'amt'}">${FA.fen2yuan(r.settle)}</span>`;
        const carryHtml = `<span class="${r.carry < 0 ? 'amt amount-neg' : 'amt'}">${FA.fen2yuan(r.carry)}</span>`;
        const diffHtml = r.diff === null
          ? '<span class="amt" style="color:var(--muted)">未录入</span>'
          : `<span class="${r.diff < 0 ? 'amt amount-neg' : 'amt'}" title="${FA.esc(r.diff_note)}">${FA.fen2yuan(r.diff)}</span>`;
        return `<tr><td class="chan"><span class="s-name">${FA.esc(r.card_name)}</span><span class="sub">${FA.esc(r.card_type)}</span></td><td>${settleHtml}</td><td>${carryHtml}</td><td>${diffHtml}</td></tr>`;
      })
      .join('');
    document.querySelector('#previewTable tbody').innerHTML = body || '<tr><td colspan="4" class="sub">暂无启用渠道</td></tr>';
  }

  function closePreview() {
    document.getElementById('previewSection').style.display = 'none';
    document.getElementById('tabsBar').style.display = '';
    document.getElementById('gridWrap').closest('.card').style.display = '';
  }

  async function submitSettlement() {
    try {
      const res = await FA.api('/api/settlements/submit', {
        method: 'POST',
        body: { year: state.anchor.y, month: state.anchor.m },
      });
      FA.toast(`已提交 ${res.year}年${res.month}月月结，回填 ${res.carry} 个渠道结转`);
      state.tab = 'carry';
      closePreview();
      await load();
    } catch (err) {
      FA.toast(err.message, true);
    }
  }

  // ---------- 事件与初始化 ----------

  function bindEvents() {
    document.querySelectorAll('#tabs button').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.tab = btn.dataset.tab;
        render();
      });
    });
    document.getElementById('gridTable').addEventListener('dblclick', (e) => {
      const td = e.target.closest('td.cell');
      if (!td || state.editing) return;
      startEdit(td.dataset.card, Number(td.dataset.y), Number(td.dataset.m), td.dataset.kind);
    });
    document.getElementById('previewBtn').addEventListener('click', openPreview);
    document.getElementById('repreviewBtn').addEventListener('click', openPreview);
    document.getElementById('submitBtn').addEventListener('click', submitSettlement);
    document.getElementById('backBtn').addEventListener('click', closePreview);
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
    initToolbar();
    bindEvents();
    load();
  }

  init();
})();
