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

  function ratePercent(v) {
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
      <a href="#" data-act="del" data-id="${loan.id}" data-name="${FA.esc(loan.loan_name)}" data-details="${loan.detail_no ? 1 : 0}">删除</a>`;
  }

  function fillSelect(sel, list, value, labelOf) {
    sel.innerHTML = '<option value="">未设置</option>' + list
      .map((x) => `<option value="${x.id}" ${x.id === value ? 'selected' : ''}>${FA.esc(labelOf(x))}</option>`)
      .join('');
  }

  async function load() {
    const loans = await FA.api('/api/loans');
    cards = await FA.api('/api/cards');
    if (!subjects.length) {
      subjects = await FA.api('/api/subjects?active=1');
      projects = await FA.api('/api/projects?active=1');
    }
    tbody.innerHTML = loans.map((l) => `
      <tr>
        <td>${FA.esc(l.loan_name)}</td>
        <td>${FA.esc(l.loan_start_date)}</td>
        <td>${l.loan_repay_day}</td>
        <td>${l.loan_periods}</td>
        <td class="num">${FA.fen2yuan(l.loan_amount)}</td>
        <td>${FA.esc(l.card_name)}</td>
        <td>${l.interest_periods}</td>
        <td>${FA.esc(l.interest_method)}</td>
        <td>${ratePercent(l.interest_rate_year)}</td>
        <td>${l.is_occupy_credits === 1 ? '是' : '否'}</td>
        <td>${FA.esc(l.repayment_method)}</td>
        <td>${statusCell(l)}</td>
        <td class="num">${FA.fen2yuan(l.prepayment_fee)}</td>
        <td class="ops">${rowActions(l)}</td>
      </tr>`).join('');
    emptyEl.style.display = loans.length ? 'none' : 'block';
  }

  // 行内操作（事件委托）
  tbody.addEventListener('click', async (e) => {
    const a = e.target.closest('a[data-act]');
    if (!a) return;
    e.preventDefault();
    const id = a.dataset.id;
    if (a.dataset.act === 'edit') {
      editingId = id;
      fillSelect(document.getElementById('e_subject'), subjects, a.dataset.subject || '', (x) => x.subject_name);
      fillSelect(document.getElementById('e_project'), projects, a.dataset.project || '', (x) => x.project_name);
      editDlg.showModal();
      return;
    }
    if (a.dataset.act === 'del') {
      const name = a.dataset.name;
      const hasDetails = a.dataset.details === '1';
      // 二次确认：有明细的贷款额外提示明细一并清除
      if (hasDetails) {
        if (!confirm(`确认删除贷款「${name}」？\n该贷款已生成明细，删除后明细一并清除，不可恢复。`)) return;
        if (!confirm(`再次确认：删除「${name}」及其全部明细？此操作不可恢复。`)) return;
      } else if (!confirm(`确认删除贷款「${name}」？`)) return;
      const res = await FA.api(`/api/loans/${a.dataset.id}`, { method: 'DELETE' });
      if (res !== null) FA.toast('删除失败：' + (res.error || '未知错误'), true);
      else FA.toast('已删除');
      load();
      return;
    }
    if (a.dataset.act === 'toggle') {
      await FA.api(`/api/loans/${id}`, {
        method: 'PUT',
        body: { is_repaid: Number(a.dataset.repaid) },
      });
      FA.toast(a.dataset.repaid === '1' ? '已标记为进行中' : '已标记为已结清');
      load();
    }
  });

  // 新增表单
  document.getElementById('addBtn').addEventListener('click', () => {
    const loanCards = cards.filter((c) => ['贷款', '信用卡'].includes((c.card_type || '').trim()));
    document.getElementById('f_card').innerHTML = loanCards
      .map((c) => `<option value="${c.id}">${FA.esc(c.card_name)}（${FA.esc(c.card_type)}）</option>`)
      .join('');
    form.querySelector('.dlg-head').textContent = '新增贷款';
    // 起算日期：接入 FA.date（失焦格式化 + 提交时补全年份，与其他页面口径一致）
    FA.date.bind(document.getElementById('f_start'));
    fillSelect(document.getElementById('f_subject'), subjects, '', (x) => x.subject_name);
    fillSelect(document.getElementById('f_project'), projects, '', (x) => x.project_name);
    dlg.showModal();
  });

  // 编辑弹层（仅科目/项目）
  const editDlg = document.getElementById('editDlg');
  const editForm = document.getElementById('editForm');
  let editingId = null;

  // 利率方式联动标签：年/月/日/季利率
  const rateLabel = document.querySelector('label[for="f_rate"]');
  const syncRateLabel = () => {
    const rt = document.getElementById('f_rate_type').value;
    rateLabel.textContent = rt === '年利率' ? '年利率（%）*' : `${rt}（%）*`;
  };
  document.getElementById('f_rate_type').addEventListener('change', syncRateLabel);
  syncRateLabel();

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const fen = FA.yuan2fen(document.getElementById('f_amount').value);
    if (!fen || fen <= 0) return FA.toast('贷款金额必须为正数', true);
    const rate = Math.round(Number(document.getElementById('f_rate').value) * 100);
    const day = Number(document.getElementById('f_day').value);
    const periods = Number(document.getElementById('f_periods').value);
    if (!(periods >= 1 && periods <= 600)) return FA.toast('期数必须在 1~600 之间', true);
    if (!(day >= 1 && day <= 31)) return FA.toast('每月还款日必须在 1~31 之间', true);
    if (!(rate >= 0 && rate <= 10000)) return FA.toast('年利率必须在 0~100% 之间', true);
    const startRes = FA.date.read(document.getElementById('f_start'), { allowEmpty: false });
    if (!startRes.ok) return FA.toast(FA.date.hint, true);
    try {
      await FA.api('/api/loans', {
        method: 'POST',
        body: {
          loan_name: document.getElementById('f_name').value.trim(),
          loan_start_date: startRes.value,
          loan_repay_day: day,
          loan_periods: periods,
          loan_amount: fen,
          card_id: document.getElementById('f_card').value,
          interest_method: document.getElementById('f_method').value,
          interest_rate_year: rate,
          rate_type: document.getElementById('f_rate_type').value,
          repayment_method: document.getElementById('f_repay').value,
          repayment_cycle: document.getElementById('f_cycle').value,
          is_occupy_credits: Number(document.getElementById('f_occupy').value),
          subject_id: document.getElementById('f_subject').value || null,
          project_id: document.getElementById('f_project').value || null,
        },
      });
      FA.toast('贷款已创建，点「更新明细」生成期次明细');
      dlg.close();
      load();
    } catch (err) {
      FA.toast(err.message, true);
    }
  });

  // 编辑弹层提交：仅科目/项目，保存后存量明细同步回填
  editForm.addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      await FA.api(`/api/loans/${editingId}/basic`, {
        method: 'PUT',
        body: {
          subject_id: document.getElementById('e_subject').value || null,
          project_id: document.getElementById('e_project').value || null,
        },
      });
      FA.toast('科目/项目已更新，存量明细已同步');
      editDlg.close();
      load();
    } catch (err) {
      FA.toast(err.message, true);
    }
  });

  load();
})();
