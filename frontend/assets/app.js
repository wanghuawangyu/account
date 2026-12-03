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

  return { header, api, toast, fen2yuan, yuan2fen, esc, today, currentMonth, options, amountCell };
})();
