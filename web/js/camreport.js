// The camera report in the page: every camera the user may see as one table, with what the CSV file of
// the camera report holds (state, recording, picture, bit rate, the space its recordings use) and how long
// it was down in a span (`GET /api/status/downtime`, written by the service from its rounds, downtime.rs).
// A head sorts; a press on a row opens the camera's page. Read again every 30 s while it is in sight.

import { h, fill, icon, bytes, bitrate, debounce, kept, keep, findToggle, toast, when } from './util.js';
import { get, download } from './api.js';
import { working, keepFocus } from './ui.js';
import { go } from './nav.js';
import { poll, tell } from './status.js';
import { stateWord } from './live.js';

/** At most this many cameras are read: 50 pages of the most a page takes. */
const PAGES_AT_MOST = 50;
const TAKE = 200;
const SPANS = [['1', 'Last day'], ['7', 'Last week'], ['30', 'Last 30 days']];
const STATES = [['', 'All'], ['problem', 'Problems'], ['offline', 'Offline'], ['down', 'Was down'], ['notrecording', 'Not recording now'], ['recordingoff', 'Recording off']];
const RANK = { offline: 0, unlicensed: 1, unknown: 2, disabled: 3, online: 4 };

/** A span of milliseconds in words: "45 min", "3 h 10 min", "2 d 4 h". */
export function lasted(ms) {
  const m = Math.round((ms || 0) / 60000);
  if (m < 1) return ms > 0 ? 'Under a minute' : '';
  if (m < 60) return `${m} min`;
  const hours = Math.floor(m / 60);
  if (hours < 48) return `${hours} h${m % 60 ? ` ${m % 60} min` : ''}`;
  return `${Math.floor(hours / 24)} d${hours % 24 ? ` ${hours % 24} h` : ''}`;
}

/** Every camera, page by page: the service hands out at most 200 at once. */
async function allCameras() {
  const rows = [];
  for (let page = 0; page < PAGES_AT_MOST; page++) {
    const r = await get(`status/devices?take=${TAKE}&page=${page}&sort=name`);
    rows.push(...(r.rows || []));
    if (rows.length >= (r.total ?? 0) || !(r.rows || []).length) return { rows, ready: r.ready !== false, cut: false };
  }
  return { rows, ready: true, cut: true };
}

/** A camera with its downtime and the keys a head sorts by. */
function joined(row, down) {
  const d = down.get(row.id.toLowerCase());
  return { ...row, rank: RANK[row.state] ?? 5, used: row.usedBytes ?? -1, rate: row.bytesPerSecond ?? -1, pixels: (row.width || 0) * (row.height || 0), downMs: d?.downMs || 0, outages: d?.outages || 0, downNow: !!d?.downNow, longestMs: d?.longestMs || 0,
    rec: row.recordingOff ? 0 : row.recording ? 2 : 1 };
}

const fits = (r, state, term) => (!term || `${r.name} ${r.recorderName} ${r.hardwareName} ${r.address}`.toLowerCase().includes(term))
  && (!state || (state === 'problem' ? r.enabled && r.state !== 'online' : state === 'down' ? r.downMs > 0 : state === 'notrecording' ? r.state === 'online' && !r.recording && !r.recordingOff : state === 'recordingoff' ? r.recordingOff : r.state === state));

export function cameraReportPage(main, { chrome }) {
  let span = kept('oxc.camreport.span', '7');
  let state = '';
  let term = '';
  let all = [];
  let since = null;
  const failed = h('ak-banner', { kind: 'bad', class: 'status-box', hidden: true });
  const note = h('ak-banner', { kind: 'info', class: 'status-box', hidden: true });
  const table = h('ak-table', { density: 'compact', empty: 'No camera matches', label: 'Cameras', selectable: true, sort: kept('oxc.camreport.sort', 'name') });
  table.columns = [
    { key: 'name', label: 'Camera', sort: true, width: '16%' },
    { key: 'rank', label: 'State', sort: true, width: '110px', render: (r) => stateWord(r) },
    { key: 'recorderName', label: 'Recording server', sort: true, width: '13%' },
    { key: 'hardwareName', label: 'Hardware', sort: true, width: '13%' },
    { key: 'pixels', label: 'Resolution', sort: true, width: '92px', format: (v, r) => (r.width && r.height ? `${r.width} × ${r.height}` : '') },
    { key: 'fps', label: 'fps', sort: true, width: '44px', align: 'end', format: (v) => (v ? Math.round(v * 10) / 10 : '') },
    { key: 'rate', label: 'Bit rate', sort: true, width: '100px', align: 'end', format: (v) => (v > 0 ? bitrate(v) : '') },
    { key: 'used', label: 'Storage used', sort: true, width: '96px', align: 'end', format: (v) => (v >= 0 ? bytes(v) : '') },
    { key: 'rec', label: 'Recording', sort: true, width: '96px', render: (r) => (r.recordingOff ? h('span', { class: 'said is-warn' }, icon('warn'), 'Switched off') : r.recording ? h('span', { class: 'rec-on' }, 'Recording') : '') },
    { key: 'downMs', label: 'Downtime', sort: true, width: '104px', align: 'end', render: (r) => (r.downMs ? h('span', { 'data-tip': `${r.outages === 1 ? 'Down once' : `Down ${r.outages} times`}, the longest ${lasted(r.longestMs)}${r.downNow ? '; down now' : ''}` }, lasted(r.downMs)) : '') },
  ];
  table.addEventListener('sort', (e) => keep('oxc.camreport.sort', `${e.detail.descending ? '-' : ''}${e.detail.key}`));
  table.addEventListener('rowclick', (e) => { const r = e.detail; if (r?.recorderId) go(`status/recorder:${r.recorderId}/cam:${r.id}`); });

  const show = () => {
    const shown = all.filter((r) => fits(r, state, term));
    table.rows = shown;
    // The downtime goes back only to when the service began to follow it.
    const from = Date.now() - Number(span) * 86400000;
    tell(note, since && since > from ? `The service has followed the downtime since ${when(since)}.` : '');
  };

  const seg = (options, value, change, label) => {
    const s = h('ak-seg', { value, label }, options.map(([v, t]) => h('option', { value: v }, t)));
    s.addEventListener('change', (e) => { if (e.target === s) change(e.detail); });
    return s;
  };
  const search = debounce(show, 200);
  const csv = h('button', { class: 'pill', type: 'button', 'aria-label': 'Download the camera report as CSV', 'data-tip': 'Download the camera report as CSV' }, icon('download'), 'CSV');
  csv.addEventListener('click', async () => {
    csv.disabled = true;
    try { await working('Writing the CSV file…', () => download('status/cameras/csv')); } catch (e) { toast(e.message, { kind: 'bad' }); }
    csv.disabled = false;
    keepFocus(csv);
  });
  chrome({ title: 'Camera report', icon: 'pulse', actions: [csv] });
  fill(main,
    h('div', { class: 'bar' },
      seg(STATES, state, (v) => { state = v; show(); }, 'Cameras'),
      h('span', { class: 'bar-gap' }),
      seg(SPANS, span, (v) => { span = v; keep('oxc.camreport.span', v); loop.now(); }, 'Downtime of'),
      findToggle(h('ak-field', { type: 'search', placeholder: 'Search cameras…', oninput: (e) => { term = e.currentTarget.value.trim().toLowerCase(); search(); } }), 'Search cameras')),
    failed, note, table);
  table.rows = [];

  const loop = poll(main, async () => {
    try {
      const [cams, down] = await Promise.all([allCameras(), get(`status/downtime?days=${span}`)]);
      if (!main.isConnected) return 30000;
      const by = new Map((down.cameras || []).map((d) => [d.camera, d]));
      all = cams.rows.map((r) => joined(r, by));
      since = down.since ?? null;
      tell(failed, cams.cut ? `Only the first ${PAGES_AT_MOST * TAKE} cameras are shown.` : '');
      show();
      return cams.ready ? 30000 : 2000;
    } catch (e) {
      tell(failed, e.message);
      return 30000;
    }
  });
  return { update: () => true, stop: loop.stop };
}
