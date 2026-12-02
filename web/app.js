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
  // cigarette count
  cntScreen: 'home', // 'home' | 'run' | 'summary'
  cntBuffer: '',
  cntPrefilled: false,
  cntSummaryId: null,
  phaseDraft: null,
};
const CNT_MAX_DIGITS = 5;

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
    scheduleSync();
    return true;
  } catch (e) {
    toast('Could not save on this phone (storage full or blocked). Share a backup now!', 'danger');
    return false;
  }
}

/**
 * Run a data change: stamp the clock, apply, save, redraw. Errors from Rust show as a toast.
 * Returns undefined ONLY on failure; actions that return nothing yield true on success.
 */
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
  return result === undefined ? true : result;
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
  renderCount();
  renderStaff();
  renderMore();
}

// ---------- Staff (store only; never synced to the DM's view)
const SHIFT_LABEL = { Opening: 'Opening', Anytime: 'Anytime', Closing: 'Closing' };

function reminderItemHtml(r) {
  const badge = {
    overdue: `<span class="badge rose">Overdue · ${esc(fmtDate(r.due))}</span>`,
    today: '<span class="badge amber">Due today</span>',
    upcoming: `<span class="badge">Due ${esc(fmtDate(r.due))}</span>`,
    done: `<span class="badge">${esc(fmtDate(r.due))}</span>`,
  }[r.state];
  return `<div class="item ${r.done ? 'done' : ''}">
    <button type="button" class="check ${r.done ? 'on' : ''}" data-rem-toggle="${esc(r.id)}" aria-label="${r.done ? 'Mark not done' : 'Mark done'}"></button>
    <div class="item-main">
      <span class="item-title">${esc(r.title)}</span>
      <div class="badges" style="justify-content:flex-start">${badge}${r.employeeName ? `<span class="badge indigo">${esc(r.employeeName)}</span>` : ''}</div>
      <div class="item-actions">
        <button type="button" class="btn sm" data-rem-edit="${esc(r.id)}">Edit</button>
        <button type="button" class="btn sm danger" data-rem-del="${esc(r.id)}">Delete</button>
      </div>
    </div>
  </div>`;
}

function tenure(start) {
  if (!start) return '';
  const days = Math.round((parseIso(todayIso()) - parseIso(start)) / 86400000);
  if (days < 0) return `starts ${fmtDate(start)}`;
  if (days < 60) return `${days} days`;
  const months = Math.floor(days / 30.4);
  return months < 24 ? `${months} months` : `${(days / 365.25).toFixed(1)} years`;
}

function renderStaff() {
  if (!$('chk-date').value) $('chk-date').value = todayIso();
  const v = J(t.team_view($('chk-date').value));
  ui.team = v;
  // Checklist
  $('chk-progress').textContent = `${v.doneCount} of ${v.dutyCount} done`;
  $('chk-progress').className = `badge ${v.dutyCount && v.doneCount === v.dutyCount ? 'green' : ''}`;
  let lastShift = '';
  $('chk-list').innerHTML = v.checklist.length
    ? v.checklist
        .map((r) => {
          const head = r.duty.shift !== lastShift ? `<div class="chk-shift">${SHIFT_LABEL[r.duty.shift]}</div>` : '';
          lastShift = r.duty.shift;
          const done = r.doneBy != null;
          const at = done && r.doneAt ? new Date(r.doneAt).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }) : '';
          return `${head}<div class="chk-row ${done ? 'done' : ''}" data-duty="${esc(r.duty.id)}" role="button" tabindex="0">
            <span class="check ${done ? 'on' : ''}" aria-hidden="true"></span>
            <div class="item-main"><span class="item-title">${esc(r.duty.title)}</span>
              ${done ? `<span class="item-sub">${esc(r.doneByName)}${at ? ` · ${esc(at)}` : ''}</span>` : ''}</div>
          </div>`;
        })
        .join('')
    : '<div class="empty">No duties yet. Tap Edit duties to add your opening and closing duties.</div>';
  if (!$('duty-details').open) ui.dutyDraft = null;
  if (!ui.dutyDraft) ui.dutyDraft = v.checklist.map((r) => ({ ...r.duty }));
  renderDutyEditor();

  // Reminders
  const sel = $('rem-emp');
  const cur = sel.value;
  sel.innerHTML = `<option value="">General (no one)</option>${v.employees.map((e) => `<option value="${esc(e.id)}">${esc(e.name)}</option>`).join('')}`;
  sel.value = v.employees.some((e) => e.id === cur) ? cur : '';
  $('rem-list').innerHTML = v.reminders.length
    ? v.reminders.map(reminderItemHtml).join('')
    : '<div class="empty">No reminders. Add reviews, certifications, or anything with a date.</div>';
  const tb = $('tab-badge-staff');
  tb.textContent = String(v.dueNow);
  tb.classList.toggle('hidden', !v.dueNow);

  // Employees
  $('emp-count').textContent = `${v.employees.length}`;
  $('emp-list').innerHTML = v.employees.length
    ? v.employees
        .map(
          (e) => `<div class="item"><div class="item-main">
          <div class="item-top"><span class="item-title">${esc(e.name)}</span>${e.role ? `<span class="badge">${esc(e.role)}</span>` : ''}</div>
          <div class="item-sub">${e.phone ? `<a href="tel:${esc(e.phone.replace(/[^\d+]/g, ''))}" style="color:var(--sky)">${esc(e.phone)}</a>` : ''}${e.phone && e.startDate ? ' · ' : ''}${e.startDate ? `since ${esc(fmtDate(e.startDate))} (${esc(tenure(e.startDate))})` : ''}</div>
          ${e.notes ? `<div class="item-note">${esc(e.notes)}</div>` : ''}
          <div class="item-actions">
            <button type="button" class="btn sm" data-emp-edit="${esc(e.id)}">Edit</button>
            <button type="button" class="btn sm danger" data-emp-del="${esc(e.id)}">Remove</button>
          </div>
        </div></div>`
        )
        .join('')
    : '<div class="empty">No employees yet.</div>';
}

function renderDutyEditor() {
  const list = ui.dutyDraft || [];
  $('duty-editor').innerHTML = list
    .map(
      (d, i) => `<div class="duty-row">
        <input data-duty-i="${i}" data-f="title" maxlength="80" value="${esc(d.title)}" placeholder="Duty" />
        <select data-duty-i="${i}" data-f="shift">${['Opening', 'Anytime', 'Closing'].map((s) => `<option ${d.shift === s ? 'selected' : ''}>${s}</option>`).join('')}</select>
        <button type="button" class="btn sm danger" data-duty-del="${i}" aria-label="Remove duty">✕</button>
      </div>`
    )
    .join('');
}

function resetEmpForm() {
  ui.editingEmpId = null;
  ['emp-name', 'emp-role', 'emp-phone', 'emp-start', 'emp-notes'].forEach((id) => ($(id).value = ''));
  $('emp-summary').textContent = '+ Add employee';
  $('emp-details').open = false;
}

function resetRemForm() {
  ui.editingRemId = null;
  $('rem-title').value = '';
  $('rem-due').value = '';
  $('btn-rem-submit').textContent = 'Add reminder';
  $('btn-rem-cancel').classList.add('hidden');
}

/** Ask who did a duty: employees as big buttons, plus "Me (manager)". */
function pickWho(dutyTitle) {
  return new Promise((resolve) => {
    const emps = ui.team?.employees || [];
    $('who-title').textContent = `Who did "${dutyTitle}"?`;
    $('who-picks').innerHTML =
      emps.map((e) => `<button type="button" data-who="${esc(e.id)}">${esc(e.name)}</button>`).join('') +
      '<button type="button" data-who="">Me (manager)</button>';
    const sheet = $('who-sheet');
    sheet.classList.remove('hidden');
    const done = (v) => {
      sheet.classList.add('hidden');
      sheet.onclick = null;
      resolve(v);
    };
    sheet.onclick = (e) => {
      const b = e.target.closest('[data-who]');
      if (b) done(b.dataset.who);
      else if (e.target === sheet || e.target.id === 'who-cancel') done(null);
    };
  });
}

// ---------- Cigarette count
const plural = (n, w) => `${fmtNum(n)} ${w}${n === 1 ? '' : 's'}`;

function recordHtml(r, { actions = true, canReopen = false } = {}) {
  const deltaBadge =
    r.delta == null ? '' : `<span class="badge ${r.delta > 0 ? 'green' : r.delta < 0 ? 'rose' : ''}">${r.delta > 0 ? '+' : ''}${fmtNum(r.delta)} vs prior</span>`;
  const lines = r.sections
    .map((s) => {
      const what = s.mult > 1 ? `${fmtNum(s.raw)} ${esc(s.unit)} × ${s.mult}` : plural(s.rows, 'row');
      return `<div class="sec-line"><span>${esc(s.name)} <span class="muted">· ${what}</span></span><b>${fmtNum(s.packs)}</b></div>`;
    })
    .join('');
  return `<div class="item"><div class="item-main">
    <div class="item-top"><span class="item-title">${esc(r.weekday)} <span class="muted small num">${esc(r.date)}</span></span><span class="item-count">${fmtNum(r.totalPacks)}</span></div>
    <div class="badges" style="justify-content:flex-start"><span class="badge sky">packs</span>${deltaBadge}</div>
    <div>${lines}<div class="sec-line grand"><span>GRAND TOTAL (packs)</span><span>${fmtNum(r.totalPacks)}</span></div></div>
    ${
      actions
        ? `<div class="item-actions" style="flex-wrap:wrap">
        <button type="button" class="btn sm" data-cnt-copy="${esc(r.id)}">Copy CSV</button>
        <button type="button" class="btn sm" data-cnt-share="${esc(r.id)}">Share</button>
        ${canReopen ? `<button type="button" class="btn sm" data-cnt-reopen="${esc(r.id)}">Reopen</button>` : ''}
        <button type="button" class="btn sm danger" data-cnt-del="${esc(r.id)}">Delete</button>
      </div>`
        : ''
    }
  </div></div>`;
}

function setCountScreen(s) {
  ui.cntScreen = s;
  $('count-home').classList.toggle('hidden', s !== 'home');
  $('count-run').classList.toggle('hidden', s !== 'run');
  $('count-summary').classList.toggle('hidden', s !== 'summary');
  document.body.classList.toggle('counting', s === 'run' && ui.tab === 'count');
}

function renderCount() {
  const v = J(t.count_view());
  const a = v.active;
  $('tab-dot-count').classList.toggle('hidden', !a);
  if (ui.cntScreen === 'run' && !a) setCountScreen('home');

  // Home
  const last = v.history[0];
  $('cnt-last-badge').textContent = last ? `Last: ${fmtDate(last.date)}` : '';
  $('cnt-last-badge').classList.toggle('hidden', !last);
  $('cnt-active-box').innerHTML = a
    ? `<div class="events-box" style="border-color:rgba(251,191,36,.4);background:rgba(120,53,15,.18)">
        <div class="evt" style="color:#fde68a"><b style="color:#fde68a">Count in progress</b> · ${esc(a.phaseName)}, ${plural(a.rowsInPhase, 'row')} · ${fmtNum(a.runningPacks)} packs so far</div>
        <div class="item-actions"><button type="button" class="btn sm danger" id="btn-cnt-discard">Discard it</button></div>
      </div>`
    : '';
  $('btn-cnt-start').textContent = a ? 'Resume count' : 'Start new count';
  $('btn-cnt-discard')?.addEventListener('click', async () => {
    if (await ask('Discard the count in progress? Rows entered so far will be lost.', { ok: 'Discard', danger: true }))
      cmut(() => t.count_discard());
  });
  $('count-history').innerHTML = v.history.length
    ? v.history.map((r, i) => recordHtml(r, { canReopen: i === 0 && !a })).join('')
    : '<div class="empty">No counts yet. Tap <b>Start new count</b> when you walk the racks.</div>';

  // Section editor (keep unsaved edits while the panel is open)
  if (!ui.phaseDraft || !$('phase-details').open) ui.phaseDraft = v.phases.map((p) => ({ ...p }));
  renderPhaseEditor();

  // Running count
  if (a) {
    $('cnt-label').textContent = a.label;
    const per = a.mult > 1 ? ` · 1 ${a.unit.replace(/s$/, '')} = ${a.mult} packs` : '';
    $('cnt-progress').textContent = `Section ${a.phase + 1} of ${a.phaseCount} · ${plural(a.rowsInPhase, 'row')} · ${fmtNum(a.phaseRaw)} ${a.unit}${per}`;
    $('cnt-fill').style.width = `${((a.phase + Math.min(a.rowsInPhase, 20) / 21) / a.phaseCount) * 100}%`;
    $('cnt-running').textContent = fmtNum(a.runningPacks);
    $('cnt-prev').textContent = a.prev ? `Previous (${a.prev[0]}): ${fmtNum(a.prev[1])}` : ' ';
    $('cnt-done').textContent = a.isLast ? `✓ Finish: done with ${a.phaseName}` : `✓ Done with ${a.phaseName}`;
    $('cnt-done').classList.toggle('last', a.isLast);
    $('cnt-back').disabled = !a.canBack;
    // Show the saved value when revisiting a row; typing replaces it.
    ui.cntBuffer = a.current != null ? String(a.current) : '';
    ui.cntPrefilled = a.current != null;
    renderCntDisplay();
  }

  // Summary of the just-finished count
  if (ui.cntScreen === 'summary') {
    const r = v.history.find((x) => x.id === ui.cntSummaryId);
    if (!r) setCountScreen('home');
    else $('cnt-summary-body').innerHTML = recordHtml(r, { actions: false });
  }
}

function renderPhaseEditor() {
  const list = ui.phaseDraft;
  $('phase-editor').innerHTML = list
    .map(
      (p, i) => `<div class="phase-row">
        <label class="field"><span class="label">${i + 1}. Section</span><input data-ph="${i}" data-f="name" maxlength="40" value="${esc(p.name)}" /></label>
        <label class="field"><span class="label">Count in</span><input data-ph="${i}" data-f="unit" maxlength="20" value="${esc(p.unit)}" /></label>
        <label class="field"><span class="label">Packs/unit</span><input data-ph="${i}" data-f="mult" inputmode="numeric" value="${p.mult}" /></label>
        <div class="phase-actions">
          <button type="button" class="btn sm" data-ph-move="${i}:-1" ${i === 0 ? 'disabled' : ''}>↑</button>
          <button type="button" class="btn sm" data-ph-move="${i}:1" ${i === list.length - 1 ? 'disabled' : ''}>↓</button>
          <button type="button" class="btn sm danger" data-ph-del="${i}" ${list.length === 1 ? 'disabled' : ''}>Remove</button>
        </div>
      </div>`
    )
    .join('');
}

function renderCntDisplay() {
  const d = $('cnt-display');
  d.textContent = ui.cntBuffer === '' ? '0' : Number(ui.cntBuffer).toLocaleString();
  d.classList.toggle('empty', ui.cntBuffer === '');
  d.classList.toggle('prefilled', ui.cntPrefilled && ui.cntBuffer !== '');
}

/** Count changes: save + redraw only the count (fast while tapping through rows). */
function cmut(fn) {
  tick();
  let r;
  try {
    r = fn();
  } catch (e) {
    toast(e?.message || String(e), 'warning');
    return undefined;
  }
  persist();
  renderCount();
  return r === undefined ? true : r;
}

function cntKey(k) {
  if (k === 'C') {
    ui.cntBuffer = '';
    ui.cntPrefilled = false;
  } else if (k === 'B') {
    ui.cntPrefilled = false;
    ui.cntBuffer = ui.cntBuffer.slice(0, -1);
  } else if (k === 'N') {
    return cntSubmit();
  } else {
    if (ui.cntPrefilled) {
      ui.cntBuffer = '';
      ui.cntPrefilled = false;
    }
    if (ui.cntBuffer.length >= CNT_MAX_DIGITS) return;
    if (ui.cntBuffer === '0') ui.cntBuffer = '';
    ui.cntBuffer += k;
  }
  renderCntDisplay();
}

function cntSubmit() {
  if (ui.cntBuffer === '') {
    toast('Type a number, or tap Skip / 0 for an empty spot.', 'info');
    return;
  }
  cmut(() => t.count_enter(Number(ui.cntBuffer)));
}

function cntDonePhase() {
  // A typed-but-not-entered number is almost always meant to count: save it first.
  if (ui.cntBuffer !== '' && !ui.cntPrefilled) {
    if (cmut(() => t.count_enter(Number(ui.cntBuffer))) === undefined) return;
  }
  const finishedId = cmut(() => t.count_done_phase(newId('count')));
  if (finishedId) {
    ui.cntSummaryId = finishedId;
    setCountScreen('summary');
    renderCount();
    navigator.vibrate?.(40);
  }
}

// ------------------------------------------------------------------ region sync
// Connection settings live outside the tracker data (never inside backups).
const SYNC_KEY = 'store_day_tracker_sync';
const sync = loadSync();
let syncTimer = null;
let syncing = false;
let region = null; // last RM region payload
const regionOpen = new Set();

function loadSync() {
  try {
    return JSON.parse(localStorage.getItem(SYNC_KEY)) || {};
  } catch {
    return {};
  }
}
function saveSync() {
  localStorage.setItem(SYNC_KEY, JSON.stringify(sync));
}
const syncOn = () => !!(sync.server && sync.code && sync.role);

async function api(path, { method = 'GET', body, code = sync.code, server = sync.server, timeout = 15000 } = {}) {
  const ctl = new AbortController();
  const timer = setTimeout(() => ctl.abort(), timeout);
  let res;
  try {
    res = await fetch(`${server.replace(/\/+$/, '')}${path}`, {
      method,
      headers: { Authorization: `Bearer ${code}`, ...(body !== undefined ? { 'Content-Type': 'application/json' } : {}) },
      body: body === undefined ? undefined : typeof body === 'string' ? body : JSON.stringify(body),
      signal: ctl.signal,
      cache: 'no-store',
    });
  } catch (e) {
    throw Object.assign(new Error(navigator.onLine ? "Can't reach the sync server." : 'No internet connection.'), { offline: true });
  } finally {
    clearTimeout(timer);
  }
  const text = await res.text();
  let data = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {}
  if (!res.ok) throw Object.assign(new Error(data?.message || `Server error (${res.status}).`), { status: res.status, code: data?.error });
  return data ?? text;
}

function scheduleSync(delay = 4000) {
  if (!syncOn() || sync.role !== 'store') return;
  clearTimeout(syncTimer);
  syncTimer = setTimeout(() => syncNow(false), delay);
}

async function syncNow(manual) {
  if (!syncOn() || sync.role !== 'store' || syncing) return;
  if (t.is_sample()) {
    sync.error = 'Waiting for your first real count (demo data is not synced).';
    saveSync();
    renderSync();
    if (manual) toast(sync.error, 'info');
    return;
  }
  syncing = true;
  renderSync();
  try {
    tick();
    const r = await api(`/api/sync?deviceId=${encodeURIComponent(J(t.profile()).deviceId)}`, { method: 'POST', body: t.save() });
    sync.lastSync = r.syncedAt;
    sync.error = '';
    if (manual) toast('Synced.', 'success');
  } catch (e) {
    sync.error = e.message;
    if (e.code === 'linked_elsewhere') sync.error = 'This store now syncs from another phone. Reconnect to take it back.';
    if (e.code === 'bad_code') sync.error = 'Your sync code was turned off or replaced. Ask for a new one.';
    if (manual || !e.offline) toast(sync.error, 'warning');
  } finally {
    syncing = false;
    saveSync();
    renderSync();
  }
}

function timeAgo(iso) {
  if (!iso) return 'never';
  const s = Math.max(0, (Date.now() - Date.parse(iso)) / 1000);
  if (s < 90) return 'just now';
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400 * 1.5) return `${Math.round(s / 3600)} h ago`;
  return `${Math.round(s / 86400)} days ago`;
}

function renderSync() {
  const on = syncOn();
  $('sync-form').classList.toggle('hidden', on);
  $('sync-connected').classList.toggle('hidden', !on);
  $('btn-sync-now').classList.toggle('hidden', sync.role !== 'store');
  $('btn-sync-restore').classList.toggle('hidden', sync.role !== 'store');
  $('tab-region').classList.toggle('hidden', sync.role !== 'rm');
  // DM phones are view-only: Region + More (to connect/disconnect) only.
  document.body.classList.toggle('rm', sync.role === 'rm');
  const badge = $('sync-badge');
  if (!on) {
    badge.className = 'badge';
    badge.textContent = 'Off';
    return;
  }
  const bad = !!sync.error;
  badge.className = `badge ${bad ? 'amber' : 'green'}`;
  badge.textContent = syncing ? 'Syncing…' : bad ? 'Needs attention' : sync.role === 'rm' ? 'Regional manager' : 'On';
  const who =
    sync.role === 'rm'
      ? `Connected as regional manager <b>${esc(sync.name)}</b> for region <b>${esc(sync.region)}</b>. See the <b>Region</b> tab.`
      : `Connected as <b>${esc(sync.name)}${sync.storeNumber ? ` #${esc(sync.storeNumber)}` : ''}</b> (region ${esc(sync.region)}). Changes sync automatically. Last sync: <b>${esc(timeAgo(sync.lastSync))}</b>.`;
  $('sync-status').innerHTML = `${who}${bad ? `<div class="issues" style="margin-top:6px">${esc(sync.error)}</div>` : ''}`;
}

async function connectSync(server, code, takeover = false) {
  server = server.trim().replace(/\/+$/, '');
  code = code.trim();
  if (!/^https:\/\//i.test(server) && !/^http:\/\/(localhost|127\.0\.0\.1)(:\d+)?$/i.test(server)) {
    toast('The server address must start with https://', 'warning');
    return;
  }
  if (!code) return toast('Enter your sync code.', 'warning');
  $('btn-sync-connect').disabled = true;
  try {
    const me = await api('/api/me', { server, code });
    let info = me;
    if (me.role === 'store') {
      try {
        info = await api('/api/connect', { method: 'POST', server, code, body: { deviceId: J(t.profile()).deviceId, takeover } });
      } catch (e) {
        if (e.code !== 'linked_elsewhere') throw e;
        if (!(await ask('This store code is already linked to another phone. Use THIS phone for the store from now on? The other phone will stop syncing.', { ok: 'Use this phone' }))) return;
        return connectSync(server, code, true);
      }
    }
    Object.assign(sync, { server, code, role: me.role, region: me.region, name: me.name, storeNumber: me.storeNumber || '', error: '', lastSync: me.lastSync || '' });
    saveSync();
    if (me.role !== 'rm') region = null;
    // Fill in the store profile from the server if it's empty.
    const p = J(t.profile());
    if (me.role === 'store' && !p.storeName && !p.storeNumber) {
      t.set_profile(JSON.stringify({ ...p, storeName: me.name, storeNumber: me.storeNumber || '', region: me.region }));
      persist();
    }
    renderAll();
    toast(me.role === 'rm' ? `Connected. Region ${me.region} is in the Region tab.` : `Connected to ${me.name}.`, 'success');
    if (me.role === 'store') {
      const localEmpty = t.is_sample() || A.totalLogged === 0;
      if (info.hasServerData && localEmpty) {
        if (await ask('The server already has data for this store. Download it to this phone?', { ok: 'Download' })) await restoreFromServer(false);
      } else {
        syncNow(false);
      }
    } else {
      go('region');
      loadRegion();
    }
  } catch (e) {
    toast(e.message, 'warning');
  } finally {
    $('btn-sync-connect').disabled = false;
  }
}

async function restoreFromServer(confirmFirst = true) {
  if (confirmFirst && !(await ask("Replace this phone's data with the copy saved on the server?", { ok: 'Replace', danger: true }))) return;
  try {
    const data = await api('/api/sync');
    tick();
    const p = J(t.profile());
    t.load(typeof data === 'string' ? data : JSON.stringify(data));
    t.set_profile(JSON.stringify({ ...J(t.profile()), deviceId: p.deviceId }));
    t.ensure_device_id(p.deviceId);
    persist();
    renderAll();
    toast('Restored from the server.', 'success');
  } catch (e) {
    toast(e.message, 'warning');
  }
}

// ---------- Region (RM)
async function loadRegion() {
  if (sync.role !== 'rm') return;
  $('region-meta').textContent = 'Loading…';
  try {
    region = await api(`/api/region?today=${todayIso()}`);
    sync.error = '';
    try {
      localStorage.setItem('store_day_tracker_region_cache', JSON.stringify(region));
    } catch {}
  } catch (e) {
    sync.error = e.message;
    if (!region) {
      try {
        region = JSON.parse(localStorage.getItem('store_day_tracker_region_cache'));
      } catch {}
    }
    toast(`${e.message}${region ? ' Showing the last saved copy.' : ''}`, 'warning');
  }
  saveSync();
  renderSync();
  renderRegion();
}

function storeAttention(s) {
  let score = 0;
  if (!s.hasData) score += 100;
  const stale = s.lastSync ? (Date.now() - Date.parse(s.lastSync)) / 86400000 : 99;
  if (stale > 2) score += 50;
  score += s.missingCount * 5 + s.flaggedRecent.length * 3;
  if (s.trend === 'dipping') score += 4;
  return score;
}

/** Tiny 30-day line: daily counts (dots amber on flagged days). */
function sparkline(series, today) {
  if (!series.length) return '';
  const W = 300, H = 54, pad = 4;
  const end = parseIso(today);
  const dayIdx = (iso) => 29 - Math.round((end - parseIso(iso)) / 86400000);
  const max = Math.max(1, ...series.map((p) => p.count));
  const x = (i) => pad + (i / 29) * (W - pad * 2);
  const y = (v) => H - pad - (v / max) * (H - pad * 2);
  const pts = series.map((p) => [x(dayIdx(p.date)), y(p.count), p.normal]);
  const d = pts.map(([px, py], i) => `${i ? 'L' : 'M'}${px.toFixed(1)} ${py.toFixed(1)}`).join(' ');
  const dots = pts
    .filter(([, , normal]) => !normal)
    .map(([px, py]) => `<circle cx="${px.toFixed(1)}" cy="${py.toFixed(1)}" r="3" fill="#fbbf24"/>`)
    .join('');
  return `<svg class="spark" viewBox="0 0 ${W} ${H}" preserveAspectRatio="none" aria-label="Last 30 days">
    <path d="${d}" fill="none" stroke="#38bdf8" stroke-width="2" vector-effect="non-scaling-stroke" stroke-linejoin="round"/>${dots}</svg>`;
}

function renderRegion() {
  if (!region) {
    $('region-stores').innerHTML = '<div class="empty">No region data yet. Tap Refresh.</div>';
    return;
  }
  $('region-title').textContent = `Region ${region.region}`;
  $('region-meta').textContent = `${region.stores.length} store${region.stores.length === 1 ? '' : 's'} · updated ${timeAgo(region.generatedAt)}`;
  const st = region.stores;
  const withData = st.filter((s) => s.hasData);
  const weekAll = withData.reduce((a, s) => a + (s.weekTotal || 0), 0);
  const follow = st.filter((s) => storeAttention(s) >= 3).length;
  $('region-totals').innerHTML = `
    <div class="stat"><span class="stat-k k-green">Region this week</span><span class="stat-v">${fmtNum(weekAll)}</span><span class="stat-s">transactions · ${withData.length} reporting</span></div>
    <div class="stat"><span class="stat-k k-amber">Need follow-up</span><span class="stat-v" style="color:var(--amber)">${follow}</span><span class="stat-s">missed, flagged or not syncing</span></div>`;

  const sort = $('region-sort').value;
  const sorted = st.slice().sort((a, b) => {
    if (sort === 'volume') return (b.rolling7 ?? -1) - (a.rolling7 ?? -1);
    if (sort === 'trend') return Math.abs(b.wowPct ?? 0) - Math.abs(a.wowPct ?? 0);
    if (sort === 'name') return a.name.localeCompare(b.name);
    return storeAttention(b) - storeAttention(a) || a.name.localeCompare(b.name);
  });
  const trendBadgeOf = (s) => {
    const m = { climbing: ['green', '▲'], dipping: ['rose', '▼'], steady: ['sky', '■'] }[s.trend];
    return m ? `<span class="badge ${m[0]}">${m[1]} ${s.wowPct != null ? `${s.wowPct > 0 ? '+' : ''}${s.wowPct.toFixed(1)}%` : esc(s.trend)}</span>` : '<span class="badge">Trend after 14 days</span>';
  };
  $('region-stores').innerHTML = sorted.length
    ? sorted
        .map((s) => {
          const title = `${esc(s.name)}${s.storeNumber ? ` <span class="muted small">#${esc(s.storeNumber)}</span>` : ''}`;
          if (!s.hasData) {
            return `<div class="item store-card stale"><div class="item-main">
              <div class="item-top"><span class="item-title">${title}</span><span class="badge amber">No data yet</span></div>
              <div class="item-sub">This store hasn't synced yet.</div></div></div>`;
          }
          const staleDays = s.lastSync ? (Date.now() - Date.parse(s.lastSync)) / 86400000 : 99;
          const isStale = staleDays > 2;
          const cls = s.missingCount || s.flaggedRecent.length ? 'alert' : isStale ? 'stale' : '';
          const badges = [
            trendBadgeOf(s),
            s.missingCount ? `<span class="badge rose">${s.missingCount} missed day${s.missingCount === 1 ? '' : 's'}</span>` : '',
            s.flaggedRecent.length ? `<span class="badge amber">${s.flaggedRecent.length} flagged</span>` : '',
            isStale ? `<span class="badge amber">Synced ${esc(timeAgo(s.lastSync))}</span>` : '',
          ].join('');
          const lc = s.latestClean;
          const cig = s.cig
            ? `<div><span>Cig count</span><b>${fmtNum(s.cig.totalPacks)}</b><small class="muted">${esc(fmtDate(s.cig.date))}${s.cig.delta != null ? ` · <span class="${tone(s.cig.delta)}">${s.cig.delta > 0 ? '+' : ''}${fmtNum(s.cig.delta)}</span>` : ''}</small></div>`
            : '<div><span>Cig count</span><b>—</b><small class="muted">none yet</small></div>';
          const more = [
            s.missingDates.length ? `<div class="item-sub"><b>Missed:</b> ${s.missingDates.map((d) => esc(fmtDate(d))).join(', ')}${s.missingCount > s.missingDates.length ? '…' : ''}</div>` : '',
            ...s.flaggedRecent.map((f) => `<div class="item-sub"><b>${esc(fmtDate(f.date))}</b> ${statusBadge(f.status)} ${esc(f.note)}</div>`),
            `<div class="item-sub">Last sync ${esc(timeAgo(s.lastSync))}</div>`,
          ].join('');
          return `<div class="item store-card ${cls} ${regionOpen.has(s.id) ? 'open' : ''}" data-store="${s.id}"><div class="item-main">
            <div class="item-top"><span class="item-title">${title}</span></div>
            <div class="badges" style="justify-content:flex-start">${badges}</div>
            <div class="kv">
              <div><span>7-day avg</span><b>${fmtNum(s.rolling7, 1)}</b><small class="muted">prior ${fmtNum(s.prior7, 1)}</small></div>
              <div><span>Latest day</span><b>${lc ? fmtNum(lc.count) : '—'}</b><small class="muted">${lc ? esc(`${lc.weekday.slice(0, 3)} ${fmtDate(lc.date)}`) : ''}</small></div>
              ${cig}
            </div>
            <div class="kv" style="grid-template-columns:1fr 1fr">
              <div><span>This week</span><b>${fmtNum(s.weekTotal)}</b><small class="muted">transactions</small></div>
              <div><span>This month</span><b>${fmtNum(s.monthTotal)}</b><small class="muted">transactions</small></div>
            </div>
            ${sparkline(s.series, region.today)}
            <div class="store-more">${more}</div>
          </div></div>`;
        })
        .join('')
    : '<div class="empty">No stores in your region yet. Ask your admin to add them.</div>';
}

/** Links like …/#connect=CODE&server=https://… fill in and start the connection. */
function handleConnectLink() {
  const h = new URLSearchParams(location.hash.slice(1));
  const code = h.get('connect');
  if (!code) return false;
  const server = h.get('server') || sync.server || '';
  history.replaceState(null, '', location.pathname + location.search + '#more');
  go('more');
  $('sync-code').value = code;
  if (server) $('sync-server').value = server;
  if (syncOn()) {
    ask(`This phone is already connected (${sync.name}). Switch to the new code?`, { ok: 'Switch' }).then((yes) => yes && connectSync($('sync-server').value, code));
  } else if (server) {
    connectSync(server, code);
  } else {
    toast('Enter the server address, then tap Connect.', 'info');
  }
  return true;
}

async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const ta = Object.assign(document.createElement('textarea'), { value: text });
    ta.style.cssText = 'position:fixed;opacity:0';
    document.body.appendChild(ta);
    ta.select();
    let ok = false;
    try {
      ok = document.execCommand('copy');
    } catch {}
    ta.remove();
    return ok;
  }
}

async function cntCopy(id) {
  const ok = await copyText(t.count_csv(id));
  toast(ok ? 'Copied. Paste into your spreadsheet.' : 'Copy failed. Use Share instead.', ok ? 'success' : 'warning');
}

async function cntShare(id) {
  const rec = J(t.count_view()).history.find((r) => r.id === id);
  const name = `cig-count-${rec?.date || todayIso()}.csv`;
  const csv = t.count_csv(id);
  const file = new File([csv], name, { type: 'text/csv' });
  try {
    if (navigator.canShare?.({ files: [file] })) {
      await navigator.share({ files: [file], title: 'Cigarette count' });
      return;
    }
  } catch (err) {
    if (err?.name === 'AbortError') return;
  }
  download(name, '﻿' + csv, 'text/csv');
}

function renderHeader() {
  const p = J(t.profile());
  const name = [p.storeName, p.storeNumber && `#${p.storeNumber}`].filter(Boolean).join(' ');
  $('store-title').textContent = name || 'Store Day Tracker';
  $('store-sub').textContent = p.managerName ? `${p.managerName} · daily transactions` : 'Daily transactions & staffing';
  const sample = t.is_sample();
  if (sync.role === 'rm') {
    // Regional managers don't run a store log: no demo nags.
    $('store-title').textContent = `Region ${sync.region}`;
    $('store-sub').textContent = `${sync.name} · view only`;
    $('mode-badge').className = 'pill live';
    $('mode-badge').textContent = 'RM';
    $('sample-banner').classList.add('hidden');
    return;
  }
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
  const staffDue = J(t.team_view('')).reminders.filter((r) => r.state === 'overdue' || r.state === 'today');
  $('due-card').classList.toggle('hidden', due.length + staffDue.length === 0);
  $('due-list').innerHTML = due.map(todoItemHtml).join('') + staffDue.map(reminderItemHtml).join('');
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
  renderSync();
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
  document.body.classList.toggle('counting', tab === 'count' && ui.cntScreen === 'run');
  window.scrollTo({ top: 0 });
  if (tab === 'trends') renderChart(); // width depends on the now-visible container
  if (tab === 'region' && !region) loadRegion();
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

  // Region sync
  $('sync-form').addEventListener('submit', (e) => {
    e.preventDefault();
    connectSync($('sync-server').value, $('sync-code').value);
  });
  $('btn-sync-now').addEventListener('click', () => syncNow(true));
  $('btn-sync-restore').addEventListener('click', () => restoreFromServer(true));
  $('btn-sync-disconnect').addEventListener('click', async () => {
    if (!(await ask('Disconnect this phone from the sync server? Data on the phone stays. You can reconnect with the same code.', { ok: 'Disconnect' }))) return;
    const server = sync.server;
    for (const k of Object.keys(sync)) delete sync[k];
    sync.server = server; // keep the address handy for reconnecting
    saveSync();
    region = null;
    if (ui.tab === 'region') go('more');
    renderSync();
    $('sync-server').value = server || '';
    $('sync-code').value = '';
  });
  $('btn-region-refresh').addEventListener('click', loadRegion);
  $('region-sort').addEventListener('change', renderRegion);
  $('region-stores').addEventListener('click', (e) => {
    const card = e.target.closest('[data-store]');
    if (!card) return;
    const id = Number(card.dataset.store);
    regionOpen.has(id) ? regionOpen.delete(id) : regionOpen.add(id);
    card.classList.toggle('open');
  });
  window.addEventListener('online', () => scheduleSync(500));
  window.addEventListener('hashchange', handleConnectLink);

  // Staff: checklist
  $('chk-date').addEventListener('change', renderStaff);
  $('chk-prev').addEventListener('click', () => {
    $('chk-date').value = shiftIso($('chk-date').value || todayIso(), -1);
    renderStaff();
  });
  $('chk-next').addEventListener('click', () => {
    const next = shiftIso($('chk-date').value || todayIso(), 1);
    if (next > todayIso()) return toast("Can't check off future days.", 'info');
    $('chk-date').value = next;
    renderStaff();
  });
  $('chk-list').addEventListener('click', async (e) => {
    const row = e.target.closest('[data-duty]');
    if (!row) return;
    const day = $('chk-date').value || todayIso();
    const r = ui.team.checklist.find((x) => x.duty.id === row.dataset.duty);
    if (!r) return;
    if (r.doneBy != null) {
      mutate(() => t.team_uncheck(day, r.duty.id));
      return;
    }
    const who = await pickWho(r.duty.title);
    if (who === null) return;
    mutate(() => t.team_check(day, r.duty.id, who));
  });
  $('duty-editor').addEventListener('input', (e) => {
    const i = e.target.dataset.dutyI;
    if (i !== undefined) ui.dutyDraft[Number(i)][e.target.dataset.f] = e.target.value;
  });
  $('duty-editor').addEventListener('change', (e) => {
    const i = e.target.dataset.dutyI;
    if (i !== undefined) ui.dutyDraft[Number(i)][e.target.dataset.f] = e.target.value;
  });
  $('duty-editor').addEventListener('click', (e) => {
    const b = e.target.closest('[data-duty-del]');
    if (!b) return;
    ui.dutyDraft.splice(Number(b.dataset.dutyDel), 1);
    renderDutyEditor();
  });
  $('btn-duty-add').addEventListener('click', () => {
    ui.dutyDraft.push({ id: newId('duty'), title: '', shift: 'Closing' });
    renderDutyEditor();
    $('duty-editor').querySelector(`[data-duty-i="${ui.dutyDraft.length - 1}"][data-f="title"]`)?.focus();
  });
  $('btn-duty-save').addEventListener('click', () => {
    const draft = ui.dutyDraft.map((d) => ({ ...d, id: d.id || newId('duty') }));
    if (mutate(() => t.team_set_duties(JSON.stringify(draft))) === undefined) return;
    $('duty-details').open = false;
    ui.dutyDraft = null;
    renderStaff();
    toast('Duties saved.', 'success');
  });

  // Staff: reminders (also shown on Today when due)
  $('rem-form').addEventListener('submit', (e) => {
    e.preventDefault();
    const payload = { id: ui.editingRemId || '', title: $('rem-title').value, employeeId: $('rem-emp').value, due: $('rem-due').value };
    if (!payload.due) return toast('Pick a due date.', 'warning');
    const editing = !!ui.editingRemId;
    if (mutate(() => t.team_upsert_reminder(JSON.stringify(payload), newId('rem'))) === undefined) return;
    resetRemForm();
    toast(editing ? 'Reminder updated.' : 'Reminder added.', 'success');
  });
  $('btn-rem-cancel').addEventListener('click', resetRemForm);
  $('btn-rem-clear').addEventListener('click', () => {
    const n = mutate(() => t.team_clear_done_reminders());
    toast(n ? `Cleared ${n} finished reminder${n === 1 ? '' : 's'}.` : 'No finished reminders.', 'info');
  });
  document.body.addEventListener('click', async (e) => {
    const b = e.target.closest('[data-rem-toggle],[data-rem-edit],[data-rem-del],[data-emp-edit],[data-emp-del]');
    if (!b) return;
    const d = b.dataset;
    if (d.remToggle) mutate(() => t.team_toggle_reminder(d.remToggle));
    else if (d.remDel) mutate(() => t.team_delete_reminder(d.remDel));
    else if (d.remEdit) {
      const r = J(t.team_view('')).reminders.find((x) => x.id === d.remEdit);
      if (!r) return;
      go('staff');
      ui.editingRemId = r.id;
      $('rem-title').value = r.title;
      $('rem-emp').value = r.employeeId;
      $('rem-due').value = r.due;
      $('btn-rem-submit').textContent = 'Save reminder';
      $('btn-rem-cancel').classList.remove('hidden');
      $('rem-title').focus();
    } else if (d.empEdit) {
      const emp = ui.team.employees.find((x) => x.id === d.empEdit);
      if (!emp) return;
      ui.editingEmpId = emp.id;
      $('emp-name').value = emp.name;
      $('emp-role').value = emp.role;
      $('emp-phone').value = emp.phone;
      $('emp-start').value = emp.startDate || '';
      $('emp-notes').value = emp.notes;
      $('emp-summary').textContent = `Editing ${emp.name}`;
      $('emp-details').open = true;
      $('emp-name').focus();
    } else if (d.empDel) {
      const emp = ui.team.employees.find((x) => x.id === d.empDel);
      if (await ask(`Remove ${emp?.name || 'this employee'}? Their open reminders are deleted too. Past checklist entries stay.`, { ok: 'Remove', danger: true }))
        mutate(() => t.team_remove_employee(d.empDel));
    }
  });

  // Staff: employees
  $('emp-form').addEventListener('submit', (e) => {
    e.preventDefault();
    const payload = {
      id: ui.editingEmpId || '',
      name: $('emp-name').value,
      role: $('emp-role').value,
      phone: $('emp-phone').value,
      startDate: $('emp-start').value,
      notes: $('emp-notes').value,
    };
    const editing = !!ui.editingEmpId;
    if (mutate(() => t.team_upsert_employee(JSON.stringify(payload), newId('emp'))) === undefined) return;
    resetEmpForm();
    toast(editing ? 'Employee updated.' : 'Employee added.', 'success');
  });
  $('btn-emp-cancel').addEventListener('click', resetEmpForm);

  // Cigarette count
  $('btn-cnt-start').addEventListener('click', () => {
    cmut(() => t.count_start());
    setCountScreen('run');
    renderCount();
  });
  $('cnt-pause').addEventListener('click', () => {
    setCountScreen('home');
    toast('Count paused. Tap Resume count to continue.', 'info');
  });
  // pointerdown = instant response on phones (no 300ms click delay, no double-fire)
  $('cnt-keypad').addEventListener('pointerdown', (e) => {
    const b = e.target.closest('button[data-k]');
    if (!b) return;
    e.preventDefault();
    cntKey(b.dataset.k);
  });
  const fast = (id, fn) =>
    $(id).addEventListener('pointerdown', (e) => {
      e.preventDefault();
      if (!$(id).disabled) fn();
    });
  fast('cnt-zero', () => cmut(() => t.count_enter(0)));
  fast('cnt-back', () => cmut(() => t.count_back()));
  $('cnt-done').addEventListener('click', cntDonePhase);
  $('btn-cnt-copy').addEventListener('click', () => cntCopy(ui.cntSummaryId));
  $('btn-cnt-share').addEventListener('click', () => cntShare(ui.cntSummaryId));
  $('btn-cnt-finish').addEventListener('click', () => {
    setCountScreen('home');
    renderAll();
  });
  $('count-history').addEventListener('click', async (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    const d = b.dataset;
    if (d.cntCopy) cntCopy(d.cntCopy);
    else if (d.cntShare) cntShare(d.cntShare);
    else if (d.cntReopen) {
      if (await ask('Reopen this count to add or fix rows? It continues from the last section.', { ok: 'Reopen' })) {
        if (cmut(() => t.count_reopen(d.cntReopen)) !== undefined) {
          setCountScreen('run');
          renderCount();
        }
      }
    } else if (d.cntDel) {
      if (await ask('Delete this count from history?', { ok: 'Delete', danger: true })) cmut(() => t.count_delete(d.cntDel));
    }
  });
  // Section editor
  $('phase-editor').addEventListener('input', (e) => {
    const i = e.target.dataset.ph;
    if (i === undefined) return;
    ui.phaseDraft[Number(i)][e.target.dataset.f] = e.target.value;
  });
  $('phase-editor').addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    if (b.dataset.phMove) {
      const [i, dir] = b.dataset.phMove.split(':').map(Number);
      const l = ui.phaseDraft;
      [l[i], l[i + dir]] = [l[i + dir], l[i]];
    } else if (b.dataset.phDel !== undefined) {
      ui.phaseDraft.splice(Number(b.dataset.phDel), 1);
    }
    renderPhaseEditor();
  });
  $('btn-phase-add').addEventListener('click', () => {
    ui.phaseDraft.push({ name: '', unit: 'packs', mult: 1 });
    renderPhaseEditor();
    $('phase-editor').querySelector(`[data-ph="${ui.phaseDraft.length - 1}"][data-f="name"]`)?.focus();
  });
  $('btn-phase-save').addEventListener('click', () => {
    const draft = ui.phaseDraft.map((p) => ({ ...p, mult: Number(p.mult) }));
    if (cmut(() => t.count_set_phases(JSON.stringify(draft))) === undefined) return;
    $('phase-details').open = false;
    ui.phaseDraft = null;
    renderCount();
    toast('Sections saved. They apply to your next count.', 'success');
  });
  // Hardware / Bluetooth keyboard while counting
  document.addEventListener('keydown', (e) => {
    if (ui.tab !== 'count' || ui.cntScreen !== 'run' || e.target.closest?.('input,textarea,select')) return;
    if (e.key >= '0' && e.key <= '9') cntKey(e.key);
    else if (e.key === 'Backspace') cntKey('B');
    else if (e.key === 'Enter') cntKey('N');
    else if (e.key === 'Escape') cntKey('C');
    else return;
    e.preventDefault();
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
        `Imported ${report.entries} days${report.events ? `, ${report.events} events` : ''}${report.todos ? `, ${report.todos} tasks` : ''}${report.counts ? `, ${report.counts} cig counts` : ''}.`,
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
    if (!t.is_sample() && !(await ask('Delete ALL days, tasks, repeating events and cigarette counts on this phone? Your store profile and count sections are kept. This cannot be undone, so share a backup first if unsure.', { ok: 'Delete everything', danger: true }))) return;
    mutate(() => t.clear_all());
    setCountScreen('home');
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
    if (sync.role === 'store') scheduleSync(1500);
    if (sync.role === 'rm' && ui.tab === 'region' && (!region || Date.now() - Date.parse(region.generatedAt) > 5 * 60000)) loadRegion();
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
  renderSync();
  if (!sync.code && sync.server) $('sync-server').value = sync.server;
  if (!handleConnectLink()) {
    const start = location.hash.slice(1);
    // Stores open on the cig count; DM phones only have Region + More.
    const tabs = sync.role === 'rm' ? ['region', 'more'] : ['count', 'today', 'staff', 'trends', 'log', 'tasks', 'more'];
    go(tabs.includes(start) ? start : tabs[0]);
  }
  if (note) toast(note, 'info');
  if (sync.role === 'store') scheduleSync(1500);
  if (sync.role === 'rm') loadRegion();

  requestPersistence();
  registerServiceWorker();
}

boot().catch((e) => {
  console.error(e);
  const el = $('boot-error');
  el.classList.remove('hidden');
  el.innerHTML = `<h2>Could not start the tracker</h2><p>${esc(e?.message || e)}</p><p class="muted">Try reloading. If it keeps happening, your browser may be too old to run this app.</p>`;
});
