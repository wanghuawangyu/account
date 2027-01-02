/* 家庭账单 V0 公共脚本：顶部导航 + 用户下拉 + 接口封装 + 金额换算 */

const FA = (() => {
  const NAV = [
    { href: 'overview.html', label: '账户总览', key: 'overview' },
    { href: 'detail_add.html', label: '添加明细', key: 'add' },
    { href: 'detail_list.html', label: '明细列表', key: 'list' },
    { href: 'bill_manage.html', label: '账单管理', key: 'bill' },
    { href: 'loan.html', label: '贷款管理', key: 'loan' },
    { href: 'settlement.html', label: '月底结账', key: 'settlement' },
    { href: 'report.html', label: '报表汇总', key: 'report' },
  ];
  // 窄屏折叠：实测可用宽，放不下时后 3 项收入「⋯」下拉（NAV_PRIMARY 前 3 项常驻）
  const NAV_PRIMARY = 3;

  const SETTINGS = [
    { href: 'setting_trade.html', label: '账目设置', key: 'trade' },
    { href: 'setting_card.html', label: '渠道设置', key: 'card' },
    { href: 'setting_subject.html', label: '科目设置', key: 'subject' },
    { href: 'setting_project.html', label: '项目设置', key: 'project' },
  ];

  function header(activeKey) {
    const holder = document.getElementById('app-header');
    if (!holder) return;
    const isActive = (n) => `class="${n.key === activeKey ? 'active' : ''}"`;
    const primary = NAV.slice(0, NAV_PRIMARY).map(
      (n) => `<a href="${n.href}" ${isActive(n)}>${n.label}</a>`
    ).join('');
    const rest = NAV.slice(NAV_PRIMARY);
    const restLinks = rest.map(
      (n) => `<a href="${n.href}" ${isActive(n)}>${n.label}</a>`
    ).join('');
    const menu = SETTINGS.map(
      (s) => `<a href="${s.href}" class="${s.key === activeKey ? 'active' : ''}">${s.label}</a>`
    ).join('');
    holder.innerHTML = `
      <div class="topbar">
        <div class="brand">家庭<span>账单</span></div>
        <nav class="nav">
          ${primary}
          <span class="nav-optional">${restLinks}</span>
          <button type="button" class="nav-more" id="navMore" title="更多菜单">⋯</button>
        </nav>
        <div class="dropdown nav-drop" id="navDrop">${restLinks}</div>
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
    // 导航折叠：实测展开态内容宽 vs 顶栏可用宽，放不下即折叠（菜单绝不换行）
    const navEl = holder.querySelector('.nav');
    const moreBtn = document.getElementById('navMore');
    const drop = document.getElementById('navDrop');
    moreBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      // 下拉挂在 topbar（不在可横向滚动的 nav 内，避免撑出滚动条/被裁剪）；
      // 先打开再按视口矩形换算到 topbar 坐标系，右缘与「⋯」按钮右缘对齐
      const willOpen = !drop.classList.contains('open');
      drop.classList.toggle('open');
      if (willOpen) {
        const topbar = holder.querySelector('.topbar');
        const br = moreBtn.getBoundingClientRect();
        const pr = topbar.getBoundingClientRect();
        drop.style.left = Math.max(0, br.right - pr.left - drop.offsetWidth) + 'px';
        drop.style.top = (br.bottom - pr.top + 6) + 'px';
      }
    });
    document.addEventListener('click', () => drop.classList.remove('open'));
    const syncCollapse = () => {
      drop.classList.remove('open');
      const topbar = holder.querySelector('.topbar');
      const brand = holder.querySelector('.brand');
      const user = document.getElementById('userMenu');
      if (!topbar || !brand || !user) return;
      // padding 36 + gap×3(18×3) + 品牌 + 用户区
      const avail = topbar.clientWidth - 36 - 54 - brand.offsetWidth - user.offsetWidth;
      // 临时展开量内容宽（同步测量，无视觉闪烁）
      document.body.classList.remove('nav-collapsed');
      const navW = navEl.scrollWidth;
      document.body.classList.toggle('nav-collapsed', navW > avail + 2);
    };
    syncCollapse();
    window.addEventListener('resize', syncCollapse);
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
      const err = new Error(msg);
      if (data && typeof data === 'object' && data.field) err.field = data.field;
      throw err;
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

  /** 分 → 元（含万分位分组 - 每 4 位数字一个逗号，两位小数） */
  function fen2yuan(fen) {
    const n = Number(fen || 0);
    const neg = n < 0;
    const abs = Math.abs(n);
    const [i, d] = (abs / 100).toFixed(2).split('.');
    return (neg ? '-' : '') + i.replace(/\B(?=(\d{4})+(?!\d))/g, ',') + '.' + d;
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

  // ---------- 日期 / 金额输入（宽松解析只在录入端，落库前必须是标准值） ----------

  const DATE_HINT = '日期不合法，可用 1-25、27-1-25、2026-01-25';
  const AMOUNT_HINT = '金额只能填数字或四则算式，可带负号，最多两位小数，支持 + - * / 括号';
  const AMOUNT_MAX_FEN = 10000000000000; // 1000 亿元，与后端 MAX_AMOUNT_FEN 数值一致
  const EXPR_MAX_LEN = 200; // 算式最大字符数，超出判 too_long
  const EXPR_CHARS = /^[0-9+\-*/(). ]+$/; // 表达式字符白名单：数字、四则运算符、括号、小数点、空格

  function markInvalid(el, message) {
    if (!el) return;
    el.classList.add('invalid');
    if (message) el.title = message;
    el.setAttribute('aria-invalid', 'true');
  }

  function clearInvalid(el) {
    if (!el) return;
    el.classList.remove('invalid');
    el.removeAttribute('title');
    el.removeAttribute('aria-invalid');
  }

  /** 同一输入框 3 秒内只弹一次提示，避免连续失焦刷屏 */
  function hintOnce(el, message) {
    const now = Date.now();
    const last = Number((el && el.dataset.lastErrorAt) || 0);
    if (el) el.dataset.lastErrorAt = String(now);
    if (el && now - last < 3000) return;
    toast(message, true);
  }

  /** 全角转半角、分隔符统一为 `-`、折叠连字符；不改动数字本身 */
  function normalizeDateText(raw) {
    return String(raw == null ? '' : raw)
      .replace(/[\u3000\uFF10-\uFF19\uFF0F\uFF0E\uFF0D]/g, (c) => {
        if (c === '\u3000') return ' ';
        return String.fromCharCode(c.charCodeAt(0) - 0xfee0);
      })
      .trim()
      .replace(/[年月日/／.．·\s]+/g, '-')
      .replace(/-+/g, '-')
      .replace(/^-|-$/g, '');
  }

  /** 年月日 → `YYYY-MM-DD`；年 1900~2100，月日按真实日历校验 */
  function buildDate(y, m, d) {
    if (!Number.isInteger(y) || y < 1900 || y > 2100) return { ok: false, reason: 'bad_range' };
    if (!Number.isInteger(m) || m < 1 || m > 12) return { ok: false, reason: 'bad_day' };
    if (!Number.isInteger(d) || d < 1) return { ok: false, reason: 'bad_day' };
    const probe = new Date(Date.UTC(y, m - 1, d));
    if (probe.getUTCFullYear() !== y || probe.getUTCMonth() !== m - 1 || probe.getUTCDate() !== d) {
      return { ok: false, reason: 'bad_day' };
    }
    const p = (n) => String(n).padStart(2, '0');
    return { ok: true, value: `${String(y).padStart(4, '0')}-${p(m)}-${p(d)}` };
  }

  function dateSegments(text) {
    return text.split('-').map((seg) => (seg === '' ? null : seg));
  }

  /** 三段：首段 4 位 = 年-月-日；首末段 ≤2 位 = 年(补 20)-月-日；其余（含末段 4 位）判非法 */
  function parseThreeSegments(parts) {
    const [a, b, c] = parts;
    const num = (v) => Number(v);
    if (a.length === 4) return buildDate(num(a), num(b), num(c));
    if (a.length <= 2 && c.length <= 2) return buildDate(2000 + num(a), num(b), num(c));
    return { ok: false, reason: 'bad_shape' };
  }

  /** 两段：首段 1~12 视为月-日；13~31 且次段 1~12 视为日-月；年取今年 */
  function parseTwoSegments(parts, thisYear) {
    const a = Number(parts[0]);
    const b = Number(parts[1]);
    if (a >= 1 && a <= 12) return buildDate(thisYear, a, b);
    if (a >= 13 && a <= 31 && b >= 1 && b <= 12) return buildDate(thisYear, b, a);
    return { ok: false, reason: 'bad_shape' };
  }

  function parseDateInput(raw, todayStr) {
    const text = normalizeDateText(raw);
    if (!text) return { ok: false, reason: 'empty' };
    if (text.length > 32) return { ok: false, reason: 'too_long' };
    const parts = dateSegments(text);
    if (parts.some((seg) => seg === null || !/^\d+$/.test(seg))) {
      return { ok: false, reason: 'bad_shape' };
    }
    const thisYear = Number(String(todayStr || today()).slice(0, 4));
    if (parts.length === 1) {
      if (parts[0].length !== 8) return { ok: false, reason: 'bad_shape' };
      return buildDate(Number(parts[0].slice(0, 4)), Number(parts[0].slice(4, 6)), Number(parts[0].slice(6, 8)));
    }
    if (parts.length === 2) return parseTwoSegments(parts, thisYear);
    if (parts.length === 3) return parseThreeSegments(parts);
    return { ok: false, reason: 'bad_shape' };
  }

  /** 失焦格式化：成功写回标准值并清错；失败保留原文、标红并提示 */
  function formatDateInput(el) {
    if (!el) return false;
    const parsed = parseDateInput(el.value, today());
    if (parsed.ok) {
      if (el.value !== parsed.value) el.value = parsed.value;
      clearInvalid(el);
      return true;
    }
    if (parsed.reason === 'empty') {
      clearInvalid(el);
      return true;
    }
    markInvalid(el, DATE_HINT);
    hintOnce(el, DATE_HINT);
    return false;
  }

  /** 绑定固定日期框：属性 + 组合输入标记 + Enter 转 blur + 失焦格式化 */
  function bindDateInput(el) {
    if (!el || el.dataset.dateBound === '1') return;
    el.dataset.dateBound = '1';
    el.setAttribute('autocomplete', 'off');
    el.setAttribute('autocapitalize', 'off');
    el.setAttribute('spellcheck', 'false');
    el.addEventListener('compositionstart', () => { el.dataset.composing = '1'; });
    el.addEventListener('compositionend', () => { delete el.dataset.composing; });
    el.addEventListener('input', () => { clearInvalid(el); });
    el.addEventListener('keydown', (ev) => {
      if (ev.key !== 'Enter' || el.dataset.composing === '1') return;
      ev.preventDefault();
      el.blur();
    });
    el.addEventListener('blur', () => { formatDateInput(el); });
  }

  /** 提交读取：空值按 allowEmpty 填 emptyValue（缺省今天）或返回 empty 并标红 */
  function readDateInput(el, opts = {}) {
    const allowEmpty = opts.allowEmpty !== false;
    const parsed = parseDateInput(el ? el.value : '', today());
    if (parsed.ok) {
      clearInvalid(el);
      return parsed;
    }
    if (parsed.reason === 'empty' && allowEmpty) {
      const value = opts.emptyValue || today();
      if (el) {
        el.value = value;
        clearInvalid(el);
      }
      return { ok: true, value };
    }
    markInvalid(el, parsed.reason === 'empty' ? '日期不能为空' : DATE_HINT);
    return parsed;
  }

  function amountHint(reason) {
    switch (reason) {
      case 'empty': return '金额不能为空';
      case 'too_long': return '算式太长（最多 200 个字符）';
      case 'not_positive': return '金额必须为正数';
      case 'zero': return '金额不能为 0';
      case 'too_large': return '金额超出可录入范围（绝对值上限 1000 亿元）';
      default: return AMOUNT_HINT;
    }
  }

  /** 全角数字与运算符转半角并压缩空白（不改写表达式合法性） */
  function normalizeExprText(raw) {
    let text = String(raw == null ? '' : raw)
      .replace(/[\uFF10-\uFF19\uFF0B\uFF0D\uFF0A\uFF0F\uFF08\uFF09\uFF0E\u3000]/g,
        (c) => (c === '\u3000' ? ' ' : String.fromCharCode(c.charCodeAt(0) - 0xfee0)))
      .replace(/\s+/g, ' ')
      .trim();
    text = text
      .replace(/\(\s+/g, '(')
      .replace(/\s+\)/g, ')')
      .replace(/(?<=[\d)])\s*([+\-*/])\s*(?=[\d(])/g, '$1');
    return text.trim();
  }

  /** 纯数值（无千分位，允许正负号，最多两位小数） */
  function isPlainNumber(text) {
    return /^[+-]?\d+(?:\.\d{1,2})?$/.test(text);
  }

  /** 字符白名单：只允许数字、四则运算符、括号、小数点与空格 */
  function exprCharsOk(text) {
    return EXPR_CHARS.test(text);
  }

  /** 表达式结构校验：长度、字符集之外已过滤；括号配对且非空、无 ** 与 // */
  function exprStructureOk(text) {
    if (text.length > EXPR_MAX_LEN) return false;
    if (text.includes('**') || text.includes('//')) return false;
    if (/\(\s*\)/.test(text)) return false;
    // 单个数字最多两位小数（12.345 判非法，12.5 视为 12.50）
    for (const lit of text.match(/\d*\.\d+|\d+/g) || []) {
      const dot = lit.indexOf('.');
      if (dot >= 0 && lit.length - dot - 1 > 2) return false;
    }
    let depth = 0;
    for (const ch of text) {
      if (ch === '(') depth += 1;
      else if (ch === ')') { depth -= 1; if (depth < 0) return false; }
    }
    return depth === 0;
  }

  /** 算式求值 → 分：new Function 求值 + 有限数校验，再四舍五入到分 */
  function evalExprFen(text) {
    let value;
    try {
      value = new Function(`return (${text});`)();
    } catch (err) {
      return { ok: false, reason: 'format' };
    }
    if (typeof value !== 'number' || !Number.isFinite(value)) return { ok: false, reason: 'format' };
    const fen = Math.round(value * 100);
    if (!Number.isSafeInteger(fen) || Math.abs(fen) > Number.MAX_SAFE_INTEGER / 100) {
      return { ok: false, reason: 'too_large' };
    }
    return { ok: true, fen };
  }

  /**
   * 金额文本 → 分：纯数值走精确换算，含运算符走表达式求值。
   * 返回 {ok, fen, expr}；expr 仅在算式求值时非空，用于输入框右侧灰字回显。
   */
  function evalExpr(raw) {
    const text = normalizeExprText(raw);
    if (!text) return { ok: false, reason: 'empty' };
    if (isPlainNumber(text)) {
      const plain = text[0] === '+' ? text.slice(1) : text;
      const fen = yuan2fen(plain);
      if (Number.isNaN(fen)) return { ok: false, reason: 'format' };
      return { ok: true, fen, expr: '' };
    }
    // 顺序与文档一致：字符白名单 → 长度（too_long）→ 结构；exprStructureOk 内含同一长度判据，仅作防御
    if (!exprCharsOk(text)) return { ok: false, reason: 'format' };
    if (text.length > EXPR_MAX_LEN) return { ok: false, reason: 'too_long' };
    if (!exprStructureOk(text)) return { ok: false, reason: 'format' };
    const res = evalExprFen(text);
    if (!res.ok) return res;
    return { ok: true, fen: res.fen, expr: text };
  }

  /** 语义判断：零值 / 必须为正 / 上限 */
  function amountSemantic(fen, opts = {}) {
    if (fen === 0 && (opts.positiveOnly || !opts.allowZero)) return { ok: false, reason: 'zero' };
    if (opts.positiveOnly && fen < 0) return { ok: false, reason: 'not_positive' };
    if (Math.abs(fen) > AMOUNT_MAX_FEN) return { ok: false, reason: 'too_large' };
    return { ok: true, fen };
  }

  /** 金额字符串 → 分；opts.positiveOnly 必须 > 0，opts.allowZero 允许 0 */
  function parseAmountInput(raw, opts = {}) {
    const res = evalExpr(raw);
    if (!res.ok) return { ok: false, reason: res.reason };
    return amountSemantic(res.fen, opts);
  }

  /** 输入框右侧灰字容器（惰性创建，插在输入框之后） */
  function ensureExprHint(el) {
    if (!el || !el.parentNode) return null;
    let hint = el.parentNode.querySelector('.expr-hint');
    if (!hint) {
      hint = document.createElement('span');
      hint.className = 'expr-hint';
      hint.setAttribute('aria-hidden', 'true');
      el.parentNode.insertBefore(hint, el.nextSibling);
    }
    return hint;
  }

  function showExpr(el, text) {
    const hint = ensureExprHint(el);
    if (hint) hint.textContent = text ? `=${text}` : '';
  }

  function clearExpr(el) {
    if (!el) return;
    delete el.dataset.exprText;
    if (!el.parentNode) return;
    const hint = el.parentNode.querySelector('.expr-hint');
    if (hint) hint.textContent = '';
  }

  /**
   * 失焦与提交的唯一入口：求值 → 回填标准值（两位小数、无千分位）→ 灰字回显 → 语义判断。
   * 空值不标红（由调用方按 allowEmpty 决定），其余失败标红并返回原因。
   */
  function readAmountInput(el, opts = {}) {
    const cachedExpr = el && el.dataset.exprText ? el.dataset.exprText : '';
    const raw = cachedExpr || (el ? el.value : '');
    const res = evalExpr(raw);
    if (!res.ok) {
      if (el) {
        if (res.reason === 'empty') clearInvalid(el);
        else markInvalid(el, amountHint(res.reason));
        clearExpr(el);
      }
      return { ok: false, reason: res.reason };
    }
    const exprText = cachedExpr || res.expr || '';
    if (el) {
      const filled = fen2yuan(res.fen).replace(/,/g, '');
      if (el.value !== filled) el.value = filled;
      if (exprText) {
        el.dataset.exprText = exprText;
        showExpr(el, exprText);
      } else {
        clearExpr(el);
      }
    }
    const sem = amountSemantic(res.fen, opts);
    if (!sem.ok) {
      if (el) markInvalid(el, amountHint(sem.reason));
      return sem;
    }
    if (el) clearInvalid(el);
    return { ok: true, fen: res.fen, expr: exprText };
  }

  /** 绑定金额框：组合输入标记 + Enter 转 blur + 输入清错清灰字 + 失焦求值 */
  function bindAmountInput(el, opts = {}) {
    if (!el || el.dataset.amountBound === '1') return;
    el.dataset.amountBound = '1';
    el.setAttribute('autocomplete', 'off');
    el.setAttribute('autocapitalize', 'off');
    el.setAttribute('spellcheck', 'false');
    el.addEventListener('compositionstart', () => { el.dataset.composing = '1'; });
    el.addEventListener('compositionend', () => { delete el.dataset.composing; });
    el.addEventListener('input', () => { clearInvalid(el); clearExpr(el); });
    el.addEventListener('keydown', (ev) => {
      if (ev.key !== 'Enter' || el.dataset.composing === '1') return;
      ev.preventDefault();
      el.blur();
    });
    el.addEventListener('blur', () => {
      const res = readAmountInput(el, opts);
      if (!res.ok && res.reason !== 'empty') hintOnce(el, amountHint(res.reason));
    });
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

  function amountCell(fen, expr) {
    const cls = fen < 0 ? 'amount-neg' : (fen > 0 ? 'amount-pos' : '');
    const sign = fen > 0 ? '+' : '';
    const text = `${sign}${fen2yuan(fen)}`;
    const exprText = typeof expr === 'string' ? expr.trim() : '';
    if (!exprText) return `<span class="${cls}">${text}</span>`;
    const classes = [cls, 'expr-has-tip'].filter(Boolean).join(' ');
    return `<span class="${classes}" tabindex="0" data-expr="${esc(exprText)}">${text}</span>`;
  }

  // ---------- 明细表格组件（明细列表页 / 添加明细页共用） ----------

  const DETAIL_PAGE_SIZES = [10, 20, 50, 100, 200, 1000];

  /** 列定义：两页共用，新增列只改这里 */
  function detailColumns() {
    return [
      {
        label: '编号',
        cell: (r, view) => (view.isNew(r)
          ? `<td class="cell-new" title="本次新增">${r.trade_number}</td>`
          : `<td>${r.trade_number}</td>`),
      },
      {
        label: '日期',
        sort: 'date',
        cell: (r, view) => (view.isNew(r)
          ? `<td class="cell-new" title="本次新增">${esc(r.trade_date)}</td>`
          : `<td>${esc(r.trade_date)}</td>`),
      },
      {
        label: '说明',
        cell: (r) => `<td>${esc(r.detail_desc || '')}${Number(r.is_daily_expense) === 0 ? '<span class="detail-non-daily-pill">非日常</span>' : ''}</td>`,
      },
      { label: '金额', cls: 'num', cell: (r) => `<td class="num">${amountCell(r.detail_amount || 0, r.detail_expr)}</td>` },
      { label: '账目', cell: (r) => `<td>${esc(r.trade_name || '')}</td>` },
      { label: '渠道', cell: (r) => `<td>${esc(r.card_name || '')}</td>` },
      { label: '科目', cell: (r) => `<td>${esc(r.subject_name || '')}</td>` },
      { label: '项目', cell: (r) => `<td>${esc(r.project_name || '')}</td>` },
      {
        label: '操作',
        cell: () => '<td><button class="link" data-act="edit">编辑</button><button class="link danger" data-act="del">删除</button></td>',
      },
    ];
  }

  function detailEl(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text != null) node.textContent = text;
    return node;
  }

  function buildDetailPager(o) {
    const bar = detailEl('div', 'toolbar pager');
    bar.appendChild(detailEl('span', '', '每页'));
    const size = detailEl('select');
    size.setAttribute('data-role', 'pageSize');
    o.pageSizeOptions.forEach((n) => {
      const op = detailEl('option', '', String(n));
      op.value = String(n);
      size.appendChild(op);
    });
    const prev = detailEl('button', '', '上一页');
    prev.setAttribute('data-role', 'prev');
    const info = detailEl('span', '', '第 1 / 1 页');
    info.setAttribute('data-role', 'pageInfo');
    const next = detailEl('button', '', '下一页');
    next.setAttribute('data-role', 'next');
    const total = detailEl('span');
    total.setAttribute('data-role', 'totalInfo');
    // 弹簧占位：让翻页控件整体靠右
    const spacer = detailEl('span', 'spacer');
    [size, spacer, prev, info, next, total].forEach((n) => bar.appendChild(n));
    return { bar, size, prev, info, next, total };
  }

  function buildDetailTable(container, o) {
    const card = detailEl('div', 'card');
    if (o.title) card.appendChild(detailEl('h3', '', o.title));
    const pager = buildDetailPager(o);
    const wrap = detailEl('div', 'table-wrap');
    const table = detailEl('table', 'grid');
    const thead = detailEl('thead');
    const headRow = detailEl('tr');
    thead.appendChild(headRow);
    const tbody = detailEl('tbody');
    table.appendChild(thead);
    table.appendChild(tbody);
    wrap.appendChild(table);
    card.appendChild(wrap);
    const empty = detailEl('div', 'empty', o.emptyText);
    empty.style.display = 'none';
    card.appendChild(empty);
    // 分页栏固定在表格下方（空态时位于空态文案之后）
    card.appendChild(pager.bar);
    container.appendChild(card);
    return { card, pager, table, headRow, tbody, empty };
  }

  function detailPages(st) {
    return Math.max(1, Math.ceil((st.total || 0) / (st.pageSize || 1)));
  }

  function detailUrl(ctx) {
    const st = ctx.state;
    const params = new URLSearchParams();
    const extra = (typeof ctx.o.extraParams === 'function' ? ctx.o.extraParams() : ctx.o.extraParams) || {};
    Object.keys(extra).forEach((k) => {
      const v = extra[k];
      if (v !== '' && v != null) params.set(k, v);
    });
    params.set('page', st.page);
    params.set('page_size', st.pageSize);
    if (st.sort === 'date') params.set('sort', 'date');
    else if (st.sort === 'date_asc') params.set('sort', 'date_asc');
    return `/api/details?${params.toString()}`;
  }

  function detailIsNew(ctx, row) {
    return Boolean(ctx.o.highlightNew) && ctx.state.baseline !== null
      && Number(row.trade_number) > ctx.state.baseline;
  }

  /** 基线只降不升：仅在默认排序 + 第 1 页 + 请求成功时更新 */
  function detailUpdateBaseline(ctx) {
    const st = ctx.state;
    if (!ctx.o.highlightNew || st.sort !== 'number' || st.page !== 1) return;
    if (!st.rows.length) {
      if (st.baseline === null) st.baseline = 0;
      return;
    }
    const max = st.rows.reduce((m, r) => Math.max(m, Number(r.trade_number) || 0), 0);
    st.baseline = st.baseline === null ? max : Math.min(st.baseline, max);
  }

  function renderDetailHead(ctx) {
    ctx.el.headRow.innerHTML = ctx.columns.map((c) => {
      const cls = [c.cls || '', c.sort ? 'sortable' : ''].join(' ').trim();
      const attr = c.sort ? ` data-sort="${c.sort}"` : '';
      const arrow = (c.sort === 'date' && (ctx.state.sort === 'date' || ctx.state.sort === 'date_asc'))
        ? (ctx.state.sort === 'date_asc' ? ' ▲' : ' ▼')
        : '';
      return `<th${cls ? ` class="${cls}"` : ''}${attr}>${c.label}${arrow}</th>`;
    }).join('');
  }

  function renderDetailRows(ctx) {
    const rows = ctx.state.rows;
    hideExprTip();
    ctx.el.tbody.innerHTML = rows.map((r) => {
      const cells = ctx.columns.map((c) => c.cell(r, { isNew: (row) => detailIsNew(ctx, row) })).join('');
      return `<tr data-id="${esc(r.id)}">${cells}</tr>`;
    }).join('');
    ctx.el.table.style.display = rows.length ? '' : 'none';
    ctx.el.empty.style.display = rows.length ? 'none' : 'block';
  }

  // ---------- 明细金额表达式提示（单例浮层，明细列表页 / 添加明细页共用） ----------

  let exprTipEl = null;
  let exprTipAnchor = null;
  let exprTipPinned = false;
  let exprTipGlobalBound = false;
  let exprTipLastPointer = '';

  function exprTipTouchUi() {
    return !!(window.matchMedia && window.matchMedia('(hover: none)').matches);
  }

  function ensureExprTip() {
    if (exprTipEl && exprTipEl.parentNode) return exprTipEl;
    const tip = document.createElement('div');
    tip.id = 'faExprTip';
    tip.className = 'expr-tip';
    tip.setAttribute('role', 'tooltip');
    tip.hidden = true;
    document.body.appendChild(tip);
    exprTipEl = tip;
    return tip;
  }

  function positionExprTip(anchor) {
    const tip = ensureExprTip();
    const rect = anchor.getBoundingClientRect();
    const tipRect = tip.getBoundingClientRect();
    const margin = 8;
    let left = rect.right - tipRect.width;
    const maxLeft = window.innerWidth - tipRect.width - margin;
    if (left > maxLeft) left = maxLeft;
    if (left < margin) left = margin;
    let top = rect.bottom + 6;
    if (top + tipRect.height > window.innerHeight - margin) {
      top = rect.top - tipRect.height - 6;
    }
    if (top < margin) {
      top = Math.min(window.innerHeight - tipRect.height - margin, rect.bottom + 6);
    }
    if (top < margin) top = margin;
    tip.style.left = `${left}px`;
    tip.style.top = `${top}px`;
  }

  function showExprTip(anchor, pinned) {
    if (!anchor || !anchor.dataset) return;
    const expr = anchor.dataset.expr || '';
    if (!expr) return;
    const tip = ensureExprTip();
    exprTipAnchor = anchor;
    exprTipPinned = !!pinned;
    tip.textContent = expr;
    tip.hidden = false;
    positionExprTip(anchor);
  }

  function hideExprTip() {
    exprTipPinned = false;
    exprTipAnchor = null;
    if (exprTipEl) exprTipEl.hidden = true;
  }

  function exprTipAnchorFrom(target) {
    return target && target.closest ? target.closest('.expr-has-tip') : null;
  }

  function bindExprTipGlobal() {
    if (exprTipGlobalBound) return;
    exprTipGlobalBound = true;
    document.addEventListener('pointerdown', (ev) => {
      exprTipLastPointer = ev.pointerType || '';
    }, true);
    document.addEventListener('click', (ev) => {
      const anchor = exprTipAnchorFrom(ev.target);
      if (!anchor) { hideExprTip(); return; }
      const touch = exprTipLastPointer === 'touch' || exprTipTouchUi();
      if (!touch) return;
      if (exprTipPinned && exprTipAnchor === anchor && exprTipEl && !exprTipEl.hidden) {
        hideExprTip();
      } else {
        showExprTip(anchor, true);
      }
    });
    window.addEventListener('resize', hideExprTip);
    window.addEventListener('scroll', hideExprTip, true);
  }

  function bindExprTipEvents(table) {
    bindExprTipGlobal();
    table.addEventListener('mouseover', (ev) => {
      if (exprTipTouchUi()) return;
      const anchor = exprTipAnchorFrom(ev.target);
      if (!anchor || !table.contains(anchor)) return;
      showExprTip(anchor, false);
    });
    table.addEventListener('mouseout', (ev) => {
      if (exprTipTouchUi()) return;
      const anchor = exprTipAnchorFrom(ev.target);
      if (!anchor || !table.contains(anchor)) return;
      if (exprTipAnchor === anchor && !exprTipPinned && document.activeElement !== anchor) {
        hideExprTip();
      }
    });
    table.addEventListener('focusin', (ev) => {
      const anchor = exprTipAnchorFrom(ev.target);
      if (!anchor || !table.contains(anchor)) return;
      const pinned = exprTipPinned && exprTipAnchor === anchor;
      showExprTip(anchor, pinned);
    });
    table.addEventListener('focusout', (ev) => {
      const anchor = exprTipAnchorFrom(ev.target);
      if (!anchor || !table.contains(anchor)) return;
      if (!exprTipPinned) hideExprTip();
    });
    table.addEventListener('keydown', (ev) => {
      if (ev.key === 'Escape') hideExprTip();
    });
  }

  function renderDetailPager(ctx) {
    const pages = detailPages(ctx.state);
    ctx.el.pager.info.textContent = `第 ${ctx.state.page} / ${pages} 页`;
    ctx.el.pager.total.textContent = `共 ${ctx.state.total} 条`;
    ctx.el.pager.prev.disabled = ctx.state.page <= 1;
    ctx.el.pager.next.disabled = ctx.state.page >= pages;
    if (ctx.el.pager.size.value !== String(ctx.state.pageSize)) {
      ctx.el.pager.size.value = String(ctx.state.pageSize);
    }
  }

  /** 取数：分页、排序、条数均由后端决定，前端只渲染返回的这一页 */
  async function detailFetch(ctx, reentry) {
    const st = ctx.state;
    if (st.loading) return;
    st.loading = true;
    let retry = false;
    try {
      const data = await api(detailUrl(ctx));
      st.rows = data.list || [];
      st.total = data.total || 0;
      if (data.page) st.page = Number(data.page);
      if (data.page_size) st.pageSize = Number(data.page_size);
      detailUpdateBaseline(ctx);
      renderDetailHead(ctx);
      renderDetailRows(ctx);
      renderDetailPager(ctx);
      if (!reentry && st.page > detailPages(st)) {
        st.page = detailPages(st);
        retry = true;
      }
      if (typeof ctx.o.onLoaded === 'function') {
        ctx.o.onLoaded({
          total: st.total,
          page: st.page,
          pageSize: st.pageSize,
          sort: st.sort,
          totalAmount: data.total_amount || 0,
        });
      }
    } catch (err) {
      toast(err.message, true);
    } finally {
      st.loading = false;
    }
    if (retry) await detailFetch(ctx, true);
  }

  function detailReload(ctx, opts) {
    if (opts && opts.resetPage) ctx.state.page = 1;
    return detailFetch(ctx, false);
  }

  // ---------- 编辑弹窗与删除（两页共用） ----------

  let detailEditDlg = null;
  let detailEditHook = null;

  function detailEditOptions(rows, idKey, nameKey, emptyLabel) {
    const head = emptyLabel ? `<option value="">${esc(emptyLabel)}</option>` : '';
    return head + (rows || []).map((r) => `<option value="${r[idKey]}">${esc(r[nameKey])}</option>`).join('');
  }

  function ensureDetailEditDialog() {
    if (detailEditDlg) return detailEditDlg;
    const dlg = document.createElement('dialog');
    dlg.id = 'faEditDlg';
    dlg.innerHTML = `
      <form id="faEditForm" method="dialog">
        <div class="dlg-head">修改流水 <span id="faNumber" style="color: var(--muted); font-weight: 400"></span></div>
        <div class="dlg-body">
          <label for="fa-date">日期</label><input id="fa-date" placeholder="如 1-25 或 2026-01-25" autocomplete="off" autocapitalize="off" spellcheck="false" />
          <label for="fa-desc">说明</label><input id="fa-desc" placeholder="留空默认：吃饭" />
          <label for="fa-amount">金额(元)</label><div class="amount-field"><input id="fa-amount" placeholder="如 -25 或 -131.9-28.7" autocomplete="off" autocapitalize="off" spellcheck="false" /></div>
          <label for="fa-trade">账目</label><select id="fa-trade"></select>
          <label for="fa-subject">科目</label><select id="fa-subject"></select>
          <label for="fa-project">项目</label><select id="fa-project"></select>
          <label for="fa-daily">日常支出</label><input type="checkbox" id="fa-daily" checked />
          <label for="fa-card">渠道</label><select id="fa-card"></select>
          <label for="fa-remark">备注</label><input id="fa-remark" />
          <div class="hint">金额：支出为负、收入为正；项目留空即「日常生活」。</div>
        </div>
        <div class="dlg-foot">
          <button type="button" id="faCancel">取消</button>
          <button type="submit" class="primary" id="faSave">保存</button>
        </div>
      </form>`;
    document.body.appendChild(dlg);
    dlg.querySelector('#faCancel').addEventListener('click', () => dlg.close());
    dlg.querySelector('#faEditForm').addEventListener('submit', submitDetailEdit);
    bindDateInput(dlg.querySelector('#fa-date'));
    bindAmountInput(dlg.querySelector('#fa-amount'), {});
    detailEditDlg = dlg;
    return dlg;
  }

  function fillDetailEditForm(row, cfg) {
    const dlg = ensureDetailEditDialog();
    const pick = (id) => dlg.querySelector(id);
    dlg.dataset.id = row.id;
    pick('#faNumber').textContent = `（编号 ${row.trade_number}）`;
    pick('#fa-trade').innerHTML = detailEditOptions(cfg.trades, 'id', 'trade_name');
    pick('#fa-subject').innerHTML = detailEditOptions(cfg.subjects, 'id', 'subject_name', '（不选）');
    pick('#fa-card').innerHTML = detailEditOptions(cfg.cards, 'id', 'card_name');
    pick('#fa-project').innerHTML = detailEditOptions(cfg.projects, 'id', 'project_name', '日常生活');
    pick('#fa-date').value = row.trade_date || '';
    pick('#fa-desc').value = row.detail_desc || '';
    const expr = typeof row.detail_expr === 'string' ? row.detail_expr.trim() : '';
    pick('#fa-amount').value = expr || fen2yuan(row.detail_amount).replace(/,/g, '');
    clearExpr(pick('#fa-amount'));
    pick('#fa-trade').value = row.trade_id || '';
    pick('#fa-subject').value = row.subject_id || '';
    pick('#fa-card').value = row.card_id || '';
    pick('#fa-project').value = row.project_id || '';
    pick('#fa-daily').checked = row.is_daily_expense == null ? true : Number(row.is_daily_expense) === 1;
    pick('#fa-remark').value = row.detail_remark || '';
  }

  function openDetailEdit(row, cfg, afterSave) {
    fillDetailEditForm(row || {}, cfg || {});
    detailEditHook = afterSave || null;
    ensureDetailEditDialog().showModal();
  }

  async function submitDetailEdit(ev) {
    ev.preventDefault();
    const dlg = ensureDetailEditDialog();
    const get = (id) => dlg.querySelector(id).value;
    const dateInput = dlg.querySelector('#fa-date');
    const amountInput = dlg.querySelector('#fa-amount');
    const dateRes = readDateInput(dateInput, { allowEmpty: false });
    if (!dateRes.ok) {
      hintOnce(dateInput, '日期不能为空');
      dateInput.focus();
      return;
    }
    const amountRes = readAmountInput(amountInput, {});
    if (!amountRes.ok) {
      const msg = amountHint(amountRes.reason);
      markInvalid(amountInput, msg);
      hintOnce(amountInput, msg);
      amountInput.focus();
      return;
    }
    clearInvalid(amountInput);
    if (!get('#fa-trade') || !get('#fa-card')) { toast('请选择账目与渠道', true); return; }
    const body = {
      trade_date: dateRes.value,
      detail_desc: get('#fa-desc') || null,
      detail_amount: amountRes.fen,
      detail_expr: amountRes.expr || null,
      trade_id: get('#fa-trade'),
      subject_id: get('#fa-subject') || null,
      card_id: get('#fa-card'),
      project_id: get('#fa-project') || null,
      is_daily_expense: dlg.querySelector('#fa-daily').checked ? 1 : 0,
      detail_remark: get('#fa-remark') || null,
    };
    try {
      await api(`/api/details/${dlg.dataset.id}`, { method: 'PUT', body });
      toast('已保存');
      dlg.close();
      if (detailEditHook) await detailEditHook();
    } catch (err) {
      if (err.field === 'trade_date') markInvalid(dateInput, err.message);
      else if (err.field === 'detail_amount' || err.field === 'detail_expr') markInvalid(amountInput, err.message);
      toast(err.message, true);
    }
  }

  let detailDeleteDlg = null;
  let detailDeleteState = null;

  function ensureDetailDeleteDialog() {
    if (detailDeleteDlg) return detailDeleteDlg;
    const dlg = document.createElement('dialog');
    dlg.id = 'faDelDlg';
    dlg.className = 'detail-del-dlg';
    dlg.innerHTML = `
      <form id="faDelForm" method="dialog">
        <div class="dlg-head" id="faDelTitle">删除流水</div>
        <div class="dlg-body">
          <div class="full" id="faDelStepChoice">
            <div class="detail-del-target" id="faDelTarget"></div>
            <div class="detail-del-note">「仅本条」只删除当前这一条流水；「删除全部」按编号删除该编号下全部流水。删除后不可恢复。</div>
          </div>
          <div class="full" id="faDelStepConfirm" style="display: none">
            <div id="faDelConfirmText"></div>
            <div class="hint">点击「确认」后立即执行，删除后不可恢复。</div>
          </div>
        </div>
        <div class="dlg-foot" id="faDelStep1Foot">
          <button type="button" id="faDelSingle" data-mode="single">仅本条</button>
          <button type="button" class="danger" id="faDelAll" data-mode="trade_number">删除全部</button>
          <button type="button" id="faDelCancel">取消</button>
        </div>
        <div class="dlg-foot" id="faDelStep2Foot" style="display: none">
          <button type="button" id="faDelBack">返回</button>
          <button type="button" class="danger" id="faDelConfirm">确认</button>
        </div>
      </form>`;
    document.body.appendChild(dlg);
    dlg.querySelectorAll('#faDelStep1Foot button[data-mode]').forEach((btn) => {
      btn.addEventListener('click', () => chooseDetailDeleteMode(dlg, btn.dataset.mode));
    });
    dlg.querySelector('#faDelCancel').addEventListener('click', () => dlg.close());
    dlg.querySelector('#faDelBack').addEventListener('click', () => {
      if (detailDeleteState && detailDeleteState.busy) return;
      if (detailDeleteState) detailDeleteState.mode = null;
      showDetailDeleteStep(dlg, 1);
    });
    dlg.querySelector('#faDelConfirm').addEventListener('click', submitDetailDelete);
    dlg.addEventListener('cancel', (ev) => { if (detailDeleteState && detailDeleteState.busy) ev.preventDefault(); });
    dlg.addEventListener('close', () => { detailDeleteState = null; });
    detailDeleteDlg = dlg;
    return dlg;
  }

  function chooseDetailDeleteMode(dlg, mode) {
    if (!detailDeleteState || detailDeleteState.busy) return;
    if (mode !== 'single' && mode !== 'trade_number') return;
    detailDeleteState.mode = mode;
    showDetailDeleteStep(dlg, 2);
  }

  function showDetailDeleteStep(dlg, step) {
    const isConfirm = step === 2;
    if (isConfirm && detailDeleteState) {
      const row = detailDeleteState.row || {};
      const mode = detailDeleteState.mode === 'single' ? 'single' : 'trade_number';
      const num = row.trade_number != null ? row.trade_number : '-';
      const desc = row.detail_desc ? `「${row.detail_desc}」` : '当前流水';
      dlg.querySelector('#faDelConfirmText').textContent = mode === 'single'
        ? `确认仅删除当前这一条流水${desc}（编号 ${num}）？同编号其他流水将保留。`
        : `确认按编号 ${num} 删除全部流水？同编号下所有流水都会被删除。`;
      dlg.querySelector('#faDelTitle').textContent = '确认删除';
    } else {
      dlg.querySelector('#faDelTitle').textContent = '删除流水';
    }
    dlg.querySelector('#faDelStepChoice').style.display = isConfirm ? 'none' : '';
    dlg.querySelector('#faDelStepConfirm').style.display = isConfirm ? '' : 'none';
    dlg.querySelector('#faDelStep1Foot').style.display = isConfirm ? 'none' : '';
    dlg.querySelector('#faDelStep2Foot').style.display = isConfirm ? '' : 'none';
    if (!detailDeleteState || !detailDeleteState.busy) {
      dlg.querySelector(isConfirm ? '#faDelConfirm' : '#faDelSingle').focus();
    }
  }

  function openDetailDelete(row, after) {
    const dlg = ensureDetailDeleteDialog();
    detailDeleteState = { row, after, busy: false, mode: null };
    const num = row.trade_number != null ? row.trade_number : '-';
    const desc = row.detail_desc ? ` · ${row.detail_desc}` : '';
    dlg.querySelector('#faDelTarget').textContent = `当前流水：编号 ${num}${desc}`;
    dlg.querySelector('#faDelConfirm').disabled = false;
    dlg.querySelector('#faDelBack').disabled = false;
    dlg.showModal();
    showDetailDeleteStep(dlg, 1);
  }

  async function submitDetailDelete() {
    const dlg = ensureDetailDeleteDialog();
    const state = detailDeleteState;
    if (!state || state.busy || !state.mode) return;
    state.busy = true;
    const mode = state.mode;
    const confirmBtn = dlg.querySelector('#faDelConfirm');
    const backBtn = dlg.querySelector('#faDelBack');
    confirmBtn.disabled = true;
    backBtn.disabled = true;
    try {
      await api(`/api/details/${encodeURIComponent(state.row.id)}?mode=${encodeURIComponent(mode)}`, { method: 'DELETE' });
      toast(mode === 'single' ? '已删除当前流水' : '已按编号联动删除');
      dlg.close();
      if (state.after) await state.after();
    } catch (err) {
      toast(err.message, true);
      if (detailDeleteState === state) {
        state.busy = false;
        confirmBtn.disabled = false;
        backBtn.disabled = false;
      }
    }
  }

  // ---------- 事件与挂载 ----------

  async function onDetailTableClick(ctx, ev) {
    const th = ev.target.closest ? ev.target.closest('th[data-sort]') : null;
    if (th) {
      // 三态循环：默认(编号) → 日期降序 → 日期升序 → 取消回默认
      const cur = ctx.state.sort;
      let next;
      if (cur === 'number') next = th.dataset.sort;        // 默认 → 降序
      else if (cur === th.dataset.sort) next = 'date_asc';  // 降序 → 升序
      else next = 'number';                                 // 升序 → 取消
      ctx.state.sort = next;
      ctx.state.page = 1;
      await detailReload(ctx);
      return;
    }
    const btn = ev.target.closest ? ev.target.closest('button[data-act]') : null;
    if (!btn) return;
    const tr = btn.closest('tr');
    const row = ctx.state.rows.find((r) => String(r.id) === String(tr.dataset.id));
    if (!row) return;
    if (btn.dataset.act === 'edit') {
      openDetailEdit(row, ctx.o.config, () => detailReload(ctx));
      return;
    }
    openDetailDelete(row, () => detailReload(ctx));
  }

  function bindDetailEvents(ctx) {
    ctx.el.pager.size.addEventListener('change', () => {
      const val = Number(ctx.el.pager.size.value);
      const allowed = ctx.o.pageSizeOptions.indexOf(val) >= 0 ? val : ctx.o.pageSizeOptions[0];
      ctx.state.pageSize = allowed;
      ctx.state.page = 1;
      detailReload(ctx);
    });
    ctx.el.pager.prev.addEventListener('click', () => {
      if (ctx.state.page > 1) {
        ctx.state.page -= 1;
        detailReload(ctx);
      }
    });
    ctx.el.pager.next.addEventListener('click', () => {
      if (ctx.state.page < detailPages(ctx.state)) {
        ctx.state.page += 1;
        detailReload(ctx);
      }
    });
    ctx.el.table.addEventListener('click', (ev) => onDetailTableClick(ctx, ev));
    bindExprTipEvents(ctx.el.table);
  }

  function mountDetailTable(container, rawOpts) {
    const o = Object.assign({
      title: '',
      emptyText: '暂无流水，去「添加明细」记第一笔吧。',
      pageSize: 20,
      pageSizeOptions: DETAIL_PAGE_SIZES.slice(),
      extraParams: () => ({}),
      highlightNew: false,
      config: { trades: [], cards: [], subjects: [], projects: [] },
      onLoaded: null,
    }, rawOpts || {});
    if (o.pageSizeOptions.indexOf(o.pageSize) < 0) o.pageSize = o.pageSizeOptions[0];
    const el = buildDetailTable(container, o);
    const state = {
      page: 1,
      pageSize: o.pageSize,
      sort: 'number',
      total: 0,
      rows: [],
      baseline: null,
      loading: false,
    };
    el.pager.size.value = String(state.pageSize);
    const ctx = { container, o, state, el, columns: detailColumns() };
    bindDetailEvents(ctx);
    renderDetailHead(ctx);
    renderDetailPager(ctx);
    detailFetch(ctx, false);
    return {
      reload: (opts) => detailReload(ctx, opts),
      getState: () => Object.assign({}, state),
    };
  }

  // ---------- 账单标记统一引擎（账单管理与总览页渠道汇总共用） ----------
  // 锚点固定为真实当前月（不随任何页面切换变化）；bill_year 数据由调用方传入；
  // 标记规则（2026-12-14 用户裁定）：
  //   绿框 = 本月已过账单日但账单仍未登记的渠道；无候选 → 未来第一个要出账的渠道
  //   红框 = 本月已过还款日但账单仍未标记已还的渠道；无候选 → 未来第一个要还款的渠道
  //   候选期可多渠道（对应账单管理的待登记/待还款多格），兜底期唯一（对应预告单格）
  const billState = (() => {
    const CREDIT = ['信用卡', '贷款'];
    const daysInMonth = (y, m) => new Date(y, m, 0).getDate();
    const parseDay = (v, y, m) => {
      const n = parseInt(String(v || '').replace('日', ''), 10);
      if (!n || n < 1 || n > 31) return null;
      return Math.min(n, daysInMonth(y, m));
    };
    const key = (d) => d.y * 10000 + d.m * 100 + d.d;
    function marks(cards, bills, summaryRows) {
      const t = new Date();
      const y0 = t.getFullYear();
      const m0 = t.getMonth() + 1;
      const d0 = t.getDate();
      const unpaidById = new Map((summaryRows || []).map((r) => [r.card_id, r.current_month_unpaid || 0]));
      // 红绿框统一基于后端时间轴推导（接口字段）：绿框=最近账单日最早渠道，红框=最近还款日最早渠道
      const rows = (summaryRows || []).filter((r) => r.next_bill_date || r.next_repay_date);
      const billRow = rows.sort((a, b) => (a.next_bill_date || '9999-99-99') < (b.next_bill_date || '9999-99-99') ? -1 : 1)[0];
      const repayRow = rows.sort((a, b) => (a.next_repay_date || '9999-99-99') < (b.next_repay_date || '9999-99-99') ? -1 : 1)[0];
      const green = billRow ? [billRow.card_id] : [];
      const red = repayRow ? [repayRow.card_id] : [];
      // 行内还款日标签（展示用，非推导）：本月未还 <0 的渠道显示还款日
      const repayDates = new Map();
      const tagIds = new Set();
      for (const card of cards) {
        if (!CREDIT.includes(card.card_type) || card.is_card_active === 0) continue;
        const rd = parseDay(card.card_repayment_day, y0, m0);
        if (rd !== null) repayDates.set(card.id, { m: m0, d: rd });
        const unpaid = unpaidById.get(card.id) || 0;
        if (rd !== null && unpaid < 0) tagIds.add(card.id);
      }
      return { greenIds: green, redIds: red, repayDates, tagIds: [...tagIds] };
    }
    return { marks };
  })();

  return {
    header, api, toast, fen2yuan, yuan2fen, esc, today, currentMonth, options, amountCell,
    billState,
    markInvalid, clearInvalid,
    date: {
      parse: parseDateInput, format: formatDateInput, bind: bindDateInput, read: readDateInput, hint: DATE_HINT,
    },
    amount: {
      parse: parseAmountInput,
      evalExpr,
      read: readAmountInput,
      bind: bindAmountInput,
      showExpr,
      clearExpr,
      hint: amountHint,
      MAX_FEN: AMOUNT_MAX_FEN,
    },
    detailTable: { mount: mountDetailTable },
  };
})();
