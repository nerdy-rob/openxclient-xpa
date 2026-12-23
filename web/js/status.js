// System Status: the recording servers with their storage and their cameras as live pictures.
// The pages of one camera and of one hardware are in device.js.
// The service collects these figures only while somebody asks, so both pages ask every 5 seconds
// while they are on screen and stop when the tab is hidden or the page is left.
import { h, fill, icon, bytes, bitrate, byNameOf, debounce, kept, keep, morph, plural, pool, toast, when, findToggle } from './util.js';
import { get, post } from './api.js';
import { S, onReset, can } from './state.js';
import { pager, menuAt, shareBar } from './ui.js';
import { go, view } from './nav.js';
import { deviceLicences } from './licenses.js';
import { liveTiles, openLive, stateWord, asShown, setStarting } from './live.js';

export const EVERY = 5000;

// ---------- what the tree shows under "System Status": the last snapshot a page here has seen

let last = null;
let sign = '';
let changed = () => {};
/** The last answer of api/status/system, or null before a status page was opened. The tree never asks by itself. */
export const lastStatus = () => last;
/** Called when the recording servers, their names or their trouble changed. */
export function whenRecordersChange(fn) { changed = fn; }

/** A word on what is wrong with a recording server, or nothing. */
export function trouble(r) {
  if (!r.enabled) return '';
  if (!r.ok) return 'not connected';
  if ((r.storages || []).some((s) => s.available === false)) return 'storage missing';
  if ((r.storages || []).some((s) => s.level === 'bad')) return 'storage full';
  return '';
}

let cameras = new Map(); // recording server id -> its cameras, as the tree last read them
let hardware = new Map(); // recording server id -> its hardware (id, name, enabled, address, model, cameraIds)
let byCamera = new Map(); // camera id -> its row, over all recording servers
let byHardware = new Map();
let camSign = '';
/** The cameras of a recording server as the tree last read them (name, state, reason). */
export const camerasIn = (recorderId) => cameras.get(recorderId) || [];
/** The hardware of a recording server as the tree last read it, each with the ids of its cameras. */
export const hardwareIn = (recorderId) => hardware.get(recorderId) || [];
/** One camera as the tree last read it, or nothing. */
export const cameraById = (id) => byCamera.get(id);
/** One hardware as the tree last read it, or nothing. */
export const hardwareById = (id) => byHardware.get(id);
/** Reads the tree's recording servers, hardware and cameras again now, after something was renamed or switched. */
export const rereadTree = () => readTree().catch(() => { /* the next round shows it */ });

function remember(snapshot) {
  // Recording servers and their storages by name, as every list is (util.js).
  snapshot.recorders?.sort(byNameOf);
  for (const r of snapshot.recorders || []) r.storages?.sort(byNameOf);
  last = snapshot;
  const now = JSON.stringify((snapshot.recorders || []).map((r) => [r.id, r.name, trouble(r)]));
  if (now === sign) return;
  sign = now;
  changed();
}

let treeAsked = 0;
/**
 * Reads the recording servers, their hardware and their cameras for the tree: once at the start and then every
 * 30 s while the tab is shown. Answers the milliseconds until the next reading. The last reading that was
 * started counts: an older one that answers late changes nothing.
 */
async function readTree() {
  const mine = ++treeAsked;
  const s = await get('status/system');
  if (mine !== treeAsked) return 30000; // a later reading was started: that one counts
  remember(s);
  if (!s.ready) return 2000;
  const rows = [];
  for (let page = 0; page < 25; page++) { // 5000 cameras: more are not put into a tree
    const r = await get(`status/devices?page=${page}&take=200&sort=name`);
    rows.push(...r.rows);
    if (rows.length >= r.total || !r.rows.length) break;
  }
  const hw = (await get('status/hardware')).rows || []; // out of the same snapshot: no request to Milestone
  if (mine !== treeAsked) return 30000;
  const now = JSON.stringify([rows.map((c) => [c.id, c.name, c.recorderId, c.state, c.recording]), hw.map((x) => [x.id, x.name, x.recorderId, x.enabled, x.address, x.cameraIds])]);
  if (now !== camSign) {
    camSign = now;
    const group = (list) => { const by = new Map(); for (const x of list) { if (!by.has(x.recorderId)) by.set(x.recorderId, []); by.get(x.recorderId).push(x); } return by; };
    cameras = group(rows);
    hardware = group(hw);
    byCamera = new Map(rows.map((c) => [c.id, c]));
    byHardware = new Map(hw.map((x) => [x.id, x]));
    changed();
  }
  return 30000;
}

// ---------- what was just added or enabled: followed until its recording server runs it
//
// Milestone needs some seconds to start a camera. Until then the lists still say "disabled" or
// "not running": such a camera is shown as starting instead (live.js), and asked about every
// three seconds, for a minute at most. It ends when the recording server runs it, or with the
// reason it gives for not doing so.

const START_EVERY = 3000;
const START_FOR = 60000;
const START_SETTLED = 12000; // a reason that stood this long is the reason
const coming = new Map(); // camera id -> { name, hardware, since, why, whySince }
let comingTimer = null;
let resting = false; // the Viewing mode shows, or nobody is signed in: nothing is asked
const followSoon = (ms) => { clearTimeout(comingTimer); if (coming.size && !resting) comingTimer = setTimeout(followComing, ms); };
/** Whether one of the cameras of a hardware is being started, or the hardware itself was just added. */
export const hardwareStarting = (id) => [...coming.values()].some((c) => c.hardware === id);

/** Follows cameras ({ id, name, hardware }) that were just added or enabled until they run. */
export function starting(list) {
  for (const c of list) {
    if (!c?.id) continue;
    coming.set(c.id, { name: c.name || '', hardware: c.hardware || '', since: Date.now(), why: '', whySince: 0 });
    setStarting(c.id, true);
  }
  changed();
  followSoon(1500);
}
/** Ends the following of cameras that were switched off again. */
export function notStarting(ids) {
  for (const id of ids) { coming.delete(id); setStarting(id, false); }
  changed();
}
/**
 * Reads the tree again until `shows()` holds: what was just changed in Milestone is in the tree
 * then. Tried for some 20 seconds; answers whether it came to hold.
 */
export async function treeShows(shows) {
  for (let i = 0; i < 12; i++) {
    try { await post('status/refresh'); } catch { /* the reading below says what there is */ }
    await rereadTree();
    if (shows()) return true;
    await new Promise((r) => { setTimeout(r, 1500); });
  }
  return false;
}
/** The cameras of a hardware that are switched on themselves: what starts when the hardware is enabled. */
export const startingHardware = (id) => starting((byHardware.get(id)?.cameraIds || []).map((cid) => byCamera.get(cid)).filter((c) => c && c.enabled !== false).map((c) => ({ id: c.id, name: c.name, hardware: id })));

async function followComing() {
  const ended = []; // [name, reason] of what did not come to run
  await pool([...coming.keys()], 4, async (id) => {
    const c = coming.get(id);
    let r = null;
    try { r = await get(`status/devices/${encodeURIComponent(id)}?fresh=1`); } catch { /* not known yet, or the service is away: asked again */ }
    if (!coming.has(id)) return;
    const now = Date.now();
    if (r) {
      const had = byCamera.get(id);
      if (had) Object.assign(had, r); // the tree shows what was just read
      const why = r.state === 'offline' && !/^Not (running|started$)/.test(r.reason || '') ? r.reason || 'Offline' : '';
      if (why !== c.why) { c.why = why; c.whySince = now; }
    }
    const over = now - c.since > START_FOR;
    const done = r && (r.state === 'online' || r.state === 'unlicensed' || (c.why && now - c.whySince >= START_SETTLED));
    if (!done && !over) return;
    coming.delete(id);
    setStarting(id, false);
    if (r?.state !== 'online') ended.push([c.name || r?.name || 'A camera', r?.state === 'unlicensed' ? 'not licensed' : r?.state === 'disabled' ? (r.reason || 'disabled').toLowerCase() : (r?.reason || 'the recording server does not report it')]);
  });
  if (ended.length) {
    const reasons = [...new Set(ended.map(([, why]) => why))];
    toast(ended.length === 1 ? `“${ended[0][0]}” did not start: ${ended[0][1]}.` : `${plural(ended.length, 'camera')} did not start: ${reasons.join('; ')}.`, { kind: 'warn' });
    rereadTree();
  }
  changed();
  followSoon(START_EVERY);
}

let treeTimer = null;
let treeWatch = 0; // grows with every start and stop: a round of an earlier watch ends
/** Starts keeping the tree's recording servers and cameras current. Safe to call again. */
export function watchTree() {
  clearTimeout(treeTimer);
  resting = false;
  followSoon(1500); // cameras that were being started when the watch ended
  const mine = ++treeWatch;
  const round = async () => {
    let wait = 30000;
    if (!document.hidden) { try { wait = await readTree(); } catch { /* asked again later */ } }
    if (mine === treeWatch) treeTimer = setTimeout(round, wait);
  };
  round();
}
/** Ends it: while the Viewing mode is on the screen, and when nobody is signed in. What was read stays. */
export function stopTree() {
  resting = true;
  treeWatch++;
  treeAsked++;
  clearTimeout(treeTimer);
  clearTimeout(comingTimer);
}
onReset(() => {
  stopTree();
  last = null; sign = ''; camSign = '';
  cameras = new Map(); hardware = new Map(); byCamera = new Map(); byHardware = new Map();
  for (const id of coming.keys()) setStarting(id, false);
  coming.clear();
});

/**
 * Calls `job` now and then every 5 s (or after the milliseconds it answers), as long as the page
 * is in the document and the tab is shown. `now()` asks at once, for a filter that changed.
 */
export function poll(main, job) {
  let timer = null;
  let over = false;
  const stop = () => { over = true; clearTimeout(timer); document.removeEventListener('visibilitychange', shown); };
  const round = async () => {
    clearTimeout(timer);
    if (over) return;
    if (!main.isConnected) { stop(); return; }
    if (document.hidden) return; // shown() begins again
    let wait = EVERY;
    try { wait = (await job()) || EVERY; } catch { /* the job says what went wrong */ }
    clearTimeout(timer);
    if (!main.isConnected) stop();
    else if (!over) timer = setTimeout(round, wait);
  };
  const shown = () => { if (!main.isConnected) stop(); else if (!document.hidden) round(); };
  document.addEventListener('visibilitychange', shown);
  round();
  return { now: round, stop };
}

const settled = new WeakMap(); // box -> what settle() put there last
/** Puts `kids` into `box` only when they differ from what is there: no flicker every 5 s, the focus stays. */
export function settle(box, ...kids) {
  const next = h('div', {}, kids);
  const now = next.innerHTML;
  if (now === settled.get(box)) return;
  settled.set(box, now);
  // Keyboard focus on a row or button stays where it was: found again by its data attributes.
  const was = box.contains(document.activeElement) ? document.activeElement : null;
  const marks = (el) => [...el.attributes].filter((x) => x.name.startsWith('data-') && x.name !== 'data-tip').map((x) => `[${x.name}="${CSS.escape(x.value)}"]`).join('');
  // A button inside a row (move up, move down) is found inside that row.
  const row = was?.parentElement?.closest('[data-id], [data-server]');
  const mark = was && marks(was) ? `${row && box.contains(row) ? `${row.localName}${marks(row)} ` : ''}${was.localName}${marks(was)}` : '';
  box.replaceChildren(...next.childNodes);
  if (mark) box.querySelector(mark)?.focus({ preventScroll: true });
}

/** A banner that says a sentence, or hides when there is none. */
export function tell(banner, text) {
  (banner.querySelector('.ak-bt') || banner).textContent = text || '';
  banner.hidden = !text;
}

// ---------- pieces both pages show

export const keeps = (minutes) => (minutes >= 2880 ? `${Math.round(minutes / 1440)} days` : minutes >= 120 ? `${Math.round(minutes / 60)} hours` : `${minutes} minutes`);

function sourceBanners(s) {
  const names = { inventory: 'The list of cameras', token: 'The login for the recording servers' };
  return Object.entries(s.sources || {}).filter(([, v]) => v && v.ok === false).map(([k, v]) => h('ak-banner', { kind: 'bad' }, v.error || `${names[k] || k} could not be read from Milestone.`));
}

/** The cameras as a table, for those who want the figures. A press on a row opens the camera large. */
function deviceTable(withRecorder) {
  const table = h('ak-table', { density: 'compact', empty: 'No camera matches', label: 'Cameras', selectable: true, class: 'devices' });
  table.columns = [
    { key: 'name', label: 'Camera', width: '18%' },
    { key: 'state', label: 'State', width: '104px', render: (row) => stateWord(row) },
    { key: 'reason', label: 'Why', render: (row) => { const why = row.state === 'online' ? '' : asShown(row).reason || ''; return /^disabled$/i.test(why) ? '' : h('span', { 'data-tip': why || null }, why); } },
    // Over all recording servers the server takes the place of codec and frame rate.
    withRecorder ? { key: 'recorderName', label: 'Recording server', width: '18%' } : null,
    { key: 'width', label: 'Resolution', width: '92px', format: (v, row) => (row.width && row.height ? `${row.width} × ${row.height}` : '') },
    withRecorder ? null : { key: 'codec', label: 'Codec', width: '52px', format: (v) => (/^unknown$/i.test(v || '') ? '' : v || '') },
    withRecorder ? null : { key: 'fps', label: 'fps', width: '36px', align: 'end', format: (v) => (v ? Math.round(v * 10) / 10 : '') },
    { key: 'bytesPerSecond', label: 'Bitrate', width: '84px', align: 'end', format: (v) => (v ? bitrate(v) : '') },
    { key: 'recording', label: 'Recording', width: '88px', render: (row) => (row.recording ? h('span', { class: 'rec-on' }, 'Recording') : '') },
  ].filter(Boolean);
  table.addEventListener('rowclick', (e) => openLive(e.detail));
  return table;
}

// ---------- the whole system: the Overview
//
// One measure, a head line and two bands: four figures of one anatomy, and the detail in two columns.
// There is no list of what is wrong: each figure, the row of a recording server and of its storage,
// the cameras by state and the warning rows say it where it belongs. What is pressed says where it leads in `data-act` ("go:<page>" or "cams:<state>"), and one
// listener of the page hears it: so new figures are written into the rows that are there (`morph`)
// and nothing is built again under the pointer or the focus.

const NUM = new Intl.NumberFormat();
const ONE = new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 });
const n = (v) => NUM.format(v ?? 0);
const ICON = { ok: 'check', warn: 'warn', bad: 'warn', off: 'pause', idle: 'info' };
const mark = (name, tone = '') => icon(name, `ov-i${tone ? ` is-${tone}` : ''}`);
const chevron = () => icon('chevron', 'ov-i ov-go');

/** One of the four figures: label with icon, number with unit, meter, one line with the icon of its state. */
const figure = (act, icon, label, value, unit, bar, tone, note, tip) => h('button', { class: 'ov-fig', type: 'button', dataset: { act } },
  h('span', { class: 'ov-label' }, mark(icon), label),
  h('span', { class: 'ov-num' }, h('b', {}, value), unit ? h('span', {}, unit) : null),
  bar,
  h('span', { class: 'ov-note', 'data-tip': tip || null }, mark(ICON[tone], tone), h('span', {}, note)));

/** A row of a list: an icon or none, what it is, a number or none; a button when it leads somewhere. */
const line = (act, icon, text, value = null, cls = '') => h(act ? 'button' : 'div', { class: `ov-row${cls ? ` ${cls}` : ''}`, type: act ? 'button' : null, dataset: act ? { act } : null },
  icon, h('span', { class: 'ov-what' }, text), value === null ? null : h('span', { class: 'ov-val' }, value), act ? chevron() : null);

const card = (title, more, ...kids) => h('section', { class: 'ov-card' },
  h('header', {}, h('h3', {}, title), more ? h('button', { class: 'ov-more', type: 'button', dataset: { act: more[0] } }, more[1]) : null), ...kids);

/** The storage that matters most of a list: one that is gone, else the fullest that has figures. */
const worst = (list) => list.find((x) => x.available === false) || list.filter((x) => x.percent !== null && x.percent !== undefined).sort((a, b) => b.percent - a.percent)[0] || null;

function cameraFigure(c) {
  const [total, off, gone, bare, unknown, norec] = [c.cameras ?? 0, c.disabled ?? 0, c.offline ?? 0, c.unlicensed ?? 0, c.unknown ?? 0, c.recordingOff ?? 0];
  const wrong = [gone ? `${n(gone)} offline` : null, bare ? `${n(bare)} not licensed` : null, norec ? `${n(norec)} with recording off` : null].filter(Boolean);
  const note = !total ? 'Milestone lists no cameras' : [...(wrong.length ? wrong : total > off ? ['All online'] : []), `${n(off)} disabled`].join(' · ');
  return figure('cams:', 'cctv', 'Cameras online', n(c.online), `of ${n(total - off)} enabled`,
    shareBar([[c.online ?? 0, 'ok', 'Online'], [gone, 'bad', 'Offline'], [bare, 'warn', 'Not licensed'], [unknown, 'off', 'Unknown']]), !total ? 'idle' : wrong.length ? 'warn' : 'ok', note, note);
}

function recorderFigure(recorders) {
  const ok = recorders.filter((r) => r.ok).length;
  const off = recorders.filter((r) => !r.enabled).length;
  const down = recorders.length - ok - off;
  const traffic = recorders.reduce((sum, r) => sum + (r.bytesPerSecond || 0), 0);
  const note = !recorders.length ? 'Milestone lists no recording servers'
    : [down ? `${n(down)} not connected` : traffic ? `${bitrate(traffic)} of video` : ok ? 'All connected' : null, off ? `${n(off)} disabled` : null].filter(Boolean).join(' · ');
  return figure('go:recorders', 'server', 'Recording servers', n(ok), `of ${n(recorders.length)} connected`,
    shareBar([[ok, 'ok', 'Connected'], [down, 'bad', 'Not connected'], [off, 'off', 'Disabled']]), !recorders.length ? 'idle' : down ? 'bad' : ok ? 'ok' : 'off', note, note);
}

function storageFigure(recorders) {
  const all = recorders.flatMap((r) => (r.storages || []).map((st) => ({ ...st, recorder: r.id })));
  const gone = all.filter((x) => x.available === false).length;
  const top = worst(all.filter((x) => x.available !== false));
  const label = all.length > 1 ? 'Fullest storage' : 'Storage';
  if (!top) return figure('go:recorders', 'database', label, '–', '', shareBar([]), gone ? 'bad' : 'idle', gone ? `${plural(gone, 'storage')} not available` : 'No figures yet');
  const full = all.filter((x) => x.available !== false && x.level !== 'ok').length;
  const note = gone ? `${plural(gone, 'storage')} of ${n(all.length)} not available` : full > 1 ? `${n(full)} of ${plural(all.length, 'storage')} nearly full` : `${bytes(top.free)} free · ${plural(all.length, 'storage')}`;
  return figure(`go:status/recorder:${top.recorder}`, 'database', label, ONE.format(top.percent), '% full',
    shareBar([[top.percent, top.level, 'Used', bytes(top.used)], [Math.max(0, 100 - top.percent), '', 'Free', bytes(top.free)]]), gone ? 'bad' : top.level, note, `${top.name}: ${note}`);
}

function licenceFigure(f) {
  if (!f?.known) return figure('go:licenses', 'tag', 'Device licences', '–', '', shareBar([]), 'idle', f ? 'Milestone gives no figures' : 'No figures yet');
  const free = f.free ?? 0;
  const wrong = [[f.graceExpired, 'grace period expired'], [f.notLicensed, 'without licence'], [f.inGrace, 'in grace period']].filter((x) => x[0] > 0).map((x) => `${n(x[0])} ${x[1]}`);
  const state = wrong.length ? wrong : [f.activated === f.used ? 'all activated' : `${n(f.activated)} activated`];
  const note = (f.total === null ? [...state, 'Milestone names no total'] : [`${n(free)} free`, ...state]).join(' · ');
  return figure('go:licenses', 'tag', 'Device licences', n(f.used), f.total === null ? 'in use' : `of ${n(f.total)} in use`,
    shareBar([[f.activated, 'ok', 'Activated'], [f.inGrace, 'warn', 'In grace period'], [f.graceExpired, 'bad', 'Grace period expired'], [f.total === null ? 0 : free, '', 'Free']]),
    f.state, note, [f.line, ...(f.warnings || []).map((w) => w.text)].filter(Boolean).join(' · '));
}

/** A storage in the row of its recording server: name and how long it keeps, how full, and the bar. */
function storageOf(st, others) {
  const gone = st.available === false;
  const none = gone || st.percent === null || st.percent === undefined;
  const about = [`${st.name}${st.archive ? ' (archive)' : ''}`, gone ? 'not available' : st.retainMinutes ? `keeps ${keeps(st.retainMinutes)}` : null, others ? `the fullest of ${n(others + 1)}` : null].filter(Boolean).join(' · ');
  return h('span', { class: 'ov-sto', 'data-tip': gone ? st.path || about : `${about} · ${bytes(st.free)} free of ${bytes(st.total)}` },
    h('small', {}, about), h('b', {}, st.level === 'ok' ? null : mark('warn', st.level), none ? '–' : `${ONE.format(st.percent)} %`),
    shareBar(none ? [] : [[st.percent, st.level === 'ok' ? 'fill' : st.level, 'Used', bytes(st.used)], [Math.max(0, 100 - st.percent), '', 'Free', bytes(st.free)]]));
}

/**
 * A recording server as rows of the table: one row each, with every storage of it that is gone or nearly
 * full (else the fullest one), and under a server that is not connected the reason the service has.
 */
function recorderRows(r) {
  const [tone, word, icon] = !r.enabled ? ['off', 'Disabled', 'pause'] : r.ok ? ['ok', 'Connected', 'check'] : ['bad', 'Not connected', 'warn'];
  const stos = r.storages || [];
  const wrong = stos.filter((x) => x.level !== 'ok');
  const top = worst(stos);
  const why = !r.ok && r.enabled ? r.error || (r.attach && r.connection ? `It says it is ${r.attach} / ${r.connection}, not Attached / Connected.` : '') : '';
  const cell = (cls, ...kids) => h('td', { class: cls || null, role: 'cell' }, kids);
  return [h('tr', { class: why ? 'has-why' : null, role: 'row' },
    cell('', h('button', { class: 'ov-server', type: 'button', dataset: { act: `go:status/recorder:${r.id}` } }, mark(icon, tone), h('span', { class: 'ov-two' }, h('strong', {}, r.name), h('small', {}, word)))),
    cell('num', h('span', { class: 'ov-two' }, `${n(r.camerasOnline)} online`, r.camerasOffline ? h('small', {}, `${n(r.camerasOffline)} offline`) : null)),
    cell('num ov-wide', r.ok && r.bytesPerSecond ? bitrate(r.bytesPerSecond) : '–'),
    cell('', wrong.length ? h('span', { class: 'ov-stos' }, wrong.map((x) => storageOf(x, 0))) : top ? storageOf(top, stos.length - 1) : h('span', { class: 'sec' }, '–')),
    cell('num ov-wide', r.version || '–')),
  why ? h('tr', { class: 'ov-why', role: 'row' }, cell('', h('span', {}, mark('warn', 'bad'), h('span', {}, why)))) : null];
}

/**
 * The alarms of the user as figures (`GET /api/alarms/figures`, read with their own login and kept a
 * minute): New, In progress and On hold open the alarm panel of the Viewing mode with that filter.
 */
function alarmCard(f, error) {
  if (error) return card('Alarms', null, h('div', { class: 'ov-calm' }, mark('info', 'idle'), error));
  const at = (x) => (f.more ? `${n(x)}+` : n(x));
  const tone = { 1: 'bad', 2: 'warn' };
  const prios = f.priorities || [];
  return card('Alarms', ['alarms:open', 'All alarms'],
    h('div', { class: 'ov-rows' },
      line('alarms:new', mark('bell', f.new ? 'warn' : 'ok'), 'New', at(f.new)),
      line('alarms:inprogress', mark('check', 'idle'), 'In progress', at(f.inProgress)),
      line('alarms:onhold', mark('pause', 'off'), 'On hold', at(f.onHold)),
      prios.length ? h('div', { class: 'ov-row ov-prio' }, h('span', { class: 'ov-what' }, 'Open by priority'), shareBar(prios.map((p) => [p.count, tone[p.level] || 'off', p.name || 'No priority']))) : null,
      line(null, mark('history', 'idle'), 'Raised in the last day', at(f.day), 'quiet'),
      line(null, mark('history', 'idle'), 'Raised in the last week', at(f.week), 'quiet'),
      f.oldestNew ? line('alarms:new', mark('clock', 'warn'), `Oldest new alarm from ${when(f.oldestNew)}`, null, 'quiet') : null));
}

const STATES = [['', 'All'], ['online', 'Online'], ['offline', 'Offline'], ['unlicensed', 'Not licensed'], ['disabled', 'Disabled'], ['notrecording', 'Not recording now'], ['recordingoff', 'Recording off']];

export function statusPage(main, { chrome, options }) {
  const notes = h('div', { class: 'status-box' });
  const body = h('div', {});
  const where = h('span', {});
  const asOf = h('span', {});
  const cams = h('div', { class: 'status-cams' });
  let alarms = null; // { figures, error, at }: read every 30 s at most, beside the status
  let list = null; // the cameras below, once a figure asked for them: { state, term, page, table, pages, asked }

  const camerasOf = (state) => {
    if (!list) {
      list = { state, term: '', page: 0, asked: 0, table: deviceTable(true), failed: h('ak-banner', { kind: 'bad', class: 'status-box', hidden: true }) };
      list.pages = pager((to) => { list.page = to; loadCameras(); });
      list.seg = h('ak-seg', { value: state, label: 'State' }, STATES.map(([v, t]) => h('option', { value: v }, t)));
      list.seg.addEventListener('change', (e) => { if (e.target === list.seg) { list.state = e.detail; list.page = 0; loadCameras(); } });
      const search = debounce(() => { if (list) { list.page = 0; loadCameras(); } }, 300);
      fill(cams,
        h('div', { class: 'caprow' }, h('span', { class: 'cap' }, 'Cameras'), h('button', { class: 'pill tiny', type: 'button', onclick: () => { list = null; fill(cams); } }, 'Hide')),
        h('div', { class: 'bar' }, list.seg, h('span', { class: 'bar-gap' }), list.pages.el, findToggle(h('ak-field', { type: 'search', placeholder: 'Search cameras…', oninput: (e) => { list.term = e.currentTarget.value; search(); } }), 'Search cameras')),
        list.failed, list.table);
    } else {
      list.state = state;
      list.page = 0;
      list.seg.value = state;
    }
    loadCameras().then(() => cams.scrollIntoView({ behavior: 'smooth', block: 'start' }));
  };

  async function loadCameras() {
    if (!list) return;
    const mine = ++list.asked;
    const at = list;
    try {
      const r = await get(`status/devices?state=${at.state}&q=${encodeURIComponent(at.term)}&page=${at.page}&take=50&sort=name`);
      if (list !== at || mine !== at.asked) return; // an older answer that came late
      tell(at.failed, '');
      at.table.rows = r.rows;
      at.pages.set(r);
    } catch (e) {
      if (list !== at || mine !== at.asked) return;
      tell(at.failed, e.message);
    }
  }

  // What is pressed says where it leads: the rows stay the same elements while their figures change.
  main.addEventListener('click', (e) => {
    const act = e.target.closest?.('[data-act]')?.dataset.act;
    if (!act) return;
    const to = act.slice(act.indexOf(':') + 1);
    if (act.startsWith('cams:')) camerasOf(to);
    else if (act.startsWith('alarms:')) { keep('oxc.alarms.filter', to); keep('oxc.view.panel', 'alarms'); view('alarms'); } else go(to);
  });

  /** The line above the bands: which Milestone this is, and of when the figures are. */
  function head(s) {
    const st = S.status || {};
    where.textContent = st.connected ? [st.server, st.version ? `XProtect ${st.version}` : null].filter(Boolean).join(' · ') : 'Milestone';
    asOf.textContent = s?.ready && when(s.at, 'time') ? `Updated ${when(s.at, 'time')}` : '';
  }

  function show(s) {
    remember(s);
    head(s);
    settle(notes, sourceBanners(s));
    if (!s.ready) {
      fill(body, h('ak-empty', { kind: 'loading', heading: 'Asking the recording servers' }));
      return 1000; // soon again
    }
    const c = s.counts || {};
    const recorders = s.recorders || [];
    const parts = [['online', 'Online', 'ok', 'check'], ['offline', 'Offline', 'bad', 'cameraoff'], ['unlicensed', 'Not licensed', 'warn', 'lock'], ['disabled', 'Disabled', 'off', 'pause'], ['unknown', 'Unknown', 'off', 'info']]
      .map(([key, label, tone, icon]) => ({ key, label, tone, icon, n: c[key] ?? 0 })).filter((x) => x.n || x.key !== 'unknown');
    // Not states of their own, so not in the bar: an online camera that records on motion is not recording most of the time,
    // and one whose switch "Recording" is off never records (a warning).
    const recording = [['notrecording', 'Online, not recording now', 'idle', 'info', c.notRecording ?? 0], ['recordingoff', 'Recording switched off', 'warn', 'warn', c.recordingOff ?? 0]]
      .filter((x) => x[4]).map(([key, label, tone, icon, count]) => ({ key, label, tone, icon, n: count }));
    // Users, roles and work schedules are for administrators: the others get the two cards of the system side by side.
    const people = S.admin ? options?.people?.() || null : null;
    const next = h('div', { class: `ov${people ? '' : ' solo'}` },
      h('section', { class: 'ov-card ov-figs' }, cameraFigure(c), recorderFigure(recorders), storageFigure(recorders), licenceFigure(deviceLicences(() => { if (last?.ready && main.isConnected) show(last); }))),
      h('div', { class: 'ov-cols' },
        h('div', { class: 'ov-stack' },
          card('Recording servers', ['go:recorders', 'All servers'],
            recorders.length ? h('table', { class: 'ov-table', role: 'table' },
              h('thead', { role: 'rowgroup' }, h('tr', { role: 'row' }, [['', 'Server'], ['num', 'Cameras'], ['num ov-wide', 'Bit rate'], ['', 'Storage'], ['num ov-wide', 'Version']].map(([cls, text]) => h('th', { class: cls || null, role: 'columnheader' }, text)))),
              h('tbody', { role: 'rowgroup' }, recorders.map(recorderRows))) : h('div', { class: 'ov-calm' }, mark('info', 'idle'), 'Milestone lists no recording servers.')),
          card('Cameras', ['go:dev:cameras', 'All cameras'],
            h('div', { class: 'ov-split' }, shareBar(parts.map((x) => [x.n, x.tone, x.label]))),
            h('div', { class: 'ov-legend' }, [...parts, ...recording].map((x) => h('button', { class: 'ov-key', type: 'button', dataset: { act: `cams:${x.key}` } }, h('span', {}, mark(x.icon, x.tone), x.label), h('b', {}, n(x.n)))))),
          alarms ? alarmCard(alarms.figures, alarms.error) : null),
        people ? h('div', { class: 'ov-stack ov-side' },
          card('Users and roles', null, h('div', { class: 'ov-rows' },
            line('go:users:basic', null, 'Users', n(people.users)), line('go:roles', null, 'Roles', n(people.roles)), line('go:groups', null, 'User groups', n(people.groups)),
            line('go:users:warnings', mark(people.warnings ? 'warn' : 'check', people.warnings ? 'warn' : 'ok'), people.warnings ? (people.warnings === 1 ? 'One user has a warning' : `${n(people.warnings)} users have a warning`) : 'No warnings'))),
          card('Work schedules', null, h('div', { class: 'ov-rows' },
            line('go:works', null, 'Schedules', n(people.schedules)), line('go:works', null, 'On shift now', n(people.onShift)), line('go:works', null, 'Deactivated by a schedule', n(people.deactivated)),
            line('go:works', mark('clock', 'idle'), people.next ? `Next change ${people.next}` : people.schedules ? 'No change ahead' : 'No work schedules yet', null, 'quiet')))) : null));
    const had = body.firstElementChild;
    if (had?.classList.contains('ov')) morph(had, next); else fill(body, next);
    return EVERY;
  }

  const failed = h('ak-banner', { kind: 'bad', class: 'status-box', hidden: true });

  // The page keeps itself current: it is read again every few seconds while it is shown (see poll).
  chrome({ title: 'Overview', icon: 'dashboard' });
  main.classList.add('ov-page');
  fill(main, failed, h('div', { class: 'ov-head' }, where, asOf), notes, body, cams);
  fill(body, h('ak-empty', { kind: 'loading', heading: 'Reading the status' }));
  head(null);
  if (options?.state !== undefined) camerasOf(options.state);
  const readAlarms = async () => {
    if (alarms && Date.now() - alarms.at < 30000) return;
    const at = Date.now();
    try { alarms = { figures: await get('alarms/figures'), error: '', at }; } catch (e) { alarms = { figures: null, error: e.message, at }; }
  };
  const loop = poll(main, async () => {
    loadCameras();
    await readAlarms();
    try {
      const s = await get('status/system');
      if (!main.isConnected) return EVERY;
      tell(failed, '');
      return show(s);
    } catch (e) {
      // What was shown stays; only a page that shows no figures yet says that there are none.
      if (!body.querySelector('.ov')) fill(body, h('ak-empty', { kind: 'error', heading: 'No status' }));
      tell(failed, e.message);
      return EVERY;
    }
  });
  return { update: () => { if (last && main.isConnected) show(last); else head(null); return true; }, stop: loop.stop }; // it reads its own data
}

// ---------- one recording server: its cameras as live tiles or as a list

const TILES = [4, 9, 16, 25, 36];
const FILTERS = [['', 'All'], ['online', 'Online'], ['problem', 'Problems']];

/**
 * Cameras as live tiles or as a list, with a filter, a search, pages and the choice of how many
 * tiles: what the page of a recording server, the page of all cameras and the page of a camera
 * group show. `rowsOf({ state, q, page, take })` answers { rows, total, page, take }; `none` says
 * that there are none. Several can be chosen: Ctrl toggles one, Shift takes the range, a plain
 * press opens the camera as ever, Escape clears. `o.menu(rows, { done })` gives what can be done
 * with the chosen ones (a menu on the right mouse button and under "Actions"); `o.del(rows)` is
 * what the Delete key does; `o.all` shows the recording server in the list.
 */
export function cameraWall(main, rowsOf, none = 'No cameras here', o = {}) {
  let filter = '';
  let term = '';
  let page = 0;
  let take = TILES.includes(Number(kept('oxc.status.tiles', 16))) ? Number(kept('oxc.status.tiles', 16)) : 16;
  let mode = kept('oxc.status.view', 'live') === 'list' ? 'list' : 'live';
  let asked = 0;
  let shown = []; // the rows on the page, in their order
  let anchor = ''; // where a range with Shift starts
  const picked = new Map(); // camera id: its row
  const tiles = new Map(); // camera id: its live view
  const failed = h('ak-banner', { kind: 'bad', class: 'status-box', hidden: true });
  const body = h('div', {});
  const grid = h('div', { class: 'live-grid' });
  const table = deviceTable(!!o.all);
  const pages = pager((to) => { page = to; load(); });
  pages.el.hidden = true;

  const clearTiles = () => {
    for (const v of tiles.values()) v.destroy();
    tiles.clear();
    grid.replaceChildren();
  };

  // ----- choosing several
  const selText = h('span', { class: 'grow' });
  const selBar = h('div', { class: 'selbar', hidden: true }, selText,
    o.menu ? h('button', { class: 'pill tiny primary', type: 'button', 'aria-haspopup': 'menu', onclick: (e) => { const r = e.currentTarget.getBoundingClientRect(); showMenu(r.left, r.bottom + 4); } }, 'Actions ⋯') : null,
    h('button', { class: 'pill tiny', type: 'button', onclick: () => choose([]) }, 'Clear'));
  function mark() {
    for (const [id, v] of tiles) v.el.classList.toggle('picked', picked.has(id));
    for (const tr of table.querySelectorAll('tbody tr[data-at]')) tr.classList.toggle('picked', picked.has(table.rows?.[Number(tr.dataset.at)]?.id));
    selBar.hidden = !picked.size;
    selText.textContent = `${plural(picked.size, 'camera')} selected`;
  }
  function choose(rows) { picked.clear(); for (const r of rows) picked.set(r.id, r); mark(); }
  /** A press with Ctrl or Shift on the camera `id`: answers whether it was one. */
  function press(e, id) {
    const row = shown.find((r) => r.id === id);
    if (!row || !(e.ctrlKey || e.metaKey || e.shiftKey)) { if (picked.size) choose([]); anchor = id; return false; }
    e.preventDefault();
    e.stopPropagation();
    const from = shown.findIndex((r) => r.id === anchor);
    if (e.shiftKey && from >= 0) {
      const [a, b] = [from, shown.indexOf(row)].sort((x, y) => x - y);
      for (const r of shown.slice(a, b + 1)) picked.set(r.id, r);
    } else if (picked.has(id)) picked.delete(id);
    else picked.set(id, row);
    if (!e.shiftKey) anchor = id;
    mark();
    return true;
  }
  const idOf = (el) => { const tile = el.closest?.('.live'); if (tile) return [...tiles].find(([, v]) => v.el === tile)?.[0] || ''; const tr = el.closest?.('tbody tr[data-at]'); return tr ? table.rows?.[Number(tr.dataset.at)]?.id || '' : ''; };
  let menuAsked = 0;
  async function showMenu(x, y) {
    if (!o.menu || !picked.size) return;
    const mine = ++menuAsked;
    const items = await o.menu([...picked.values()], { done: () => { choose([]); load(); } });
    if (mine === menuAsked) menuAt(x, y, items, picked.size === 1 ? [...picked.values()][0].name : `${plural(picked.size, 'camera')} selected`);
  }
  for (const el of [grid, table]) {
    // Before the tile or the row hears it: a press with Ctrl or Shift chooses and opens nothing.
    el.addEventListener('click', (e) => { const id = idOf(e.target); if (id) press(e, id); }, true);
    el.addEventListener('mousedown', (e) => { if (e.shiftKey && idOf(e.target)) e.preventDefault(); }); // a range of cameras, not of their text
    el.addEventListener('contextmenu', (e) => {
      const id = idOf(e.target);
      if (!id || !o.menu) return;
      e.preventDefault();
      if (!picked.has(id)) choose(shown.filter((r) => r.id === id)); // the menu is about what was pressed
      showMenu(e.clientX, e.clientY);
    });
  }
  const keys = (e) => {
    if (e.defaultPrevented) return; // the tree or a row had the key already
    if (!picked.size || document.querySelector('dialog[open]') || e.target.closest?.('input, textarea')) return;
    if (e.key === 'Escape') { e.preventDefault(); choose([]); }
    else if (e.key === 'Delete' && o.del) { e.preventDefault(); o.del([...picked.values()], { done: () => { choose([]); load(); } }); }
  };
  document.addEventListener('keydown', keys);

  /** The tiles follow the rows: one that stays keeps its picture and is only told its new state. */
  function showTiles(rows) {
    liveTiles({ tiles, grid, rows, columns: Math.sqrt(take), into: body });
  }

  function showRows(r) {
    pages.set(r);
    shown = r.rows;
    // What is chosen stays chosen while it is on the page, with its row as it is now.
    for (const id of [...picked.keys()]) { const now = shown.find((x) => x.id === id); if (now) picked.set(id, now); else picked.delete(id); }
    if (!r.rows.length) {
      clearTiles();
      fill(body, h('ak-empty', { heading: term || filter ? 'No camera matches' : none }));
    } else if (mode === 'live') showTiles(r.rows);
    else {
      clearTiles();
      table.rows = r.rows;
      if (!table.isConnected) fill(body, table);
    }
    mark();
  }

  async function load() {
    const mine = ++asked;
    const size = mode === 'live' ? take : 50;
    try {
      const r = await rowsOf({ state: filter, q: term, page, take: size });
      if (mine !== asked || !main.isConnected) return; // an older answer that came late
      // The last page emptied (cameras came back): show the one before.
      if (!r.rows.length && r.total > 0 && page > 0) { page = Math.max(0, Math.ceil(r.total / size) - 1); load(); return; }
      tell(failed, '');
      showRows(r);
    } catch (e) {
      if (mine !== asked || !main.isConnected) return;
      tell(failed, e.message);
      if (!body.querySelector('.live-grid, ak-table')) fill(body, h('ak-empty', { kind: 'error', heading: 'No cameras' }));
    }
  }

  const again = () => { page = 0; load(); };
  const filters = h('ak-seg', { value: filter, label: 'Cameras' }, FILTERS.map(([v, t]) => h('option', { value: v }, t)));
  filters.addEventListener('change', (e) => { if (e.target === filters) { filter = e.detail; again(); } });
  const find = debounce(again, 300);
  const search = h('ak-field', { type: 'search', placeholder: 'Search cameras…', oninput: (e) => { term = e.currentTarget.value.trim(); find(); } });
  const sizes = h('ak-seg', { value: String(take), label: 'Tiles on a page', 'data-tip': 'Tiles on a page', hidden: mode !== 'live' }, TILES.map((n) => h('option', { value: String(n) }, String(n))));
  sizes.addEventListener('change', (e) => {
    if (e.target !== sizes) return;
    // The camera at the top left stays on the page.
    const first = page * take;
    take = Number(e.detail);
    keep('oxc.status.tiles', take);
    page = Math.floor(first / take);
    load();
  });
  const modes = h('ak-seg', { value: mode, label: 'View' }, h('option', { value: 'live' }, 'Live'), h('option', { value: 'list' }, 'List'));
  modes.addEventListener('change', (e) => {
    if (e.target !== modes) return;
    const first = page * (mode === 'live' ? take : 50);
    mode = e.detail === 'list' ? 'list' : 'live';
    keep('oxc.status.view', mode);
    sizes.hidden = mode !== 'live';
    page = Math.floor(first / (mode === 'live' ? take : 50));
    load();
  });
  fill(body, h('ak-empty', { kind: 'loading', heading: 'Reading the cameras' }));
  // While cameras are chosen the bar of the selection lies over the filters: nothing below moves.
  return { bar: h('div', { class: 'wallhead' }, h('div', { class: 'bar live-bar' }, filters, h('span', { class: 'bar-gap' }), sizes, modes, pages.el, findToggle(search, 'Search cameras')), selBar), failed, body, load, stop: () => { document.removeEventListener('keydown', keys); clearTiles(); } };
}

/** What can be done with the cameras chosen on a wall: asked from devadmin.js when somebody opens the menu. */
const wallMenu = (rows, how) => import('./devadmin.js').then((m) => m.cameraBulkActions(rows, how));

/**
 * The page of a recording server: its cameras, and beside them its settings. `frame(left, id, o)`
 * (servers.js) puts the settings to the right of the cameras and answers { el, dirty, save };
 * `o.named(name)` is told a name that was changed there.
 */
export function recorderPage(main, { chrome, param, frame = null }) {
  const id = param;
  let titled = '';
  // What the Overview shows of a recording server (state, version, storage) is not repeated here: the page is its cameras.
  const head = h('div', { class: 'status-box' });
  const wall = cameraWall(main, ({ state, q, page, take }) => get(`status/devices?recorder=${encodeURIComponent(id)}&state=${state}&q=${encodeURIComponent(q)}&page=${page}&take=${take}&sort=name`), 'No cameras on this recording server', { menu: wallMenu });
  const load = wall.load;
  // The steps of adding a hardware are read only when somebody asks for them.
  const add = can('addHardware') ? h('button', { class: 'pill primary', type: 'button', onclick: () => import('./devadmin.js').then((m) => m.addHardware(id)) }, 'Add hardware') : null;

  const title = (name) => {
    if (name === titled) return;
    titled = name;
    chrome({ title: name, icon: 'server', actions: [add] });
  };

  function showSystem(s) {
    remember(s);
    const r = (s.recorders || []).find((x) => x.id === id);
    if (r) title(r.name);
    settle(head, sourceBanners(s), !r && s.ready ? h('ak-banner', { kind: 'warn' }, 'Milestone does not list this recording server any more.') : null,
      r && r.enabled && !r.ok ? h('ak-banner', { kind: 'bad' }, r.error || 'The recording server does not answer.') : null);
  }

  title(last?.recorders?.find((x) => x.id === id)?.name || 'Recording server');
  const side = frame?.(h('div', { class: 'rec-main' }, wall.bar, wall.failed, wall.body), id, { changed: () => loop?.now() });
  fill(main, head, side ? side.el : [wall.bar, wall.failed, wall.body]);
  const loop = poll(main, async () => {
    const cameras = load();
    try { const s = await get('status/system'); if (main.isConnected) showSystem(s); } catch { /* the list below says it */ }
    await cameras;
    return last && !last.ready ? 1000 : EVERY;
  });
  return { update: () => true, dirty: side?.dirty, save: side?.save, stop: () => { loop.stop(); wall.stop(); } };
}
