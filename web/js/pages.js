// The pages on the right: overview, a user, the roles, activity, log, the logs of Milestone, reports, connection.
// A page is mount(main, ctx) and may answer { update() } to follow new data without being built again.
import { h, fill, icon, disc, arrow, isoDay, short, wall, when as whenText, dated, plural, byName, matches, debounce, toast, findToggle } from './util.js';
import { get, post, put, del, download } from './api.js';
import { S, now, user, group, groupsOf, membershipsOf, warningsOf, schedulesOf, groupUseText, isAdminUser, isOffShift, isDisabled, onShift, reloadAll, reloadLocal, refreshStatus } from './state.js';
import { run, chip, menuAt, formDialog, confirmDialog, keepFocus, working, pager, tableComfort, filterMenu, faces, said, tag, tags, rowKeys } from './ui.js';
import { go } from './nav.js';
import { dayWord, firstDay } from './fields.js';
import { poll } from './status.js';
import * as dialogs from './dialogs.js';

const empty = (heading, text = '') => h('ak-empty', { heading, text });

// ---------- overview

/** The figures of users, roles and shifts for the overview. */
export function overviewFigures() {
  const d = S.data;
  const work = d.work || { schedules: [], onDuty: {}, locked: [] };
  const next = work.schedules.map((w) => w.nextChange).filter(Boolean).sort()[0];
  return { users: d.users.length, groups: d.groups.length, roles: d.roles.length, schedules: work.schedules.length,
    onShift: Object.keys(work.onDuty || {}).length, deactivated: (work.locked || []).length,
    warnings: d.users.filter((u) => warningsOf(u.sid).length).length, next: next ? short(wall(next)) : '' };
}

// ---------- one user

export function userPage(main, { chrome, param }) {
  const u = user(param);
  if (!u) return fill(main, empty('This user is gone'));
  // Milestone lets only administrators change a user; user groups are OpenXClient's own and theirs too.
  chrome({ title: u.displayName, icon: u.kind === 'Windows' ? 'windows' : 'user', actions: !S.admin ? [] : [h('button', { class: 'pill', type: 'button', onclick: () => dialogs.basicUser({ existing: u }) }, u.kind === 'Windows' ? 'Edit groups' : 'Edit user')] });
  const mine = groupsOf(u.sid);
  const others = isAdminUser(u.sid) || !S.admin ? [] : S.data.groups.filter((g) => !mine.includes(g)); // user groups are changed by administrators only
  const adder = others.length ? h('ak-select', { placeholder: 'Add to group', 'aria-label': 'Add to group' }, others.map((g) => h('option', { value: g.id }, g.name))) : null;
  adder?.addEventListener('change', (e) => {
    if (e.target !== adder) return;
    const g = group(e.detail);
    working(`Adding ${u.displayName} to “${g.name}”…`, async () => { await post(`groups/${g.id}/members`, { members: [u] }); await reloadLocal(); }, `Added ${u.displayName} to “${g.name}”`);
  });
  const leave = (g) => working(`Removing ${u.displayName} from “${g.name}”…`, async () => { await post(`groups/${g.id}/members/remove`, { sids: [u.sid] }); await reloadLocal(); }, `Removed ${u.displayName} from “${g.name}”`);

  const roleRows = membershipsOf(u.sid).map((m) => ({ id: m.roleId, name: m.roleName })).sort((a, b) => byName(a.name, b.name));
  const shift = onShift(u.sid);

  fill(main,
    h('h1', {}, u.displayName),
    h('p', { class: 'sec' }, `${u.account} · ${u.kind === 'Windows' ? 'Windows user' : 'Basic user'}`),
    isAdminUser(u.sid) ? h('ak-banner', { kind: 'info' }, 'In an administrator role: never deactivated, and cannot be added to user groups or work schedules.') : null,
    isOffShift(u.sid) ? h('ak-banner', { kind: 'warn' }, 'Off shift: a work schedule has deactivated this user in Milestone until the next shift starts.') : shift ? h('ak-banner', { kind: 'info' }, `On shift now (${shift}).`) : null,
    u.kind !== 'Windows' && isDisabled(u.sid) && !isOffShift(u.sid) ? h('ak-banner', { kind: 'warn' }, 'Deactivated: this user cannot sign in to Milestone. Activate it under Edit user.') : null,
    warningsOf(u.sid).map((w) => h('ak-banner', { kind: 'warn' }, w.text)),
    S.admin ? [h('div', { class: 'caprow' }, h('span', { class: 'cap' }, 'User groups'), adder),
      mine.length ? h('div', { class: 'group' }, mine.map((g) => h('div', { class: 'row' }, disc('group'), h('span', { class: 'grow' }, h('span', { class: 'title' }, g.name), h('span', { class: 'sub' }, groupUseText(g))), h('button', { class: 'pill', type: 'button', onclick: () => leave(g) }, 'Remove')))) : empty('Not in any group')] : null,
    h('div', { class: 'cap' }, 'Roles'),
    roleRows.length ? h('div', { class: 'group' }, roleRows.map((r) => h('button', { class: 'row', type: 'button', onclick: () => go(`role:${r.id}`) }, disc('shield'), h('span', { class: 'grow' }, h('span', { class: 'title' }, r.name)), arrow()))) : empty('No roles'),
  );
}

// ---------- activity and log: the same table, cut into pages by the service

const stamp = (d) => whenText(d, 'stamp');
const PAGE = 100;

/** The lists here are by time, newest first: what the two buttons of their pager are called. */
const BY_TIME = ['Newer', 'Older'];

/** The button of a log's page that downloads it as CSV: `path()` says the route with everything that is set at the press. */
function csvButton(what, path) {
  const b = h('button', { class: 'pill', type: 'button', 'aria-label': `Download the ${what} as CSV`, 'data-tip': `Download the ${what} as CSV` }, icon('download'), 'CSV');
  b.addEventListener('click', async () => {
    b.disabled = true;
    let leftOut = '';
    await working('Writing the CSV file…', async () => { leftOut = await download(path()); });
    b.disabled = false;
    keepFocus(b);
    if (leftOut) toast(leftOut, { kind: 'warn' });
  });
  return b;
}

export function activityPage(main, { chrome }) {
  let term = '';
  let page = 0;
  const table = h('ak-table', { density: 'compact', empty: 'Nothing matches', label: 'Activity' });
  const comfort = tableComfort(table, { hidden: 'oxc.activity.hidden', widths: 'oxc.activity.widths', fixed: ['time'], message: 'detail' });
  comfort.show([
    { key: 'time', label: 'Time', width: '170px', format: (v) => stamp(v) || v },
    { key: 'user', label: 'By', width: '150px', format: (v) => v || 'service' },
    { key: 'action', label: 'What', width: '210px' },
    // The reference of the request that did it: pressing it shows the lines of the log that belong to it. What the service did by itself has none.
    { key: 'rid', label: 'Reference', width: '120px', render: (row) => (row.rid && row.rid !== '-' ? h('button', { class: 'link mono', type: 'button', 'aria-label': `Show reference ${row.rid} in the log`, onclick: () => go('log', { ref: row.rid }) }, row.rid) : h('span', {}, '')) },
    { key: 'detail', label: 'Detail', render: (row) => { const text = dated(row.detail); return h('span', { class: row.success ? '' : 'bad', 'data-tip': text.length > 90 ? text : null }, row.success ? text : `Failed: ${text}`); } },
  ]);
  const pages = pager((to) => { page = to; run(rows); }, BY_TIME);
  let asked = 0;
  const rows = async () => {
    const mine = ++asked;
    const r = await get(`audit?page=${page}&take=${PAGE}&q=${encodeURIComponent(term)}`);
    if (mine !== asked) return; // an older answer that came late
    table.rows = r.rows;
    pages.set(r);
  };
  const search = debounce(() => { page = 0; rows().catch(() => {}); }, 250);
  chrome({ title: 'Activity', icon: 'history', actions: [csvButton('activity', () => `audit/csv?q=${encodeURIComponent(term)}`)] });
  fill(main, h('div', { class: 'bar' }, h('ak-field', { type: 'search', placeholder: 'Search…', class: 'grow', oninput: (e) => { term = e.currentTarget.value; search(); } }), comfort.button, pages.el), table);
  // Read when it is opened and when the search changes; the first page again every 30 seconds while the tab is shown.
  let first = true;
  const loop = poll(main, async () => { if (first) { first = false; await run(rows); } else if (page === 0 && !document.querySelector('dialog[open]')) await rows().catch(() => {}); return 30000; });
  return { update: () => true, stop: () => loop.stop() }; // it reads its own data
}

const size = (bytes) => (bytes >= 1048576 ? `${(bytes / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} kB`);

export function logPage(main, { chrome, options }) {
  let term = '';
  let level = '';
  // What the lines are filtered by beside the level and the words: each a field that is added to the bar from "Filter".
  const by = { user: '', rid: options?.ref || '', part: '' }; // `rid` from Activity: the lines of one request
  const BY = { user: 'User', rid: 'Reference', part: 'Part' };
  let page = 0;
  let follow = true;
  let timer = null;
  const tone = (row) => (row.level === 'ERROR' ? 'bad' : row.level === 'WARN' ? 'warned' : '');
  let shownSign = '';
  const table = h('ak-table', { density: 'compact', empty: 'Nothing matches', label: 'Log' });
  const comfort = tableComfort(table, { hidden: 'oxc.log.hidden', widths: 'oxc.log.widths', fixed: ['time'], message: 'text' });
  comfort.show([
    { key: 'time', label: 'Time', width: '200px' },
    { key: 'level', label: 'Level', width: '70px', render: (row) => h('span', { class: tone(row) }, row.level) },
    { key: 'part', label: 'Part', width: '90px' },
    // The reference of a request: pressing it shows everything that belongs to the request.
    { key: 'rid', label: 'Reference', width: '120px', render: (row) => (row.rid && row.rid !== '-' ? h('button', { class: 'link mono', type: 'button', 'data-tip': 'Show every line of this request', onclick: () => { by.rid = row.rid; typed.rid.value = row.rid; filters.add('rid', true); page = 0; run(load); } }, row.rid) : h('span', { class: 'sub' }, '')) },
    { key: 'text', label: 'What', render: (row) => h('span', { class: tone(row), 'data-tip': row.text.length > 110 ? row.text : null }, row.text) },
  ]);
  const pages = pager((to) => { page = to; run(load); }, BY_TIME);
  let asked = 0;
  const query = () => `level=${level}&user=${encodeURIComponent(by.user)}&rid=${encodeURIComponent(by.rid)}&part=${encodeURIComponent(by.part)}&q=${encodeURIComponent(term)}`;
  const load = async () => {
    const mine = ++asked;
    const r = await get(`log?page=${page}&take=${PAGE}&${query()}`);
    if (mine !== asked) return;
    // Following asks every few seconds: the table is built again only when its lines changed, so a row under the pointer stays.
    const sign = JSON.stringify(r.rows);
    if (sign !== shownSign) { shownSign = sign; table.rows = r.rows.map((x) => ({ ...x, time: whenText(x.time, 'ms') || x.time || '' , text: x.text || '', rid: x.rid || '' })); }
    pages.set(r);
  };
  // Following shows new lines as they come, on the first page only, while the tab is shown.
  const again = () => { clearTimeout(timer); if (follow && main.isConnected) timer = setTimeout(() => (page === 0 && !document.hidden ? load().catch(() => {}) : Promise.resolve()).then(again), 3000); };
  const levels = h('ak-seg', { value: '', label: 'Level' }, [['', 'All'], ['info', 'Normal'], ['warn', 'Warnings'], ['error', 'Errors']].map(([v, t]) => h('option', { value: v }, t)));
  levels.addEventListener('change', (e) => { if (e.target === levels) { level = e.detail; page = 0; run(load); } });
  const search = debounce(() => { page = 0; load().catch(() => {}); }, 250);
  const typed = Object.fromEntries(Object.keys(BY).map((key) => [key, h('ak-field', { label: BY[key], class: 'log-filter', value: by[key], oninput: (e) => { by[key] = e.currentTarget.value.trim(); search(); } })]));
  const filters = filterMenu({ store: 'oxc.log.filters', offer: () => Object.keys(BY).map((key) => ({ key, label: BY[key] })), label: (key) => BY[key] || key, build: (key) => typed[key] || null,
    removed: (key) => { if (!by[key]) return; by[key] = ''; typed[key].value = ''; page = 0; run(load); } });
  if (by.rid) filters.add('rid', true);
  chrome({ title: 'Log', icon: 'info', actions: [csvButton('log', () => `log/csv?${query()}`)] });
  fill(main,
    h('div', { class: 'bar' }, h('ak-field', { type: 'search', placeholder: 'Search…', class: 'grow', oninput: (e) => { term = e.currentTarget.value; search(); } }),
      filters.button, filters.el, levels, chip('Follow', true, (on) => { follow = on; again(); }), comfort.button, pages.el),
    table);
  run(load).then(again);
  return { update: () => true, stop: () => { follow = false; clearTimeout(timer); } };
}

// ---------- the audit log and the system log of Milestone, read live
// Milestone writes every request for them into its own audit log. So this page never asks by
// itself: nothing follows, the search waits for Enter or a pause, and the total and the values
// to filter by are only asked for again when the range, the search or a filter changes.

const LOG_RANGES = [['15', 'Last 15 minutes'], ['60', 'Last hour'], ['360', 'Last 6 hours'], ['1440', 'Last 24 hours'], ['10080', 'Last 7 days'], ['43200', 'Last 30 days']];
const LOG_LABELS = { _time: 'Time', severity: 'Level', 'service.name': 'Component', 'Service name': 'Component' };
const logTone = (row) => (/^(err|fatal)/i.test(row.severity || '') || row['Access granted'] === 'Denied' ? 'bad' : /^warn/i.test(row.severity || '') ? 'warned' : '');
const logTime = (v, whole) => {
  const d = new Date(v);
  if (!v || Number.isNaN(d.getTime())) return v || '';
  return whenText(d, whole ? 'ms' : 'stamp');
};

/** Every field of one record, also the technical ones: first the columns of the table, then the others by name. */
function logRecord(title, row, columns) {
  const keys = [...columns.filter((k) => k in row), ...Object.keys(row).filter((k) => !columns.includes(k)).sort(byName)];
  const d = h('ak-dialog', { label: `${title} · ${logTime(row._time, true)}`, class: 'record' },
    h('div', { class: 'record-fields' }, keys.map((k) => [h('b', {}, LOG_LABELS[k] || k), h('span', {}, k === '_time' ? logTime(row[k], true) : row[k])])),
    h('button', { slot: 'foot', class: 'pill', type: 'button', 'data-close': true }, 'Close'));
  d.addEventListener('close', (e) => { if (e.target === d) setTimeout(() => d.remove(), 400); });
  document.body.append(d);
  d.open();
}

export function milestoneLogPage(main, { chrome, param }) {
  const kind = param === 'audit' ? 'audit' : 'system';
  const title = kind === 'audit' ? 'Audit log' : 'System log';
  let minutes = 1440;
  let term = '';
  let order = 'new';
  let page = 0;
  let shown = 0;
  let total = 0;
  let from = null; // the range that is shown: it stays while paging, so the pages do not shift
  let to = null;
  let columns = [];
  let asked = 0;
  let askedValues = 0;
  const picked = {}; // field: the value it is filtered by
  let facets = null; // the fields of this range with their values, once they were read
  const table = h('ak-table', { density: 'compact', empty: 'Nothing matches', label: title, selectable: true, class: 'mslog' });
  table.addEventListener('rowclick', (e) => logRecord(title, e.detail, columns));
  // Which columns are shown is chosen from those the entries have, kept in this browser per log.
  const comfort = tableComfort(table, { hidden: `oxc.mslog.hidden.${kind}`, widths: `oxc.mslog.widths.${kind}`, fixed: ['_time'], message: 'Description' });
  const body = h('div', {});
  const pages = pager((at) => { page = at; load(false); }, BY_TIME);
  pages.el.hidden = true;

  const query = () => `from=${encodeURIComponent(from.toISOString())}&to=${encodeURIComponent(to.toISOString())}&q=${encodeURIComponent(term)}&filters=${encodeURIComponent(JSON.stringify(Object.fromEntries(Object.entries(picked).map(([field, value]) => [field, [value]]))))}`;

  // A filter is a field that the entries of this range have (the service leaves out the technical
  // ones and the message), added to the bar from "Filter": a list of its values with how often each
  // occurs. A field that is filtered by keeps its list whatever the range has.
  const valuesOf = (field) => (facets?.find((f) => f.field === field)?.values || []).filter((v) => v.value !== '');
  const filters = filterMenu({
    store: `oxc.mslog.filters.${kind}`,
    offer: () => (facets || []).filter((f) => valuesOf(f.field).length).map((f) => ({ key: f.field, label: LOG_LABELS[f.field] || f.field })),
    label: (field) => LOG_LABELS[field] || field,
    build: (field) => {
      const values = valuesOf(field);
      if (picked[field] && !values.some((v) => v.value === picked[field])) values.unshift({ value: picked[field], hits: 0 });
      if (!values.length) return null; // nothing of this range has it: it is back when something has
      const list = h('ak-select', { label: LOG_LABELS[field] || field, value: picked[field] || '', placeholder: 'All', class: 'log-filter' });
      list.options = values.map((v) => ({ value: v.value, label: v.hits ? `${v.value} (${v.hits.toLocaleString()})` : v.value }));
      list.addEventListener('change', (e) => { if (e.target === list && e.detail) { picked[field] = e.detail; load(true); } });
      return list;
    },
    removed: (field) => { if (field in picked) { delete picked[field]; load(true); } },
  });
  // New values are written into the bar when no list of it is open under somebody's hands.
  const paintFilters = () => { if (!main.isConnected) return; if (filters.el.querySelector('[aria-expanded="true"]')) setTimeout(paintFilters, 400); else filters.paint(); };

  // `fresh`: the range, the search or a filter changed, or the page was opened. Only then the range
  // moves to now, the total is counted and the values to filter by are read. Turning a page is one request.
  async function load(fresh) {
    const mine = ++asked;
    if (fresh) {
      page = 0;
      to = new Date();
      from = new Date(to.getTime() - minutes * 60000);
      pages.el.hidden = true;
      fill(body, h('ak-empty', { kind: 'loading', heading: `Reading the ${title.toLowerCase()} of Milestone` }));
      const values = ++askedValues;
      get(`milestone/logs/${kind}/facets?${query()}`).then((r) => { if (values === askedValues) { facets = r.facets || []; paintFilters(); } }, () => {});
    }
    try {
      const r = await get(`milestone/logs/${kind}?${query()}&page=${page}&take=${PAGE}&order=${order}&count=${fresh}`);
      if (mine !== asked) return; // an older answer that came late
      if (typeof r.total === 'number') total = r.total;
      columns = r.columns;
      if (!table.isConnected) fill(body, table);
      comfort.show(columns.map((key) => ({
        key, label: LOG_LABELS[key] || key, width: key === '_time' ? '170px' : null,
        render: (row) => { const text = key === '_time' ? logTime(row[key]) : row[key] || ''; return h('span', { class: logTone(row), 'data-tip': text.length > 60 ? text : null }, text); },
      })));
      table.rows = r.rows;
      shown = r.page;
      pages.set({ page: r.page, take: r.take, total });
    } catch (e) {
      if (mine !== asked) return;
      if (table.isConnected && !fresh) { page = shown; toast(e.message, { kind: 'bad' }); return; } // the page that is shown stays
      pages.el.hidden = true;
      // A Milestone without these logs is not a fault of the service: said as it is, without alarm.
      fill(body, h('ak-banner', { kind: e.body?.reason === 'unavailable' ? 'warn' : 'bad' }, e.message));
    }
  }

  const ranges = h('ak-select', { label: 'Time range', value: String(minutes), class: 'log-filter' }, LOG_RANGES.map(([v, t]) => h('option', { value: v }, t)));
  ranges.addEventListener('change', (e) => { if (e.target === ranges) { minutes = Number(e.detail); load(true); } });
  const orders = h('ak-seg', { value: order, label: 'Order' }, [['new', 'Newest first'], ['old', 'Oldest first']].map(([v, t]) => h('option', { value: v }, t)));
  orders.addEventListener('change', (e) => { if (e.target === orders) { order = e.detail; page = 0; load(false); } });
  // Searching is a request that Milestone records: on Enter, or when the typing has stopped.
  let wait = null;
  const search = h('ak-field', { type: 'search', placeholder: 'Search… (Enter)', class: 'grow' });
  const find = () => {
    clearTimeout(wait);
    const text = search.value.trim();
    if (text === term || !main.isConnected) return;
    term = text;
    load(true);
  };
  search.addEventListener('input', () => { clearTimeout(wait); wait = setTimeout(find, 600); });
  search.addEventListener('keydown', (e) => { if (e.key === 'Enter') find(); });

  // What is typed and not looked for yet is looked for first: the file is what the page shows.
  chrome({ title, icon: kind === 'audit' ? 'history' : 'info', actions: [csvButton(title.toLowerCase(), () => { find(); return `milestone/logs/${kind}/csv?${query()}&order=${order}`; })] });
  fill(main,
    h('div', { class: 'bar' }, ranges, search, filters.button, filters.el, orders, comfort.button, pages.el),
    body);
  load(true);
  return { update: () => true }; // it reads its own data: when opened and when a filter changes
}

// ---------- user groups

const round = (name) => icon(name, 'go lc-go');

/** User groups as cards: who is in it, the work schedules that name it, and whether it asks for a reason. */
export function groupsPage(main, { chrome }) {
  let term = '';
  const search = h('ak-field', { type: 'search', placeholder: 'Search user groups…', oninput: (e) => { term = e.currentTarget.value; paint(); } });
  const find = findToggle(search, 'Search user groups');
  chrome({ title: 'User groups', icon: 'folder', actions: S.admin ? [find, h('button', { class: 'pill primary', type: 'button', onclick: () => dialogs.userGroup({}) }, 'New user group')] : [find] });
  const box = h('div', { class: 'lc-cards' });
  let chosenId = null;
  const people = (g) => g.members.map((m) => m.displayName || user(m.sid)?.displayName || m.sid);
  const card = (g) => {
    const on = schedulesOf(g);
    return h('button', { class: `lc-card${g.id === chosenId ? ' sel' : ''}`, type: 'button', dataset: { id: g.id } },
      h('span', { class: 'lc-head' }, round(g.members.length === 1 ? 'user' : 'group'),
        h('span', { class: 'grow' }, h('span', { class: 'title' }, g.name), g.description ? h('span', { class: 'sub' }, g.description) : null)),
      h('span', { class: 'lc-foot' }, g.members.length ? faces(people(g)) : said('user', 'No members', 'off'), g.askReason ? said('comment', 'Asks for a reason', 'acc') : null),
      on.length ? tags(on.map((w) => tag('calendar', w.name))) : h('span', { class: 'lc-none' }, 'On no work schedule'));
  };
  const paint = () => {
    const rows = [...S.data.groups].sort((a, b) => byName(a.name, b.name)).filter((g) => matches([g.name, g.description, ...people(g), ...schedulesOf(g).map((w) => w.name)].join(' '), term));
    fill(box, rows.length ? rows.map(card) : h('ak-empty', { heading: S.data.groups.length ? 'No user group matches' : 'No user groups yet' }));
    find.hidden = !S.data.groups.length; // nothing to search
  };
  const groupOf = (el) => S.data.groups.find((g) => g.id === el?.dataset.id);
  const choose = (c) => { chosenId = c.dataset.id; box.querySelectorAll('.lc-card').forEach((x) => x.classList.toggle('sel', x === c)); };
  const edit = (g) => S.admin && dialogs.userGroup({ existing: g });
  const menu = (c, x, y) => {
    const g = groupOf(c);
    if (!g || !S.admin) return;
    choose(c);
    menuAt(x, y, [{ label: 'Edit group…', icon: 'edit', key: 'Enter', run: () => edit(g) }, { label: 'Delete group…', icon: 'trash', danger: true, key: 'Del', run: () => dialogs.deleteGroup(g) }], g.name);
  };
  box.addEventListener('click', (e) => { const c = e.target.closest('.lc-card'); if (!c) return; choose(c); edit(groupOf(c)); });
  rowKeys(box, '.lc-card', { across: true, menu, moved: choose, del: (c) => { const g = groupOf(c); if (g && S.admin) dialogs.deleteGroup(g); } });
  fill(main, box);
  paint();
  // New data: the cards follow, and what is typed into the search stays.
  return { update: () => { paint(); return true; } };
}

// ---------- reports

/** Lets the user walk the folders of the service's computer. Resolves to the chosen path, or null. */
function pickFolder(start, standard) {
  return new Promise((resolve) => {
    let here = start;
    let chosen = null;
    const where = h('p', { class: 'folder-path' });
    const list = h('div', { class: 'picklist folders' });
    const row = (text, iconName, path) => h('button', { class: 'folder', type: 'button', dataset: { path } }, icon(iconName), text);
    const show = async (path) => {
      let r;
      try { r = await get(`folders?path=${encodeURIComponent(path)}`); } catch (e) {
        // The folder to start in may be gone: then the drives are shown. Anything else is said.
        try { if (path !== here) throw e; r = await get('folders'); } catch (e2) { toast(e2.message, { kind: 'bad' }); return; }
      }
      here = r.path;
      where.textContent = here || 'This computer';
      const join = (name) => (here ? `${here.replace(/[\\/]+$/, '')}\\${name}` : name);
      fill(list, here ? row('Up', 'back', r.parent || '') : null, r.folders.map((name) => row(name, 'folder', join(name))), r.folders.length ? null : h('p', { class: 'hint' }, 'No folders inside.'));
      list.scrollTop = 0;
    };
    list.addEventListener('click', (e) => { const b = e.target.closest('button.folder'); if (b) show(b.dataset.path); });
    formDialog({
      title: 'Folder for the reports',
      body: [where, list, h('div', { class: 'picker-bar' }, h('button', { class: 'pill tiny', type: 'button', onclick: () => show(standard) }, 'Standard folder'))],
      primary: { label: 'Use this folder', run() { if (!here) throw new Error('Open a drive and a folder first.'); chosen = here; } },
    }).then(() => resolve(chosen));
    show(start);
  });
}

/** "Today", "Yesterday", else the weekday and date: the heading of the reports of one day. */
function dayHeading(d, today) {
  const at = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const n = Math.round((at(today) - at(d)) / 86400000);
  return n === 0 ? 'Today' : n === 1 ? 'Yesterday' : whenText(d, d.getFullYear() === today.getFullYear() ? 'weekday' : 'dayLong');
}

/** The reports of one CSV file each (`CSV_REPORTS` of `report.rs`), written by a schedule or by Write now. */
export const CSV_REPORTS = [['cameras', 'Camera report'], ['storage', 'Storage report'], ['recorders', 'Recording servers'], ['disabled', 'Disabled devices'], ['counts', 'Device counts'], ['alarms', 'Open alarms'], ['retention', 'Retention check'], ['security', 'Security check'], ['models', 'Models and firmware'], ['naming', 'Naming check'], ['clocks', 'Camera clocks'], ['downtime', 'Camera downtime']];
/** The reports a schedule writes, by the word the service keeps for each. */
export const SCHEDULED = { users: 'Roles and users', cameraPermissions: 'Camera permissions', cameraPermissionsAll: 'Camera permissions with disabled cameras', ...Object.fromEntries(CSV_REPORTS) };
/** When a schedule writes: "every Monday at 06:00" (the day in the browser's language). */
export const everyWords = (s) => `${s.every === 'week' ? `every ${dayWord(s.day % 7, 'long')}` : s.every === 'month' ? `every month on day ${s.day}` : 'every day'} at ${s.time}`;

/** The dialog of a new or changed schedule; `save(schedule)` writes it and shows the page with it. */
function scheduleDialog(s, save) {
  const report = h('ak-select', { label: 'Report', value: s?.report || 'users' }, Object.entries(SCHEDULED).map(([v, text]) => h('option', { value: v }, text)));
  const every = h('ak-select', { label: 'Every', value: s?.every || 'day' }, [['day', 'Day'], ['week', 'Week'], ['month', 'Month']].map(([v, text]) => h('option', { value: v }, text)));
  const days = Array.from({ length: 7 }, (_, i) => (firstDay() + i) % 7); // 0 Sunday, from the first day of the browser's week
  const weekday = h('ak-select', { label: 'Day of the week', value: String(s?.every === 'week' ? s.day : 1) }, days.map((d) => h('option', { value: String(d || 7) }, dayWord(d, 'long'))));
  const monthDay = h('ak-select', { label: 'Day of the month', value: String(s?.every === 'month' ? s.day : 1) }, Array.from({ length: 28 }, (_, i) => h('option', { value: String(i + 1) }, String(i + 1))));
  const time = h('ak-date', { type: 'time', label: 'At', value: s?.time || '06:00' });
  const show = () => { weekday.hidden = every.value !== 'week'; monthDay.hidden = every.value !== 'month'; };
  every.addEventListener('change', show);
  show();
  const day = () => (every.value === 'week' ? Number(weekday.value) : every.value === 'month' ? Number(monthDay.value) : 0);
  return formDialog({ title: s ? 'Change the scheduled report' : 'Schedule a report', body: [report, every, weekday, monthDay, time],
    primary: { label: s ? 'Save' : 'Schedule', run: () => save({ id: s?.id || '', report: report.value, every: every.value, day: day(), time: time.value || '06:00', enabled: s ? s.enabled : true }) } });
}

export function reportsPage(main, { chrome }) {
  const runNow = h('button', { class: 'pill primary', type: 'button' }, 'Run now');
  const cancel = h('button', { class: 'pill', type: 'button', hidden: true }, 'Cancel');
  const own = S.admin; // the settings, a run and a deletion: administrators only. Everyone reads and downloads.
  chrome({ title: 'Reports', icon: 'chart', actions: own ? [cancel, runNow] : [] });
  const add = h('button', { class: 'pill small', type: 'button', hidden: !own }, 'Add');
  const schedules = h('div', { class: 'rp-schs' });
  let kept = []; // the schedules as the service has them
  let shown = ''; // what the rows of the schedules were built of
  const keep = h('ak-number', { min: 1, max: 365, step: 1, unit: 'days', 'aria-label': 'Keep for' });
  let folderNow = ''; // empty: the service's own folder
  let folderDefault = '';
  const folderText = h('span', { class: 'sub mono' });
  const choose = h('button', { class: 'pill small', type: 'button', hidden: !own }, 'Choose');
  const state = h('span', { class: 'rp-foot' }); // writing, failed, or when the next one is written
  const folderState = h('span', { class: 'rp-foot' }); // the service cannot write into the folder: no report until it can
  const list = h('div', { class: 'rp-days' });
  // The camera permissions are written when asked for, never daily.
  const withDisabled = h('ak-switch', {}, 'Include disabled cameras');
  const runCameras = h('button', { class: 'pill small', type: 'button' }, 'Write now');
  // The CSV reports, written when asked for or by a schedule.
  const csvKind = h('ak-select', { 'aria-label': 'Report', value: 'storage' }, CSV_REPORTS.map(([v, text]) => h('option', { value: v }, text)));
  const runCsv = h('button', { class: 'pill small', type: 'button' }, 'Write now');
  // The pattern of camera names the naming check goes by: * any text, # a digit, ? one character.
  const naming = h('ak-field', { label: 'Camera names like', placeholder: 'CAM-###-*' });
  let namingNow = '';
  let timer = null;
  let built = false;
  let listed = ''; // the reports the list was built of
  const nameOf = (x) => (x.name ? x.name : x.cameraPermissions ? `Camera permissions${x.disabledCameras === true ? ' with disabled cameras' : x.disabledCameras === false ? ' without disabled cameras' : ''}` : 'Roles and users');
  const file = (x, kind, label) => (x[kind] ? h('a', { class: 'pill small rp-file', href: `api/reports/${x.id}/${kind}`, download: true, 'data-tip': size(x[kind]), 'aria-label': `${label}, ${size(x[kind])}` }, icon('download'), label) : null);

  const paint = (r) => {
    if (!built || !main.contains(document.activeElement)) {
      keep.value = r.settings.keepDays;
      keep.setAttribute('max', r.maxKeepDays);
      built = true;
    }
    folderNow = r.settings.folder;
    namingNow = r.settings.naming || '';
    if (!naming.contains(document.activeElement) && document.activeElement !== naming) naming.value = namingNow;
    naming.toggleAttribute('disabled', !own);
    naming.hidden = csvKind.value !== 'naming';
    folderDefault = r.defaultFolder;
    folderText.textContent = r.folder;
    folderText.dataset.tip = r.folder;
    fill(folderState, r.folderError ? said('error', r.folderError, 'bad') : null);
    folderState.hidden = !r.folderError;
    runNow.disabled = r.running;
    runCameras.disabled = r.running;
    runCsv.disabled = r.running;
    cancel.hidden = !r.canCancel;
    keep.toggleAttribute('disabled', !own);
    kept = r.settings.schedules || [];
    add.disabled = kept.length >= r.schedulesAtMost;
    const look = JSON.stringify([kept, r.nextOf]);
    if (look !== shown) {
      shown = look;
      fill(schedules, kept.length ? kept.map((x) => {
        const on = h('ak-switch', { checked: x.enabled, 'aria-label': `${SCHEDULED[x.report]} ${everyWords(x)}`, disabled: !own });
        on.addEventListener('change', () => saveSchedules(kept.map((y) => (y.id === x.id ? { ...y, enabled: !!on.checked } : y)), on.checked ? 'Scheduled report switched on' : 'Scheduled report switched off'));
        const next = r.nextOf?.[x.id];
        return h('div', { class: 'rp-sch', tabindex: '0', dataset: { id: x.id, name: `${SCHEDULED[x.report]} ${everyWords(x)}` } },
          icon(x.report === 'users' ? 'shield' : x.report.startsWith('camera') ? 'camera' : 'chart'),
          h('span', { class: 'grow' }, h('span', { class: 'title' }, SCHEDULED[x.report]), h('span', { class: 'sub' }, everyWords(x))),
          h('span', { class: 'sec rp-time' }, x.enabled && next ? `Next ${short(wall(next))}` : ''),
          on);
      }) : h('span', { class: 'sec' }, 'No scheduled reports'));
    }
    fill(state, r.cancelling ? said('hourglass', 'Cancelling', 'warn')
      : r.running ? said('hourglass', r.total ? `Writing ${Math.round((r.done / r.total) * 100)} %` : 'Writing')
        : r.lastError ? said('error', r.lastError, 'bad') : null);
    // The reports by the day they were written, newest first.
    const today = now();
    const days = [];
    for (const x of r.reports) {
      const at = x.created ? wall(x.created) : null;
      const head = at ? dayHeading(at, today) : 'Undated';
      if (days.at(-1)?.head !== head) days.push({ head, rows: [] });
      days.at(-1).rows.push([x, at]);
    }
    // Every reading of a running report comes here: the rows are built again only when they changed, so none goes under a press.
    const rows = JSON.stringify([r.reports, isoDay(today)]);
    if (rows !== listed) fill(list, days.length ? days.map((d) => h('section', { class: 'rp-day' }, h('div', { class: 'cap' }, d.head), h('div', { class: 'rp-rows' }, d.rows.map(([x, at]) => h('div', { class: 'rp-row', tabindex: '0', dataset: { id: x.id, name: nameOf(x) } },
      icon(x.kind === 'users' ? 'shield' : x.name && x.kind !== 'status' ? 'chart' : 'camera'),
      h('span', { class: 'title' }, nameOf(x)),
      h('span', { class: 'sec rp-time' }, at ? whenText(at, 'minute') : x.id),
      h('span', { class: 'rp-files' }, file(x, 'pdf', 'PDF'), file(x, 'xlsx', 'Excel'), file(x, 'csv', 'CSV'))))))) : empty('No reports yet'));
    listed = rows;
    clearTimeout(timer);
    running = r.running;
    if (main.isConnected) timer = setTimeout(follow, r.running ? 700 : QUIET);
  };
  const load = async () => paint(await get('reports'));
  // While a report is written the page follows it; a reading that fails is tried again, and said once. Otherwise it reads
  // again every 20 s while in sight and no dialog is open: a scheduled report or the assistant may have changed the list.
  const QUIET = 20000;
  let running = false;
  let failedSaid = false;
  const follow = () => {
    clearTimeout(timer);
    if (!main.isConnected) return;
    if (!running && (document.hidden || document.querySelector('dialog[open]'))) { timer = setTimeout(follow, QUIET); return; }
    load().then(() => { failedSaid = false; }, (e) => {
      if (!failedSaid) { failedSaid = true; toast(e.message, { kind: 'bad' }); }
      clearTimeout(timer);
      if (main.isConnected) timer = setTimeout(follow, running ? 3000 : QUIET);
    });
  };
  const body = (list) => ({ schedules: list, keepDays: Number(keep.value) || 365, folder: folderNow, naming: namingNow });
  const save = () => own && run(async () => paint(await put('reports/settings', body(kept))), 'Report settings saved');
  // A refusal puts the switch back: the rows are drawn again from what the service has.
  const saveSchedules = async (list, done) => { if (!(await run(async () => paint(await put('reports/settings', body(list))), done))) { shown = ''; run(load); } };
  keep.addEventListener('change', save);
  add.addEventListener('click', () => scheduleDialog(null, async (x) => paint(await put('reports/settings', body([...kept, x])))));
  const change = (row) => {
    const x = kept.find((y) => y.id === row.dataset.id);
    if (x) scheduleDialog(x, async (y) => paint(await put('reports/settings', body(kept.map((z) => (z.id === x.id ? y : z))))));
  };
  const unschedule = async (row) => {
    const name = row.dataset.name;
    if (await confirmDialog('No more reports are written by it. The reports it wrote stay.', { title: `Delete the schedule “${name}”?`, ok: 'Delete schedule', danger: true, run: async () => paint(await put('reports/settings', body(kept.filter((y) => y.id !== row.dataset.id)))) })) toast(`Deleted schedule “${name}”`, { kind: 'ok' });
  };
  schedules.addEventListener('click', (e) => { const row = own && !e.target.closest('ak-switch') && e.target.closest('.rp-sch'); if (row) change(row); });
  rowKeys(schedules, '.rp-sch', own ? { open: change, menu: (row, x, y) => menuAt(x, y, [{ label: 'Change…', icon: 'edit', run: () => change(row) }, { sep: true }, { label: 'Delete schedule…', icon: 'trash', danger: true, key: 'Del', run: () => unschedule(row) }], row.dataset.name), del: unschedule } : {});
  choose.addEventListener('click', async () => {
    const picked = await pickFolder(folderNow || folderDefault, folderDefault);
    if (picked === null) return;
    folderNow = picked === folderDefault ? '' : picked;
    save();
  });
  runNow.addEventListener('click', async () => { if (runNow.classList.contains('busy')) return; runNow.classList.add('busy'); await run(async () => paint(await post('reports/run')), 'Writing the report…'); runNow.classList.remove('busy'); });
  runCameras.addEventListener('click', async () => { if (runCameras.classList.contains('busy')) return; runCameras.classList.add('busy'); await run(async () => paint(await post(`reports/run?kind=cameraPermissions${withDisabled.checked ? '&disabled=1' : ''}`)), 'Writing the camera permissions…'); runCameras.classList.remove('busy'); });
  csvKind.addEventListener('change', () => { naming.hidden = csvKind.value !== 'naming'; });
  naming.addEventListener('change', () => { const typed = (naming.value || '').trim(); if (typed !== namingNow) { namingNow = typed; save(); } });
  runCsv.addEventListener('click', async () => { if (runCsv.classList.contains('busy')) return; runCsv.classList.add('busy'); await run(async () => paint(await post(`reports/run?kind=${csvKind.value}`)), 'Writing the report…'); runCsv.classList.remove('busy'); });
  cancel.addEventListener('click', () => run(async () => paint(await post('reports/cancel')), 'The report is cancelled'));
  const remove = async (row) => {
    const name = `${row.dataset.name} · ${row.querySelector('.rp-time')?.textContent || ''}`;
    // The button of the question deletes; the dialog stays until the list no longer has the report.
    if (await confirmDialog('The files of the report are deleted from its folder.', { title: `Delete report “${name}”?`, ok: 'Delete report', danger: true, run: async () => { await del(`reports/${row.dataset.id}`); await load(); } })) toast(`Deleted report “${name}”`, { kind: 'ok' });
  };
  const menu = (row, x, y) => menuAt(x, y, [{ label: 'Delete report…', icon: 'trash', danger: true, key: 'Del', run: () => remove(row) }], row.dataset.name);
  rowKeys(list, '.rp-row', own ? { menu, del: remove } : {});
  const control = (iconName, title, sub, end, ...rest) => h('div', { class: 'rp-ctl' }, h('div', { class: 'lc-head' }, round(iconName), h('span', { class: 'grow' }, h('span', { class: 'title' }, title), sub), end), ...rest);
  fill(main, h('div', { class: 'rp' },
    h('div', { class: 'rp-ctls' },
      h('div', { class: 'rp-ctl rp-wide' }, h('div', { class: 'lc-head' }, round('history'), h('span', { class: 'grow' }, h('span', { class: 'title' }, 'Scheduled reports')), add),
        schedules, h('div', { class: 'rp-line' }, h('span', { class: 'sec' }, 'Keep reports for'), keep), state),
      control('folder', 'Folder', folderText, choose, folderState),
      own ? control('camera', 'Camera permissions', null, runCameras, h('div', { class: 'rp-line' }, withDisabled)) : null,
      own ? control('chart', 'Health reports', null, runCsv, h('div', { class: 'rp-line' }, csvKind), naming) : null),
    list));
  run(load);
  return { update: () => true, stop: () => { running = false; clearTimeout(timer); } };
}

// ---------- connection

export function settingsPage(main, { chrome, signOut }) {
  chrome({ title: 'Connection', icon: 'cog' });
  const outcome = h('p', { class: 'hint' });
  const body = h('div', {});
  const logging = h('div', { class: 'conn-sect' });
  const support = h('div', { class: 'conn-sect' });
  const helper = h('div', { class: 'conn-sect' });
  fill(main, body, outcome);

  // The recording servers are asked only when "Check" is pressed: opening this page costs Milestone nothing.
  const recorders = h('div', {});
  const check = h('button', { class: 'pill', type: 'button' }, 'Check');
  const recorderRow = (r) => {
    const where = [r.uri || 'No address', r.via ? `reached through ${r.via}` : null, r.version ? `version ${r.version}` : null, r.tls ? 'encrypted' : null].filter(Boolean).join(' · ');
    const st = !r.enabled ? ['minuscircle', 'Disabled', 'off'] : r.ok ? ['done', 'Connected', 'on'] : r.error ? ['error', 'Failed', 'bad'] : r.attach ? ['warn', `${r.attach} / ${r.connection}`, 'warn'] : ['infofill', 'Not checked', 'off'];
    return h('div', { class: 'row' }, disc('server'),
      h('span', { class: 'grow' }, h('span', { class: 'title' }, r.name), h('span', { class: 'sub' }, where), r.error ? h('span', { class: 'sub bad' }, r.error) : null),
      said(...st));
  };
  check.addEventListener('click', async () => {
    check.disabled = true;
    fill(recorders, h('ak-empty', { kind: 'loading', heading: 'Asking the recording servers' }));
    try {
      const r = await get('milestone/recorders');
      if (!main.isConnected) return;
      fill(recorders,
        r.token.ok ? null : h('ak-banner', { kind: 'bad' }, r.token.error),
        r.recorders.length ? h('div', { class: 'group' }, [...r.recorders].sort((a, b) => byName(a.name, b.name)).map(recorderRow)) : empty('Milestone lists no recording servers'));
    } catch (e) {
      fill(recorders, h('ak-banner', { kind: 'bad' }, e.message));
    } finally {
      check.disabled = false;
      keepFocus(check);
    }
  });

  // ---- the certificate of the page: which one is in use, an own one in its place, back to a self-signed one
  const cert = h('div', { class: 'cert-box' });
  const when = (iso) => whenText(iso, 'date');
  const certRows = (c) => [['Issued to', c.subject], ['Valid for', c.names.length ? c.names.join(', ') : 'No name'], ['Issued by', c.issuer], ['Valid from', when(c.notBefore)], ['Valid until', when(c.notAfter)],
    ['SHA-256 fingerprint', h('span', { class: 'mono cert-print' }, c.fingerprint)]].map(([k, v]) => h('div', { class: 'row' }, h('span', { class: 'sec cert-key' }, k), h('span', { class: 'grow cert-value' }, v)));
  const base64 = async (file) => { const bytes = new Uint8Array(await file.arrayBuffer()); let out = ''; for (let i = 0; i < bytes.length; i += 0x8000) out += String.fromCharCode(...bytes.subarray(i, i + 0x8000)); return btoa(out); };
  const showCert = (c) => {
    if (!c.served) return fill(cert, h('div', { class: 'cap' }, 'Certificate'), h('p', { class: 'hint' }, c.note));
    const info = c.certificate;
    const left = info ? Math.floor((new Date(info.notAfter) - Date.now()) / 86400000) : null;
    return fill(cert, h('div', { class: 'caprow' }, h('span', { class: 'cap' }, 'Certificate'), h('span', { class: `badge ${c.selfMade ? '' : 'on'}` }, c.error ? 'Not readable' : c.selfMade ? 'Self-signed by the service' : 'Your own')),
      c.error ? h('ak-banner', { kind: 'bad' }, c.error) : null,
      c.warning ? h('ak-banner', { kind: 'warn' }, c.warning) : null,
      left !== null && left < 30 ? h('ak-banner', { kind: left < 0 ? 'bad' : 'warn' }, left < 0 ? 'This certificate has expired.' : `This certificate expires in ${plural(left, 'day')}.`) : null,
      info ? h('div', { class: 'group' }, certRows(info), info.chain > 1 ? h('div', { class: 'row' }, h('span', { class: 'sec cert-key' }, 'Chain'), h('span', { class: 'grow cert-value' }, `${info.chain - 1} more ${info.chain === 2 ? 'certificate vouches' : 'certificates vouch'} for it`)) : null,
        c.previousKeptUntil ? h('div', { class: 'row' }, h('span', { class: 'sec cert-key' }, 'Previous certificate kept'), h('span', { class: 'grow cert-value' }, `as cert.pem.bak and key.pem.bak in ${c.folder}, until ${when(c.previousKeptUntil)}`)) : null) : null,
      h('div', { class: 'bar end' },
        info && !c.selfMade ? h('button', { class: 'pill', type: 'button', onclick: backToSelfSigned }, 'Back to self-signed…') : null,
        h('button', { class: 'pill', type: 'button', onclick: uploadCert }, 'Use your own certificate…')));
  };
  const loadCert = async () => { try { showCert(await get('settings/certificate')); } catch (e) { fill(cert, h('div', { class: 'cap' }, 'Certificate'), h('ak-banner', { kind: 'bad' }, e.message)); } };
  async function backToSelfSigned() {
    if (await confirmDialog('The service makes a new certificate of its own and uses it at once. Browsers warn about it until it is trusted on each computer. Your certificate is kept beside it as cert.pem.bak.', { title: 'Back to a self-signed certificate?', ok: 'Use a self-signed certificate', danger: true,
      run: async () => { const now = await post('settings/certificate/self-signed'); showCert(now); if (now.note) toast(now.note, { kind: 'warn' }); } })) toast('The page uses a self-signed certificate again', { kind: 'ok' });
  }
  async function uploadCert() {
    let noted = '';
    const kind = h('ak-radio', { value: 'pem', label: 'What you have' }, h('option', { value: 'pem' }, 'A certificate and its key (PEM: .crt, .pem, .key)'), h('option', { value: 'pfx' }, 'One file with both (PFX or P12)'));
    const file = (accept) => h('input', { type: 'file', accept, class: 'cert-file' });
    const [crt, key, pfx] = [file('.pem,.crt,.cer,.txt'), file('.pem,.key,.txt'), file('.pfx,.p12')];
    const pass = h('ak-field', { type: 'password', label: 'Password of the file', autocomplete: 'off' });
    const line = (text, input, sub) => h('label', { class: 'cert-pick' }, h('span', {}, text, sub ? h('span', { class: 'sub' }, sub) : null), input);
    const pem = h('div', { class: 'cert-part' }, line('Certificate', crt, 'With the certificates that vouch for it after it, if there are any'), line('Private key', key, 'Not protected by a password'));
    const p12 = h('div', { class: 'cert-part', hidden: true }, line('PFX or P12 file', pfx), pass);
    kind.addEventListener('change', (e) => { if (e.target !== kind) return; pem.hidden = kind.value !== 'pem'; p12.hidden = kind.value === 'pem'; });
    const how = await formDialog({ title: 'Use your own certificate', body: [kind, pem, p12], enter: false, primary: { label: 'Check', async run() {
      let body;
      if (kind.value === 'pem') {
        const [c, k] = [crt.files[0], key.files[0]];
        if (!c || !k) throw new Error('Choose the certificate and its key.');
        if (c.size > 256 * 1024 || k.size > 64 * 1024) throw new Error('These files are too large for a certificate and a key.');
        body = { certificate: await c.text(), key: await k.text() };
      } else {
        const f = pfx.files[0];
        if (!f) throw new Error('Choose the PFX file.');
        if (f.size > 1024 * 1024) throw new Error('The file is too large for a certificate.');
        body = { pfx: await base64(f), password: pass.value };
      }
      // Checked first: nothing is replaced until it is confirmed with what the certificate says.
      const said = await post('settings/certificate', { ...body, check: true });
      const sure = await confirmDialog('', { title: 'Use this certificate?', ok: 'Use this certificate', wide: true,
        body: [said.warning ? h('ak-banner', { kind: 'warn' }, said.warning) : null, h('div', { class: 'group' }, certRows(said.certificate)), h('p', { class: 'hint' }, 'The certificate in use now is kept beside it as cert.pem.bak.')],
        run: async () => { const now = await post('settings/certificate', body); showCert(now); noted = now.note || ''; } });
      body = null;
      return sure ? undefined : false;
    } } });
    // One thing is said: the note of the service when it has one (the certificate is in use, but …), else that it is in use.
    if (how === 'saved') toast(noted || 'The page uses your certificate now', { kind: noted ? 'warn' : 'ok' });
  }

  const load = async () => {
    const { settings: cs } = await get('settings/connection');
    const url = h('ak-field', { value: cs.serverUrl, placeholder: 'https://vms.example.local' });
    const name = h('ak-field', { value: cs.username });
    const pass = h('ak-field', { type: 'password', placeholder: 'Leave empty to keep' });
    const untrusted = h('ak-switch', { checked: cs.acceptInvalidCertificates, label: 'Accept untrusted certificates' });
    const every = h('ak-number', { value: cs.reconcileIntervalSeconds, min: 10, max: 3600, step: 10, unit: 's' });
    const save = h('button', { class: 'pill primary', type: 'button' }, 'Save and connect');
    save.addEventListener('click', async () => {
      outcome.textContent = 'Connecting…';
      outcome.className = 'hint';
      save.disabled = true;
      try {
        const { signedOut, warning } = await put('settings/connection', { serverUrl: url.value.trim(), username: name.value.trim(), password: pass.value || null, acceptInvalidCertificates: untrusted.checked, reconcileIntervalSeconds: Number(every.value) || 60 });
        toast('Connected and saved', { kind: 'ok' });
        if (warning) toast(warning, { kind: 'warn' });
        outcome.textContent = '';
        if (signedOut) return void get('data/local').catch(() => {}); // another server: every session ended, the sign-in page follows
        await refreshStatus();
        await reloadAll(true);
        await load();
      } catch (e) {
        outcome.textContent = e.message;
        outcome.className = 'hint bad';
      } finally {
        save.disabled = false;
        keepFocus(save);
      }
    });
    fill(body, 
      h('div', { class: 'cap' }, 'Service account'),
      h('div', { class: 'group' },
        h('div', { class: 'row' }, h('span', { class: 'grow' }, 'Management server'), url),
        h('div', { class: 'row' }, h('span', { class: 'grow' }, 'User'), name),
        h('div', { class: 'row' }, h('span', { class: 'grow' }, 'Password'), pass),
        h('div', { class: 'row' }, h('span', { class: 'grow' }, 'Accept untrusted certificates'), untrusted),
        h('div', { class: 'row' }, h('span', { class: 'grow' }, 'Check Milestone every'), every),
      ),
      h('div', { class: 'bar end' }, save),
      h('div', { class: 'caprow' }, h('span', { class: 'cap' }, 'Recording servers'), check),
      recorders,
      cert,
      logging,
      helper,
      support,
      h('div', { class: 'cap' }, 'Signed in'),
      h('div', { class: 'group' }, h('div', { class: 'row' }, disc('user'), h('span', { class: 'grow' }, h('span', { class: 'title' }, S.user || '')), h('button', { class: 'pill', type: 'button', onclick: signOut }, 'Sign out'))),
    );
  };
  // ---- the log: how much it says and how large it gets
  const loadLogging = async () => {
    const now = await get('log/settings');
    const level = h('ak-select', { 'aria-label': 'Level', value: now.level }, [['error', 'Errors only'], ['warn', 'Warnings and errors'], ['info', 'Normal'], ['debug', 'Detailed']].map(([v, t]) => h('option', { value: v }, t)));
    const detail = h('ak-field', { value: now.parts.join(', '), placeholder: 'for example: milestone, live' });
    const fileMb = h('ak-number', { value: now.fileMb, min: 1, max: 200, step: 1, unit: 'MB' });
    const keepDays = h('ak-number', { value: now.keepDays, min: 1, max: 365, step: 1, unit: 'days' });
    const totalMb = h('ak-number', { value: now.totalMb, min: 10, max: 10000, step: 10, unit: 'MB' });
    const save = h('button', { class: 'pill primary', type: 'button' }, 'Save');
    save.addEventListener('click', async () => {
      if (save.classList.contains('busy')) return;
      save.classList.add('busy');
      await run(async () => {
        await put('log/settings', { level: level.value, parts: detail.value.split(/[\s,]+/).filter(Boolean), fileMb: Number(fileMb.value), keepDays: Number(keepDays.value), totalMb: Number(totalMb.value) });
        await loadLogging();
      }, 'Log settings saved');
      save.classList.remove('busy');
    });
    // Detail (the level Detailed, or the detail of some parts) ends by itself after an hour: the service says how long it still holds.
    const detailed = (now.level === 'debug' || now.parts.length > 0) && now.revertInSeconds != null;
    // Counted down while the page is open; when the time is up the section is read again (not under somebody's hands).
    const until = Date.now() + Math.max(2, now.revertInSeconds || 0) * 1000; // never at once: the service may still say Detailed with no second left
    const back = detailed ? h('span', { class: 'sub', role: 'status' }) : null;
    const count = () => {
      if (!back.isConnected && back.textContent) return clearInterval(counting);
      const left = until - Date.now();
      if (left > 0) { back.textContent = left < 60000 ? 'Back to Normal in less than a minute' : `Back to Normal in ${Math.round(left / 60000)} min`; return undefined; }
      if (logging.contains(document.activeElement)) return undefined;
      clearInterval(counting);
      return loadLogging().catch(() => {});
    };
    const counting = detailed ? setInterval(count, 5000) : null;
    if (detailed) count();
    fill(logging,
      h('div', { class: 'cap' }, 'Logging'),
      h('div', { class: 'group' },
        h('div', { class: 'row' }, h('span', { class: 'grow' }, h('span', {}, 'Level'), back), level),
        h('div', { class: 'row' }, h('span', { class: 'grow' }, 'Detail of these parts'), detail),
        h('div', { class: 'row' }, h('span', { class: 'grow' }, 'A new file after'), fileMb),
        h('div', { class: 'row' }, h('span', { class: 'grow' }, 'Keep files for'), keepDays),
        h('div', { class: 'row' }, h('span', { class: 'grow' }, 'All files together at most'), totalMb),
      ),
      h('div', { class: 'bar end' }, save));
  };

  // ---- the assistant: where its helper answers, on this computer (api/assistant.rs); empty is none
  const loadHelper = async () => {
    const now = await get('settings/assistant');
    const address = h('ak-field', { value: now.address, placeholder: 'for example: http://127.0.0.1:8080', 'aria-label': 'Address of the assistant' });
    const save = h('button', { class: 'pill primary', type: 'button' }, 'Save');
    save.addEventListener('click', async () => {
      if (save.classList.contains('busy')) return;
      save.classList.add('busy');
      await run(async () => {
        const saved = await put('settings/assistant', { address: address.value || '' });
        S.assistant = !!saved.address;
        await loadHelper();
      }, 'Assistant settings saved');
      save.classList.remove('busy');
    });
    fill(helper,
      h('div', { class: 'cap' }, 'Assistant'),
      h('div', { class: 'group' }, h('div', { class: 'row' }, h('span', { class: 'grow' }, 'Address of the assistant'), address)),
      h('div', { class: 'bar end' }, save));
  };

  // ---- the server report: one file with everything that helps to find a fault
  const days = h('ak-select', { 'aria-label': 'Days of logs', value: '3' }, [1, 3, 7, 14].map((d) => h('option', { value: String(d) }, d === 1 ? '1 day' : `${d} days`)));
  const anonymise = h('ak-switch', { label: 'Anonymise names and addresses' });
  const download = h('button', { class: 'pill primary', type: 'button' }, 'Download');
  download.addEventListener('click', async () => {
    if (download.classList.contains('busy')) return;
    download.classList.add('busy');
    download.textContent = 'Putting it together…';
    await run(async () => {
      const made = await post('settings/report', { days: Number(days.value) || 3, anonymise: anonymise.checked });
      // The file is fetched once, by this link; the service deletes it afterwards.
      const a = h('a', { href: `api/settings/report/${made.id}`, download: made.name, hidden: true });
      document.body.append(a);
      a.click();
      setTimeout(() => a.remove(), 2000);
      toast(`${made.name} · ${size(made.size)}`, { kind: 'ok' });
    });
    download.textContent = 'Download';
    download.classList.remove('busy');
  });
  fill(support,
    h('div', { class: 'cap' }, 'Server report'),
    h('div', { class: 'group' },
      h('div', { class: 'row' }, h('span', { class: 'grow' }, 'Days of logs'), days),
      h('div', { class: 'row' }, h('span', { class: 'grow' }, 'Anonymise names and addresses'), anonymise),
    ),
    h('div', { class: 'bar end' }, download));

  run(load);
  loadCert();
  run(loadLogging);
  run(loadHelper);
  return { update: () => true };
}
