// Store Day Tracker: UI layer. All data rules, analytics and file formats run in Rust (WebAssembly).
import init, { Tracker } from './pkg/day_tracker_core.js';

const APP_VERSION = '1.0.0';
const STORAGE_KEY = 'store_day_tracker_v2';
// Data from the original single-file HTML app, migrated automatically on first launch.
const LEGACY_STATE_KEY = 'daily_txn_trend_staffing_planner_v1';
const LEGACY_TODO_KEY = 'daily_txn_trend_todos_v1';
const WEEKDAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
const SHORT = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const MON_TO_SUN = [1, 2, 3, 4, 5, 6, 0];

/** @type {Tracker} */
let t;
let A = null; // latest analytics
const ui = {
  tab: 'today',
  status: 'Normal',
  weekdayFocus: 'ALL',
  logQuery: '',
  logStatus: 'ALL',
  newestFirst: true,
  todoFilter: 'ALL',
  todoSort: 'SMART',
  editingTodoId: null,
  editingEventId: null,
  eventMode: 'weekly',
  eventDays: new Set([5]),
  installPrompt: null,
};

// ------------------------------------------------------------------ helpers
const $ = (id) => document.getElementById(id);
const esc = (s) =>
  String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
const pad = (n) => String(n).padStart(2, '0');
const isoOf = (d) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const todayIso = () => isoOf(new Date());
function parseIso(iso) {
  const [y, m, d] = String(iso).split('-').map(Number);
  return new Date(y, m - 1, d);
}
const shiftIso = (iso, n) => {
  const d = parseIso(iso);
  d.setDate(d.getDate() + n);
  return isoOf(d);
};
const isValidIso = (iso) => /^\d{4}-\d{2}-\d{2}$/.test(iso) && isoOf(parseIso(iso)) === iso;
const weekdayOf = (iso) => WEEKDAYS[parseIso(iso).getDay()];
const fmtDate = (iso) => parseIso(iso).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
const fmtNum = (n, d = 0) => (n == null ? '—' : Number(n).toLocaleString(undefined, { maximumFractionDigits: d, minimumFractionDigits: d }));
const J = (s) => JSON.parse(s);
const newId = (prefix) =>
  `${prefix}_${globalThis.crypto?.randomUUID ? crypto.randomUUID() : Date.now().toString(36) + Math.random().toString(36).slice(2, 10)}`;

function signed(delta, pct) {
  if (delta == null) return '—';
  const s = delta > 0 ? '+' : '';
  const d = Math.abs(delta % 1) < 0.05 ? Math.round(delta) : delta.toFixed(1);
  const p = pct == null ? '' : ` (${pct > 0 ? '+' : ''}${pct.toFixed(1)}%)`;
  return `${s}${d}${p}`;
}
const tone = (n) => (n > 0 ? 'up' : n < 0 ? 'down' : '');

function tick() {
  t.set_clock(todayIso(), new Date().toISOString());
}

function persist() {
  try {
    localStorage.setItem(STORAGE_KEY, t.save());
    return true;
  } catch (e) {
    toast('Could not save on this phone (storage full or blocked). Share a backup now!', 'danger');
    return false;
  }
}

/** Run a data change: stamp the clock, apply, save, redraw. Errors from Rust show as a toast. */
function mutate(fn) {
  tick();
  let result;
  try {
    result = fn();
  } catch (e) {
    toast(e?.message || String(e), 'warning');
    return undefined;
  }
  persist();
  renderAll();
  return result;
}

let toastTimer;
function toast(msg, variant = 'info', action) {
  const el = $('toast');
  el.className = `toast ${variant}`;
  el.innerHTML = `<span>${esc(msg)}</span>${action ? `<button type="button">${esc(action.label)}</button>` : ''}`;
  if (action) {
    el.querySelector('button').onclick = () => {
      el.classList.add('hidden');
      action.fn();
    };
  }
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.add('hidden'), action ? 6500 : 3500);
}

/**
 * In-app confirmation sheet. Replaces window.confirm(), which some in-app browsers and
 * embedded web views silently block (it then returns false and the action never happens).
 */
function ask(message, { ok = 'Continue', danger = false } = {}) {
  return new Promise((resolve) => {
    const sheet = $('confirm-sheet');
    $('confirm-msg').textContent = message;
    const okBtn = $('confirm-ok');
    okBtn.textContent = ok;
    okBtn.className = `btn grow ${danger ? 'danger-solid' : 'primary'}`;
    sheet.classList.remove('hidden');
    const done = (val) => {
      sheet.classList.add('hidden');
      okBtn.onclick = $('confirm-cancel').onclick = sheet.onclick = null;
      document.removeEventListener('keydown', onKey);
      resolve(val);
    };
    const onKey = (e) => e.key === 'Escape' && done(false);
    document.addEventListener('keydown', onKey);
    okBtn.onclick = () => done(true);
    $('confirm-cancel').onclick = () => done(false);
    sheet.onclick = (e) => e.target === sheet && done(false);
    okBtn.focus();
  });
}

function download(name, text, type) {
  const url = URL.createObjectURL(new Blob([text], { type }));
  const a = Object.assign(document.createElement('a'), { href: url, download: name });
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 2000);
}

function backupName(ext) {
  const p = J(t.profile());
  const store = (p.storeNumber || p.storeName || 'store').replace(/[^a-z0-9]+/gi, '-').replace(/^-|-$/g, '').toLowerCase();
  return `day-tracker-${store || 'store'}-${todayIso()}.${ext}`;
}

const statusBadge = (s) =>
  s === 'Normal' ? '<span class="badge green">Normal</span>' : `<span class="badge amber">${esc(s)}</span>`;
const tierBadge = (tier) => {
  const cls = { 'A-Team Priority': 'green', 'Balanced Coverage': 'sky', 'Lean / Training Window': '', 'Not Enough Data': '' }[tier] ?? '';
  return `<span class="badge ${cls}">${esc(tier)}</span>`;
};
const eventsHtml = (evs) =>
  evs.length
    ? evs.map((e) => `<div class="evt">• <b>${esc(e.title)}</b>${e.vendor ? ` (${esc(e.vendor)})` : ''}</div>`).join('')
    : '';

// ------------------------------------------------------------------ rendering
function renderAll() {
  A = J(t.analytics());
  renderHeader();
  renderToday();
  renderTrends();
  renderLog();
  renderTasks();
  renderMore();
}

function renderHeader() {
  const p = J(t.profile());
  const name = [p.storeName, p.storeNumber && `#${p.storeNumber}`].filter(Boolean).join(' ');
  $('store-title').textContent = name || 'Store Day Tracker';
  $('store-sub').textContent = p.managerName ? `${p.managerName} · daily transactions` : 'Daily transactions & staffing';
  const sample = t.is_sample();
  $('mode-badge').className = `pill ${sample ? 'sample' : 'live'}`;
  $('mode-badge').textContent = sample ? 'Demo data' : 'Live log';
  $('sample-banner').classList.toggle('hidden', !sample);
}

// ---------- Today
function renderEntryDate() {
  const d = $('entry-date').value;
  if (!isValidIso(d)) {
    $('entry-weekday').textContent = 'Pick a date';
    $('entry-existing').textContent = '';
    $('entry-events').innerHTML = '';
    return;
  }
  const rel = d === todayIso() ? ' · today' : d === shiftIso(todayIso(), -1) ? ' · yesterday' : d > todayIso() ? ' · future' : '';
  $('entry-weekday').textContent = weekdayOf(d) + rel;
  const existing = J(t.get_entry(d));
  $('entry-existing').textContent = existing ? `Already logged: ${fmtNum(existing.count)}. Saving updates it.` : '';
  $('btn-save-entry').textContent = existing ? 'Update count' : 'Save count';
  const evs = J(t.events_for(d));
  $('entry-events').innerHTML = evs.length
    ? `<div class="events-box">${evs
        .map(
          (e) =>
            `<div class="evt"><b>${esc(e.title)}</b>${e.vendor ? ` · ${esc(e.vendor)}` : ''}${e.notes ? ` <span class="muted">· ${esc(e.notes)}</span>` : ''}</div>`
        )
        .join('')}</div>`
    : '';
}

/** Date changed by the user: load the existing entry for that day (or clear the form). */
function loadEntryIntoForm() {
  const d = $('entry-date').value;
  const existing = isValidIso(d) ? J(t.get_entry(d)) : null;
  $('entry-count').value = existing ? String(existing.count) : '';
  $('entry-note').value = existing ? existing.note : '';
  setStatus(existing ? existing.status : 'Normal');
  renderEntryDate();
}

function setStatus(s) {
  ui.status = s;
  document.querySelectorAll('#status-seg .seg-btn').forEach((b) => {
    const on = b.dataset.status === s;
    b.classList.toggle('on', on);
    b.setAttribute('aria-checked', String(on));
  });
}

function renderToday() {
  renderEntryDate();

  // Missing closeouts nudge
  const miss = A.missingDates;
  $('missing-card').innerHTML = miss.length
    ? `<div class="card missing">
        <div class="card-head"><h2>${miss.length} day${miss.length === 1 ? '' : 's'} not logged</h2></div>
        <p class="muted small">Tap a day to enter its count.</p>
        <div class="missing-dates">${miss
          .slice(0, 12)
          .map((d) => `<button type="button" class="chip" data-fill-date="${d}">${SHORT[parseIso(d).getDay()]} ${esc(fmtDate(d))}</button>`)
          .join('')}${miss.length > 12 ? `<span class="muted small">+${miss.length - 12} more</span>` : ''}</div>
      </div>`
    : '';

  // Quick stats
  const lc = A.latestClean;
  let lcSub = 'Save a Normal day to compare.';
  if (lc && A.sameWeekdayPrev) {
    const diff = lc.count - A.sameWeekdayPrev.count;
    const pct = A.sameWeekdayPrev.count ? (diff / A.sameWeekdayPrev.count) * 100 : null;
    lcSub = `vs last ${lc.weekday.slice(0, 3)}: <b class="${tone(diff)}">${signed(diff, pct)}</b>`;
  } else if (lc) {
    lcSub = `First clean ${lc.weekday} logged.`;
  }
  $('quick-stats').innerHTML = `
    <div class="stat">
      <span class="stat-k k-sky">Latest normal day</span>
      <span class="stat-v">${lc ? fmtNum(lc.count) : '—'}</span>
      <span class="stat-s">${lc ? `${esc(lc.weekday)} ${esc(fmtDate(lc.date))}` : ''}</span>
      <span class="stat-s">${lcSub}</span>
    </div>
    <div class="stat">
      <span class="stat-k k-green">7-day clean avg</span>
      <span class="stat-v">${fmtNum(A.rolling7, 1)}</span>
      <span class="stat-s">${trendBadge()}</span>
      <span class="stat-s">${A.wowDelta != null ? `vs prior 7: <b class="${tone(A.wowDelta)}">${signed(A.wowDelta, A.wowPct)}</b>` : 'Trend needs 14 normal days.'}</span>
    </div>`;

  // Outlook
  const maxF = Math.max(1, ...A.outlook.map((o) => o.forecast || 0));
  $('outlook-list').innerHTML = A.outlook
    .map((o) => {
      const fc = o.forecast != null ? fmtNum(o.forecast) : '—';
      const range = o.basis ? `range ${o.low}–${o.high} · ${o.basis} wk${o.basis === 1 ? '' : 's'}` : 'no history yet';
      const barCls = o.tier === 'A-Team Priority' ? 'a' : o.tier === 'Lean / Training Window' ? 'lean' : '';
      return `<div class="item ${o.tier === 'A-Team Priority' ? 'tier-a' : ''} ${o.isToday ? 'today' : ''}">
        <div class="item-main">
          <div class="item-top">
            <span class="item-title">${o.isToday ? 'Today' : esc(o.weekday)} <span class="muted small">${esc(fmtDate(o.date))}</span></span>
            <span class="item-count">${fc}</span>
          </div>
          <div class="item-top"><span>${tierBadge(o.tier)}</span><span class="item-sub num">${o.logged != null ? `logged ${fmtNum(o.logged)}` : esc(range)}</span></div>
          <div class="bar ${barCls}"><i style="width:${o.forecast ? Math.round((o.forecast / maxF) * 100) : 0}%"></i></div>
          ${eventsHtml(o.events)}
        </div>
      </div>`;
    })
    .join('');

  // Due tasks
  const tv = J(t.todos_view('ACTIVE', 'SMART'));
  const due = tv.items.filter((x) => x.dueState === 'overdue' || x.dueState === 'today').slice(0, 4);
  $('due-card').classList.toggle('hidden', due.length === 0);
  $('due-list').innerHTML = due.map(todoItemHtml).join('');
}

function trendBadge() {
  const map = {
    climbing: ['green', '▲ Climbing'],
    dipping: ['rose', '▼ Dipping'],
    steady: ['sky', '■ Steady'],
    'needs-data': ['', 'Needs more data'],
  };
  const [cls, label] = map[A.trend] || map['needs-data'];
  return `<span class="badge ${cls}">${label}</span>`;
}

// ---------- Trends
function renderTrends() {
  const fc = A.flagCounts;
  const flagParts = [
    fc.flagged && `${fc.flagged} incomplete`,
    fc.weather && `${fc.weather} weather/event`,
    fc.holiday && `${fc.holiday} holiday/payday`,
  ].filter(Boolean);
  const lc = A.latestClean;
  let wdLine = '';
  if (lc && A.sameWeekdayAvg != null) {
    const d = lc.count - A.sameWeekdayAvg;
    wdLine = `vs ${A.sameWeekdaySamples} prior ${lc.weekday.slice(0, 3)} avg: <b class="${tone(d)}">${signed(d, A.sameWeekdayAvg ? (d / A.sameWeekdayAvg) * 100 : null)}</b>`;
  }
  $('summary-cards').innerHTML = `
    <div class="stat"><span class="stat-k k-sky">Latest normal</span><span class="stat-v">${lc ? fmtNum(lc.count) : '—'}</span>
      <span class="stat-s">${lc ? esc(`${lc.weekday} ${fmtDate(lc.date)}`) : 'No normal entry'}</span><span class="stat-s">${wdLine}</span></div>
    <div class="stat"><span class="stat-k k-green">7-day clean avg</span><span class="stat-v">${fmtNum(A.rolling7, 1)}</span>
      <span class="stat-s">${trendBadge()}</span><span class="stat-s">${A.prior7 != null ? `prior 7: ${fmtNum(A.prior7, 1)}` : 'Needs 14 normal days'}</span></div>
    <div class="stat"><span class="stat-k k-indigo">Clean volume</span><span class="stat-v">${fmtNum(A.cleanTotal)}</span>
      <span class="stat-s">${A.cleanDays} normal day${A.cleanDays === 1 ? '' : 's'}</span>
      <span class="stat-s">${A.minClean ? `Low ${A.minClean.count} · High <b class="up">${A.maxClean.count}</b>` : ''}</span></div>
    <div class="stat"><span class="stat-k k-amber">Excluded days</span><span class="stat-v" style="color:var(--amber)">${A.flaggedDays}</span>
      <span class="stat-s">${A.totalLogged} total logged</span><span class="stat-s">${flagParts.join(' · ') || 'None flagged'}</span></div>`;

  renderChart();

  // Weekday staffing
  const maxAvg = Math.max(1, ...A.weekdays.map((w) => w.avg || 0));
  $('weekday-list').innerHTML = A.weekdays
    .map((w) => {
      const barCls = w.tier === 'A-Team Priority' ? 'a' : w.tier === 'Lean / Training Window' ? 'lean' : '';
      const delta =
        w.recentDelta != null ? `<span class="${tone(w.recentDelta)}">${signed(w.recentDelta)} vs earlier ${w.short}s</span>` : 'need 2+ days for trend';
      return `<div class="item ${w.tier === 'A-Team Priority' ? 'tier-a' : ''}">
        <div class="item-main">
          <div class="item-top"><span class="item-title">${w.rank ? `#${w.rank} ` : ''}${esc(w.name)}</span><span class="item-count">${fmtNum(w.avg, 1)}</span></div>
          <div class="item-top"><span>${tierBadge(w.tier)}</span><span class="item-sub num">${w.samples} day${w.samples === 1 ? '' : 's'} · ${delta}</span></div>
          <div class="bar ${barCls}"><i style="width:${w.avg ? Math.round((w.avg / maxAvg) * 100) : 0}%"></i></div>
          ${eventsHtml(w.events)}
        </div>
      </div>`;
    })
    .join('');

  // Outliers
  $('outlier-card').classList.toggle('hidden', A.outliers.length === 0);
  $('outlier-list').innerHTML = A.outliers
    .map(
      (o) => `<div class="item"><div class="item-main">
        <div class="item-top"><span class="item-title">${esc(o.weekday)} ${esc(fmtDate(o.date))}</span><span class="item-count">${fmtNum(o.count)}</span></div>
        <div class="item-top"><span class="item-sub">usual ≈ ${fmtNum(o.expected)}</span><b class="${tone(o.pct)} small">${o.pct > 0 ? '+' : ''}${o.pct.toFixed(0)}%</b></div>
        <div class="item-actions"><button type="button" class="btn sm" data-edit-date="${o.date}">Review / flag</button></div>
      </div></div>`
    )
    .join('');
}

function renderChart() {
  const pts = A.chart;
  const box = $('chart');
  if (!pts.length) {
    box.innerHTML = '<div class="empty" style="margin:12px">No entries yet. Save your first count on the Today tab.</div>';
    return;
  }
  const focus = ui.weekdayFocus === 'ALL' ? null : Number(ui.weekdayFocus);
  const scaleSrc = focus == null ? pts : pts.filter((p) => p.weekday === focus);
  const maxY = Math.max(10, ...(scaleSrc.length ? scaleSrc : pts).map((p) => Math.max(p.count, p.rolling7 || 0)));
  const yMax = Math.ceil((maxY * 1.12) / 10) * 10;
  const H = 260, padL = 40, padR = 14, padT = 14, padB = 30;
  const W = Math.max(box.clientWidth || 320, pts.length * 16 + padL + padR);
  const plotW = W - padL - padR, plotH = H - padT - padB;
  const x = (i) => (pts.length === 1 ? padL + plotW / 2 : padL + (i / (pts.length - 1)) * plotW);
  const y = (v) => padT + plotH - (v / yMax) * plotH;

  let grid = '';
  for (let k = 0; k <= 4; k++) {
    const v = Math.round((yMax / 4) * k);
    grid += `<line x1="${padL}" x2="${W - padR}" y1="${y(v)}" y2="${y(v)}" stroke="#1e293b" stroke-dasharray="3 4"/>
      <text x="${padL - 6}" y="${y(v) + 4}" text-anchor="end" fill="#94a3b8" font-size="10.5">${v}</text>`;
  }
  const step = Math.max(1, Math.ceil(pts.length / Math.max(4, Math.floor(W / 64))));
  let labels = '';
  const last = pts.length - 1;
  pts.forEach((p, i) => {
    // Always label the newest day; drop the regular label right before it if they'd overlap.
    if ((i % step === 0 && (i === last || last - i >= step / 2 + 1)) || i === last)
      labels += `<text x="${x(i)}" y="${H - 10}" text-anchor="middle" fill="#94a3b8" font-size="10.5">${p.date.slice(5).replace('-', '/')}</text>`;
  });
  const line = pts.map((p, i) => `${i ? 'L' : 'M'}${x(i).toFixed(1)} ${y(p.count).toFixed(1)}`).join(' ');
  let roll = '';
  if (focus == null) {
    let started = false;
    const d = pts
      .map((p, i) => {
        if (p.rolling7 == null) return '';
        const cmd = started ? 'L' : 'M';
        started = true;
        return `${cmd}${x(i).toFixed(1)} ${y(p.rolling7).toFixed(1)}`;
      })
      .join(' ');
    roll = `<path d="${d}" fill="none" stroke="#34d399" stroke-width="2.5" stroke-linejoin="round" stroke-linecap="round"/>`;
  }
  const dots = pts
    .map((p, i) => {
      const on = focus == null || p.weekday === focus;
      const fill = p.status === 'Normal' ? '#38bdf8' : '#fbbf24';
      return `<circle cx="${x(i).toFixed(1)}" cy="${y(p.count).toFixed(1)}" r="${on ? (focus != null ? 5.5 : 3.8) : 2.2}" fill="${fill}" stroke="#020617" stroke-width="1.5" opacity="${on ? 1 : 0.2}"/>
        <circle cx="${x(i).toFixed(1)}" cy="${y(p.count).toFixed(1)}" r="12" fill="transparent" data-i="${i}" style="cursor:pointer"/>`;
    })
    .join('');
  box.innerHTML = `<svg width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" role="img" aria-label="Daily transactions chart">
    ${grid}<line x1="${padL}" x2="${W - padR}" y1="${padT + plotH}" y2="${padT + plotH}" stroke="#334155"/>
    <path d="${line}" fill="none" stroke="#38bdf8" stroke-width="1.8" opacity="${focus == null ? 0.7 : 0.25}" stroke-linejoin="round"/>
    ${roll}${dots}${labels}</svg>`;
  box.scrollLeft = box.scrollWidth; // newest days first in view
}

function showTooltip(i, evt) {
  const p = A.chart[i];
  if (!p) return;
  const tip = $('tooltip');
  const evs = J(t.events_for(p.date));
  tip.innerHTML = `<div><b>${esc(p.weekdayName)} ${esc(fmtDate(p.date))}</b></div>
    <div style="color:var(--sky);font-weight:800;font-size:15px">${fmtNum(p.count)} transactions</div>
    <div style="color:var(--green)">7-day clean avg: <b>${fmtNum(p.rolling7, 1)}</b></div>
    <div style="margin-top:3px">${statusBadge(p.status)}</div>
    ${p.note ? `<div class="muted" style="margin-top:4px">${esc(p.note)}</div>` : ''}
    ${evs.length ? `<div style="margin-top:4px">${eventsHtml(evs)}</div>` : ''}`;
  tip.classList.remove('hidden');
  const r = tip.getBoundingClientRect();
  tip.style.left = `${Math.max(8, Math.min(window.innerWidth - r.width - 8, evt.clientX - r.width / 2))}px`;
  tip.style.top = `${Math.max(8, evt.clientY - r.height - 14)}px`;
}

// ---------- Log
function renderLog() {
  const rows = J(t.log_rows(ui.logQuery, ui.logStatus, ui.newestFirst));
  $('btn-sort').textContent = ui.newestFirst ? 'Newest first' : 'Oldest first';
  $('log-count').textContent = `${rows.length} of ${A.totalLogged} day${A.totalLogged === 1 ? '' : 's'}`;
  if (!rows.length) {
    $('log-list').innerHTML = '<div class="empty">No matching days. Change the search or filter, or add a count on the Today tab.</div>';
    return;
  }
  // Render in chunks for long histories so scrolling stays smooth on older phones.
  const LIMIT = 200;
  const html = rows
    .slice(0, LIMIT)
    .map(
      (r) => `<div class="item"><div class="item-main">
        <div class="item-top"><span class="item-title">${esc(r.weekday)} <span class="muted small num">${esc(r.date)}</span></span><span class="item-count">${fmtNum(r.count)}</span></div>
        <div>${statusBadge(r.status)}</div>
        ${eventsHtml(r.events)}
        ${r.note ? `<div class="item-note">${esc(r.note)}</div>` : ''}
        <div class="item-actions">
          <button type="button" class="btn sm" data-edit-date="${r.date}">Edit</button>
          <button type="button" class="btn sm danger" data-del-date="${r.date}">Delete</button>
        </div>
      </div></div>`
    )
    .join('');
  $('log-list').innerHTML =
    html + (rows.length > LIMIT ? `<div class="empty">Showing ${LIMIT} of ${rows.length}. Search to narrow down.</div>` : '');
}

// ---------- Tasks
function todoItemHtml(x) {
  const dueBadge = {
    overdue: `<span class="badge rose">Overdue · ${esc(fmtDate(x.dueDate))}</span>`,
    today: '<span class="badge amber">Due today</span>',
    upcoming: x.dueDate ? `<span class="badge">Due ${esc(fmtDate(x.dueDate))}</span>` : '',
    done: x.dueDate ? `<span class="badge">${esc(fmtDate(x.dueDate))}</span>` : '',
    none: '',
  }[x.dueState];
  const pr = x.priority === 'High' ? '<span class="badge rose">High</span>' : x.priority === 'Low' ? '<span class="badge">Low</span>' : '';
  return `<div class="item ${x.completed ? 'done' : ''}">
    <button type="button" class="check ${x.completed ? 'on' : ''}" data-toggle-todo="${esc(x.id)}" aria-label="${x.completed ? 'Mark not done' : 'Mark done'}"></button>
    <div class="item-main">
      <span class="item-title">${esc(x.title)}</span>
      <div class="badges" style="justify-content:flex-start">${dueBadge}${pr}<span class="badge indigo">${esc(x.tag)}</span></div>
      <div class="item-actions">
        <button type="button" class="btn sm" data-edit-todo="${esc(x.id)}">Edit</button>
        <button type="button" class="btn sm danger" data-del-todo="${esc(x.id)}">Delete</button>
      </div>
    </div>
  </div>`;
}

function renderTasks() {
  const v = J(t.todos_view(ui.todoFilter, ui.todoSort));
  $('todo-badges').innerHTML = `<span class="badge green">${v.active} active</span>${v.dueNow ? `<span class="badge rose">${v.dueNow} due</span>` : ''}`;
  const tb = $('tab-badge-tasks');
  tb.textContent = String(v.dueNow);
  tb.classList.toggle('hidden', !v.dueNow);
  document.querySelectorAll('#todo-filter .seg-btn').forEach((b) => b.classList.toggle('on', b.dataset.filter === ui.todoFilter));
  $('todo-list').innerHTML = v.items.length
    ? v.items.map(todoItemHtml).join('')
    : `<div class="empty">${ui.todoFilter === 'COMPLETED' ? 'Nothing completed yet.' : 'No tasks. Add vendor follow-ups, schedule changes, or checks above.'}</div>`;
}

function resetTodoForm() {
  ui.editingTodoId = null;
  $('todo-title').value = '';
  $('todo-due').value = '';
  $('todo-priority').value = 'Normal';
  $('todo-tag').value = 'General';
  $('todo-form-title').textContent = 'Add task';
  $('btn-todo-submit').textContent = 'Add task';
  $('btn-todo-cancel').classList.add('hidden');
}

// ---------- More
function renderMore() {
  const p = J(t.profile());
  // Don't clobber fields while the user is typing in them.
  if (!$('profile-form').contains(document.activeElement)) {
    $('pf-store-name').value = p.storeName;
    $('pf-store-number').value = p.storeNumber;
    $('pf-manager').value = p.managerName;
    $('pf-region').value = p.region;
  }
  const events = J(t.events_list());
  $('event-list').innerHTML = events.length
    ? events
        .map((e) => {
          const when =
            e.mode === 'oneoff'
              ? `One date: ${esc(fmtDate(e.specificDate))}`
              : `Every ${MON_TO_SUN.filter((d) => e.weekdays.includes(d)).map((d) => SHORT[d]).join(', ')}${e.startDate ? ` from ${esc(fmtDate(e.startDate))}` : ''}`;
          return `<div class="item" style="${e.active ? '' : 'opacity:.55'}"><div class="item-main">
            <div class="item-top"><span class="item-title">${esc(e.title)}</span>${e.active ? '<span class="badge green">On</span>' : '<span class="badge">Paused</span>'}</div>
            ${e.vendor ? `<div class="evt">Vendor: <b>${esc(e.vendor)}</b></div>` : ''}
            <div class="item-sub">${when}</div>
            ${e.notes ? `<div class="item-note">${esc(e.notes)}</div>` : ''}
            <div class="item-actions">
              <button type="button" class="btn sm" data-toggle-event="${esc(e.id)}">${e.active ? 'Pause' : 'Resume'}</button>
              <button type="button" class="btn sm" data-edit-event="${esc(e.id)}">Edit</button>
              <button type="button" class="btn sm danger" data-del-event="${esc(e.id)}">Delete</button>
            </div>
          </div></div>`;
        })
        .join('')
    : '<div class="empty">No events yet. Add a weekly delivery or a one-off reminder.</div>';
  $('about-line').textContent = `Version ${APP_VERSION} · ${A.totalLogged} days logged · device ${p.deviceId.slice(-6)}`;
}

function renderEventDays() {
  $('ev-weekdays').innerHTML = MON_TO_SUN.map(
    (d) => `<button type="button" data-day="${d}" class="${ui.eventDays.has(d) ? 'on' : ''}">${SHORT[d]}</button>`
  ).join('');
}

function setEventMode(mode) {
  ui.eventMode = mode;
  document.querySelectorAll('#ev-mode .seg-btn').forEach((b) => b.classList.toggle('on', b.dataset.mode === mode));
  $('ev-weekdays-wrap').classList.toggle('hidden', mode !== 'weekly');
  $('ev-start-wrap').classList.toggle('hidden', mode !== 'weekly');
  $('ev-date-wrap').classList.toggle('hidden', mode !== 'oneoff');
  if (mode === 'oneoff' && !$('ev-date').value) $('ev-date').value = todayIso();
}

function resetEventForm() {
  ui.editingEventId = null;
  ui.eventDays = new Set([5]);
  ['ev-title', 'ev-vendor', 'ev-date', 'ev-start', 'ev-notes'].forEach((id) => ($(id).value = ''));
  setEventMode('weekly');
  renderEventDays();
  $('btn-ev-save').textContent = 'Save event';
  $('event-details').open = false;
}

function showIssues(targetId, report) {
  const box = $(targetId);
  if (!report?.issues?.length) {
    box.innerHTML = '';
    return;
  }
  const list = report.issues.slice(0, 8).map((i) => `<div>Line ${i.line}: ${esc(i.reason)}</div>`).join('');
  box.innerHTML = `<div class="issues"><b>${report.issues.length} line${report.issues.length === 1 ? '' : 's'} skipped:</b>${list}${
    report.issues.length > 8 ? `<div>…and ${report.issues.length - 8} more</div>` : ''
  }</div>`;
}

// ------------------------------------------------------------------ navigation
function go(tab) {
  ui.tab = tab;
  document.querySelectorAll('.view').forEach((v) => v.classList.toggle('active', v.id === `view-${tab}`));
  document.querySelectorAll('.tab').forEach((b) => b.classList.toggle('on', b.dataset.tab === tab));
  $('tooltip').classList.add('hidden');
  window.scrollTo({ top: 0 });
  if (tab === 'trends') renderChart(); // width depends on the now-visible container
  history.replaceState(null, '', `#${tab}`);
}

function editDate(date) {
  $('entry-date').value = date;
  loadEntryIntoForm();
  go('today');
  setTimeout(() => $('entry-count').focus(), 60);
}

// ------------------------------------------------------------------ events
function bind() {
  document.querySelectorAll('.tab').forEach((b) => b.addEventListener('click', () => go(b.dataset.tab)));

  // Delegated clicks for dynamic lists
  document.body.addEventListener('click', (e) => {
    const el = e.target.closest('[data-goto],[data-fill-date],[data-edit-date],[data-del-date],[data-toggle-todo],[data-edit-todo],[data-del-todo],[data-toggle-event],[data-edit-event],[data-del-event],[data-day],[data-i]');
    if (!el) {
      if (!e.target.closest('#chart')) $('tooltip').classList.add('hidden');
      return;
    }
    const d = el.dataset;
    if (d.goto) go(d.goto);
    else if (d.fillDate) editDate(d.fillDate);
    else if (d.editDate) editDate(d.editDate);
    else if (d.delDate) {
      const removed = mutate(() => t.delete_entry(d.delDate));
      if (removed && removed !== 'null') {
        toast(`Deleted ${d.delDate}.`, 'info', {
          label: 'Undo',
          fn: () => mutate(() => t.restore_entry(removed)) !== undefined && toast('Restored.', 'success'),
        });
      }
    } else if (d.toggleTodo) mutate(() => t.toggle_todo(d.toggleTodo));
    else if (d.delTodo) mutate(() => t.delete_todo(d.delTodo));
    else if (d.editTodo) {
      const x = J(t.todos_view('ALL', 'NEWEST')).items.find((i) => i.id === d.editTodo);
      if (!x) return;
      ui.editingTodoId = x.id;
      $('todo-title').value = x.title;
      $('todo-due').value = x.dueDate || '';
      $('todo-priority').value = x.priority;
      $('todo-tag').value = x.tag;
      $('todo-form-title').textContent = 'Edit task';
      $('btn-todo-submit').textContent = 'Save task';
      $('btn-todo-cancel').classList.remove('hidden');
      go('tasks');
      $('todo-title').focus();
    } else if (d.toggleEvent) mutate(() => t.toggle_event(d.toggleEvent));
    else if (d.delEvent) {
      const id = d.delEvent;
      ask('Delete this repeating event?', { ok: 'Delete', danger: true }).then((yes) => yes && mutate(() => t.delete_event(id)));
    } else if (d.editEvent) {
      const ev = J(t.events_list()).find((x) => x.id === d.editEvent);
      if (!ev) return;
      ui.editingEventId = ev.id;
      $('ev-title').value = ev.title;
      $('ev-vendor').value = ev.vendor;
      $('ev-notes').value = ev.notes;
      $('ev-date').value = ev.specificDate || '';
      $('ev-start').value = ev.startDate || '';
      ui.eventDays = new Set(ev.weekdays.length ? ev.weekdays : [5]);
      setEventMode(ev.mode);
      renderEventDays();
      $('btn-ev-save').textContent = 'Update event';
      $('event-details').open = true;
      $('ev-title').focus();
    } else if (d.day !== undefined) {
      const n = Number(d.day);
      ui.eventDays.has(n) ? ui.eventDays.delete(n) : ui.eventDays.add(n);
      renderEventDays();
    } else if (d.i !== undefined) {
      showTooltip(Number(d.i), e);
    }
  });

  // Today: entry form
  $('entry-date').addEventListener('change', loadEntryIntoForm);
  $('btn-yesterday').addEventListener('click', () => {
    $('entry-date').value = shiftIso(todayIso(), -1);
    loadEntryIntoForm();
  });
  $('btn-prev-day').addEventListener('click', () => {
    $('entry-date').value = shiftIso($('entry-date').value || todayIso(), -1);
    loadEntryIntoForm();
  });
  $('btn-next-day').addEventListener('click', () => {
    $('entry-date').value = shiftIso($('entry-date').value || todayIso(), 1);
    loadEntryIntoForm();
  });
  document.querySelectorAll('#status-seg .seg-btn').forEach((b) => b.addEventListener('click', () => setStatus(b.dataset.status)));
  $('entry-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    const date = $('entry-date').value;
    const count = $('entry-count').value.trim();
    if (!count) {
      toast('Enter the completed transaction count.', 'warning');
      $('entry-count').focus();
      return;
    }
    // Rust replaces the demo data on the first real count (only if the count is valid).
    if (t.is_sample() && !(await ask('Saving your first real count removes the demo data. Your store profile is kept.', { ok: 'Save & start my log' }))) return;
    const updated = mutate(() => t.upsert_entry(date, count, ui.status, $('entry-note').value));
    if (updated === undefined) return;
    toast(`${updated ? 'Updated' : 'Saved'} ${fmtNum(Number(count.replace(/,/g, '')))} for ${weekdayOf(date)} ${fmtDate(date)}.`, 'success');
    $('entry-count').blur();
    // Jump to the next missing day if there is one, otherwise stay.
    const next = A.missingDates[0];
    if (next) {
      $('entry-date').value = next;
      loadEntryIntoForm();
    } else {
      renderEntryDate();
    }
  });

  // Trends
  $('weekday-focus').addEventListener('change', (e) => {
    ui.weekdayFocus = e.target.value;
    renderChart();
  });
  $('chart').addEventListener('scroll', () => $('tooltip').classList.add('hidden'), { passive: true });

  // Log
  let searchTimer;
  $('log-search').addEventListener('input', (e) => {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      ui.logQuery = e.target.value;
      renderLog();
    }, 120);
  });
  $('log-status').addEventListener('change', (e) => {
    ui.logStatus = e.target.value;
    renderLog();
  });
  $('btn-sort').addEventListener('click', () => {
    ui.newestFirst = !ui.newestFirst;
    renderLog();
  });
  $('btn-bulk').addEventListener('click', async () => {
    const text = $('bulk-input').value;
    if (!text.trim()) return toast('Paste at least one line first.', 'warning');
    if (t.is_sample() && !(await ask('Adding real counts removes the demo data. Your store profile is kept.', { ok: 'Add & start my log' }))) return;
    const report = mutate(() => J(t.apply_lines(text)));
    if (!report) return;
    showIssues('bulk-issues', report);
    if (report.entries) {
      const skipped = report.issues.length ? ` ${report.issues.length} line${report.issues.length === 1 ? '' : 's'} skipped (see below).` : '';
      toast(`Added / updated ${report.entries} day${report.entries === 1 ? '' : 's'}.${skipped}`, skipped ? 'warning' : 'success');
      if (!report.issues.length) $('bulk-input').value = '';
    } else toast('No valid lines found. Use: date, count, status, note', 'warning');
  });

  // Tasks
  $('todo-form').addEventListener('submit', (e) => {
    e.preventDefault();
    const title = $('todo-title').value.trim();
    if (!title) return toast('Enter a task first.', 'warning');
    const payload = {
      id: ui.editingTodoId || '',
      title,
      dueDate: $('todo-due').value,
      priority: $('todo-priority').value,
      tag: $('todo-tag').value,
    };
    const wasEditing = !!ui.editingTodoId;
    if (mutate(() => t.upsert_todo(JSON.stringify(payload), newId('todo'))) === undefined) return;
    resetTodoForm();
    renderTasks();
    toast(wasEditing ? 'Task updated.' : 'Task added.', 'success');
  });
  $('btn-todo-cancel').addEventListener('click', resetTodoForm);
  document.querySelectorAll('#todo-filter .seg-btn').forEach((b) =>
    b.addEventListener('click', () => {
      ui.todoFilter = b.dataset.filter;
      renderTasks();
    })
  );
  $('todo-sort').addEventListener('change', (e) => {
    ui.todoSort = e.target.value;
    renderTasks();
  });
  $('btn-clear-done').addEventListener('click', () => {
    const n = mutate(() => t.clear_completed());
    toast(n ? `Cleared ${n} completed task${n === 1 ? '' : 's'}.` : 'No completed tasks.', 'info');
  });

  // More: profile
  $('profile-form').addEventListener('submit', (e) => {
    e.preventDefault();
    const payload = {
      storeName: $('pf-store-name').value,
      storeNumber: $('pf-store-number').value,
      managerName: $('pf-manager').value,
      region: $('pf-region').value,
    };
    document.activeElement?.blur();
    if (mutate(() => t.set_profile(JSON.stringify(payload))) !== undefined) toast('Profile saved.', 'success');
  });

  // More: events
  document.querySelectorAll('#ev-mode .seg-btn').forEach((b) => b.addEventListener('click', () => setEventMode(b.dataset.mode)));
  $('btn-ev-cancel').addEventListener('click', resetEventForm);
  $('event-form').addEventListener('submit', (e) => {
    e.preventDefault();
    const payload = {
      id: ui.editingEventId || '',
      title: $('ev-title').value,
      vendor: $('ev-vendor').value,
      mode: ui.eventMode,
      weekdays: [...ui.eventDays],
      specificDate: $('ev-date').value,
      startDate: $('ev-start').value,
      notes: $('ev-notes').value,
      active: true,
    };
    if (ui.editingEventId) {
      const cur = J(t.events_list()).find((x) => x.id === ui.editingEventId);
      if (cur) payload.active = cur.active;
    }
    if (mutate(() => t.upsert_event(JSON.stringify(payload), newId('evt'))) === undefined) return;
    toast(ui.editingEventId ? 'Event updated.' : 'Event added.', 'success');
    resetEventForm();
  });

  // More: backup
  $('btn-export-json').addEventListener('click', () => {
    tick();
    download(backupName('json'), t.export_json(), 'application/json');
  });
  $('btn-export-csv').addEventListener('click', () => {
    tick();
    download(backupName('csv'), '﻿' + t.export_csv(), 'text/csv'); // BOM so Excel reads UTF-8
  });
  $('btn-share').addEventListener('click', async () => {
    tick();
    const file = new File([t.export_json()], backupName('json'), { type: 'application/json' });
    const p = J(t.profile());
    try {
      if (navigator.canShare?.({ files: [file] })) {
        await navigator.share({ files: [file], title: 'Day Tracker backup', text: `Day Tracker backup${p.storeNumber ? ` · store #${p.storeNumber}` : ''}` });
        return;
      }
    } catch (err) {
      if (err?.name === 'AbortError') return;
    }
    download(file.name, t.export_json(), 'application/json');
    toast('Sharing not supported here, so the backup was saved as a file instead.', 'info');
  });
  $('import-file').addEventListener('change', async (e) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;
    if (file.size > 5_000_000) return toast('That file is too large to be a tracker backup.', 'danger');
    const text = await file.text();
    if (t.is_sample() || (await ask(`Import "${file.name}"? Matching dates, events and tasks will be replaced.`, { ok: 'Import' }))) {
      const report = mutate(() => J(t.import_file(text, file.name)));
      if (!report) return;
      showIssues('import-issues', report);
      toast(
        `Imported ${report.entries} days${report.events ? `, ${report.events} events` : ''}${report.todos ? `, ${report.todos} tasks` : ''}.`,
        report.issues.length ? 'warning' : 'success'
      );
    }
  });

  // More: data
  $('btn-load-sample').addEventListener('click', async () => {
    if (!t.is_sample() && A.totalLogged > 0 && !(await ask('Replace ALL your days, tasks and events with demo data? Share a backup first if unsure.', { ok: 'Replace with demo', danger: true }))) return;
    mutate(() => t.load_sample());
    toast('Demo data loaded.', 'info');
  });
  $('btn-clear').addEventListener('click', async () => {
    if (!t.is_sample() && !(await ask('Delete ALL days, tasks and repeating events on this phone? Your store profile is kept. This cannot be undone, so share a backup first if unsure.', { ok: 'Delete everything', danger: true }))) return;
    mutate(() => t.clear_all());
    $('entry-date').value = shiftIso(todayIso(), -1);
    loadEntryIntoForm();
    resetTodoForm();
    resetEventForm();
    go('today');
    toast('Ready for your real store counts.', 'success');
  });

  // Install prompt (Android Chrome)
  window.addEventListener('beforeinstallprompt', (e) => {
    e.preventDefault();
    ui.installPrompt = e;
    $('btn-install').classList.remove('hidden');
  });
  $('btn-install').addEventListener('click', async () => {
    if (!ui.installPrompt) return;
    ui.installPrompt.prompt();
    await ui.installPrompt.userChoice;
    ui.installPrompt = null;
    $('btn-install').classList.add('hidden');
  });

  // Coming back to the app the next morning: refresh "today", yesterday, missing days.
  let lastDay = todayIso();
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState !== 'visible') return;
    if (todayIso() !== lastDay) {
      lastDay = todayIso();
      tick();
      $('entry-date').value = shiftIso(lastDay, -1);
      loadEntryIntoForm();
      renderAll();
    }
  });
  window.addEventListener('resize', () => ui.tab === 'trends' && renderChart());
}

// ------------------------------------------------------------------ startup
function legacyPayload() {
  const raw = localStorage.getItem(LEGACY_STATE_KEY);
  if (!raw) return null;
  try {
    const obj = JSON.parse(raw);
    const todos = JSON.parse(localStorage.getItem(LEGACY_TODO_KEY) || '[]');
    if (Array.isArray(todos)) obj.todos = todos;
    return JSON.stringify(obj);
  } catch {
    return null;
  }
}

async function requestPersistence() {
  const el = $('storage-status');
  if (!navigator.storage?.persist) {
    el.textContent = '';
    return;
  }
  let persisted = await navigator.storage.persisted();
  if (!persisted) persisted = await navigator.storage.persist().catch(() => false);
  el.textContent = persisted
    ? 'Storage: protected from automatic clean-up.'
    : 'Storage: the browser may clear data if the phone runs low on space. Install the app to the home screen and keep backups.';
}

function registerServiceWorker() {
  if (!('serviceWorker' in navigator) || !window.isSecureContext) return;
  const hadController = !!navigator.serviceWorker.controller;
  navigator.serviceWorker.register('./sw.js').then((reg) => {
    reg.addEventListener('updatefound', () => {
      const nw = reg.installing;
      nw?.addEventListener('statechange', () => {
        if (nw.state === 'installed' && navigator.serviceWorker.controller) {
          toast('A new version is ready.', 'info', { label: 'Update', fn: () => nw.postMessage('skipWaiting') });
        }
      });
    });
  });
  let reloaded = false;
  navigator.serviceWorker.addEventListener('controllerchange', () => {
    if (!hadController || reloaded) return;
    reloaded = true;
    location.reload();
  });
}

async function boot() {
  await init();
  t = new Tracker();
  tick();

  const stored = localStorage.getItem(STORAGE_KEY);
  let note = '';
  if (stored) {
    try {
      t.load(stored);
    } catch (e) {
      // Never silently lose data: keep the unreadable copy and start from demo data.
      localStorage.setItem(`${STORAGE_KEY}_unreadable_${Date.now()}`, stored);
      t.load_sample();
      note = 'Saved data could not be read. A copy was kept; demo data loaded.';
    }
  } else {
    const legacy = legacyPayload();
    if (legacy) {
      try {
        t.load(legacy);
        note = 'Imported your data from the earlier version of the tracker.';
      } catch {
        t.load_sample();
      }
    } else {
      t.load_sample();
    }
  }
  t.ensure_device_id(newId('dev'));
  persist();

  bind();
  $('entry-date').value = shiftIso(todayIso(), -1);
  resetEventForm();
  renderAll();
  loadEntryIntoForm();
  const start = location.hash.slice(1);
  go(['today', 'trends', 'log', 'tasks', 'more'].includes(start) ? start : 'today');
  if (note) toast(note, 'info');

  requestPersistence();
  registerServiceWorker();
}

boot().catch((e) => {
  console.error(e);
  const el = $('boot-error');
  el.classList.remove('hidden');
  el.innerHTML = `<h2>Could not start the tracker</h2><p>${esc(e?.message || e)}</p><p class="muted">Try reloading. If it keeps happening, your browser may be too old to run this app.</p>`;
});
