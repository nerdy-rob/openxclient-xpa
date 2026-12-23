// The side of the Configuration: a rail of the areas (Overview, Servers, Rules and events, Devices, Security, System) and beside it
// the tree of the chosen area. Selecting opens a page, the right mouse button opens what can be done, users, groups and devices are
// dragged onto their targets. A search looks through every area.
import { h, ic, icon, disc, plural, toast, byName, byNameOf } from './util.js';
import { post, del } from './api.js';
import { S, CAM_TONE, can, user, groupsOf, membersOf, warningsOf, rolesOf, groupUseText, isAdminRole, withoutAdmins, isOffShift, onShift, isDisabled, sortedUsers, reloadAll, reloadLocal } from './state.js';
import { menuAt, isMenuKey, confirmDialog, working, progressDialog } from './ui.js';
import * as dialogs from './dialogs.js';
import { lastStatus, trouble, camerasIn, hardwareIn, cameraById, hardwareStarting } from './status.js';
import { isStarting } from './live.js';
import * as devadmin from './devadmin.js';
import { rulesNode, rxActions, needKind, reloadKinds, EVENT_KINDS, EVENTS_KEY } from './rules.js';
import { serversData, failoverGroupOf, reachOf, newFailoverGroup, deleteFailoverGroup } from './servers.js';

const CAM_WORD = { offline: 'offline', unlicensed: 'not licensed', disabled: 'disabled', unknown: 'unknown' };

// Open at the start: only what stays short. Roles and user groups can be hundreds of rows.
// System stays closed; opened, it shows the pages of its two folders at once.
const open = new Set(['security', 'usersroot', 'works', 'openxclient', 'milestone', 'servers', 'recorders', 'devices']);
const picked = new Set(); // keys of the rows chosen with Ctrl or Shift: users, devices, hardware, device groups
let barred = new Set(); // the rows whose bar of the selection is shown already
const CHOOSABLE = new Set(['user', 'camera', 'device', 'hardware', 'devgroup']);
let current = '';
let term = '';
let root = null;
let go = () => {};
let nodes = new Map();
let lastPicked = '';
let rail = null;
// The area whose tree stands beside the rail: kept per tab, so a reload shows the same one.
const AREA = 'oxc.area';
let area = (() => { try { return sessionStorage.getItem(AREA) || 'servers'; } catch { return 'servers'; } })();
const SHORT = { rx: 'Rules' }; // the words under the rail buttons, where the area's name is too long for 10 px

const userTip = (u) => [u.account, u.kind !== 'Windows' && isDisabled(u.sid) ? 'Deactivated: cannot sign in to Milestone' : null, rolesOf(u.sid).length ? `Roles: ${rolesOf(u.sid).join(', ')}` : 'No roles', ...warningsOf(u.sid).map((w) => `⚠ ${w.text}`)].filter(Boolean).join('\n');

// Only what is out of the ordinary stands out: a warning orange, a deactivated user dimmed.
function userNode(prefix, u, extra = {}) {
  if (!extra.sub && isOffShift(u.sid)) extra = { ...extra, sub: 'off shift' };
  else if (!extra.sub && onShift(u.sid)) extra = { ...extra, sub: 'on shift', subOn: true };
  return { key: `${prefix}/user:${u.sid}`, kind: 'user', title: u.displayName, icon: u.kind === 'Windows' ? 'windows' : 'user', warn: warningsOf(u.sid).length > 0, tone: u.kind !== 'Windows' && isDisabled(u.sid) ? 'off' : '', tip: userTip(u), user: u, search: u.account, ...extra };
}

// A camera that was just added or enabled turns until its recording server runs it: never the "disabled" of a moment ago.
const comes = (c) => isStarting(c.id) && c.state !== 'online';
const camNode = (prefix, c) => ({ key: `${prefix}/cam:${c.id}`, kind: 'camera', title: c.name, icon: 'cctv', camera: c, tone: comes(c) ? '' : CAM_TONE[c.state] || '', busy: comes(c),
  tip: [c.name, comes(c) ? 'Starting…' : c.reason || CAM_WORD[c.state] || (c.recording ? 'Online, recording' : 'Online'), c.hardwareName, c.address].filter(Boolean).join('\n') });

/** How a hardware is, from its cameras: [tone, why]. */
function hardwareState(x, own) {
  if (!x.enabled) return ['off', 'Disabled'];
  const n = (state) => own.filter((c) => c.state === state).length;
  if (!own.length) return ['', 'No cameras'];
  if (n('offline')) return ['bad', `${n('offline')} of ${plural(own.length, 'camera')} offline`];
  if (n('online') === own.length) return ['ok', own.length === 1 ? 'Its camera is online' : `All ${own.length} cameras online`];
  return [n('online') ? 'ok' : 'off', [['online', 'online'], ['unlicensed', 'not licensed'], ['disabled', 'disabled'], ['unknown', 'unknown']].filter(([k]) => n(k)).map(([k, word]) => `${n(k)} ${word}`).join(', ')];
}

function recorderNode(r) {
  const key = `status/recorder:${r.id}`;
  const cams = [...camerasIn(r.id)].sort(byNameOf);
  const byId = new Map(cams.map((c) => [c.id, c]));
  const hardware = [...hardwareIn(r.id)].sort((x, y) => byNameOf(x, y) || byName(x.address, y.address));
  const names = hardware.reduce((by, x) => by.set(x.name, (by.get(x.name) || 0) + 1), new Map());
  const where = (x) => (x.address || '').replace(/^https?:\/\//i, '').replace(/\/$/, '');
  // The hardware stands right under its recording server, each with its own cameras.
  const kids = hardware.map((x) => {
    const own = x.cameraIds.map((id) => byId.get(id)).filter(Boolean).sort(byNameOf);
    const busy = hardwareStarting(x.id);
    const [tone, why] = busy ? ['', 'Starting…'] : hardwareState(x, own);
    // Several of the same name are told apart by their address.
    return { key: `${key}/hw:${x.id}`, kind: 'hardware', title: x.name, icon: 'chip', hardware: x, tone, busy, sub: names.get(x.name) > 1 ? where(x) : '', search: `${x.address} ${x.model}`,
      tip: [x.name, why, x.model, x.address].filter(Boolean).join('\n'), kids: own.map((c) => camNode(`${key}/hw:${x.id}`, c)) };
  });
  return { key, kind: 'status', title: r.name, icon: 'server', recorder: r, sub: trouble(r), warn: !!trouble(r), kids,
    tip: [r.name, trouble(r), `${hardware.length} hardware · ${plural(cams.length, 'camera')}`].filter(Boolean).join('\n') };
}

// ---------- device groups: per kind of device the groups of Milestone, nested, with their devices

const note = (key, title, tip = '') => ({ key, kind: 'note', title, icon: 'info', tone: 'off', tip });

function deviceGroupNode(k, g) {
  const key = `dg:${k.kind}:${g.id}`;
  const member = (d) => {
    const c = k.kind === 'cameras' ? cameraById(d.id) : null;
    const base = c ? camNode(key, c) : { key: `${key}/${k.kind === 'cameras' ? 'cam' : `dev:${k.kind}`}:${d.id}`, kind: k.kind === 'cameras' ? 'camera' : 'device', title: d.name, icon: k.icon, camera: k.kind === 'cameras' ? d : null,
      tone: d.enabled ? '' : 'off', tip: [d.name, d.enabled ? null : 'Disabled'].filter(Boolean).join('\n') };
    return { ...base, device: { id: d.id, name: d.name, enabled: d.enabled }, devKind: k.kind, inDevGroup: g };
  };
  return { key, kind: 'devgroup', devKind: k.kind, devGroup: g, title: g.name, icon: 'folder', warn: g.devices.length >= devadmin.GROUP_LIMIT,
    tip: [g.name, g.description, g.devices.length >= devadmin.GROUP_LIMIT ? `Milestone advises fewer than ${devadmin.GROUP_LIMIT} devices in a group` : null].filter(Boolean).join('\n'),
    kids: [...g.groups.map((x) => deviceGroupNode(k, x)), ...g.devices.map(member)] };
}

/** "Devices": a node per kind. Its groups are read when it is first opened (see row()) and after every change. A reading that failed is one row that says so, with the reason as its tip, until somebody refreshes. */
function devicesNode() {
  return { key: 'devices', kind: 'category', title: 'Devices', icon: 'shapes', kids: [...devadmin.DEVICE_KINDS.map((k) => {
    const groups = devadmin.deviceGroups(k.kind);
    const key = `dev:${k.kind}`;
    return { key, kind: 'devkind', devKind: k.kind, title: k.title, icon: k.icon,
      kids: groups ? (groups.length ? groups.map((g) => deviceGroupNode(k, g)) : [note(`${key}/none`, 'No groups yet')]) : [devadmin.groupsError(k.kind) ? note(`${key}/failed`, 'Could not read the groups. Press F5 to try again.', devadmin.groupsError(k.kind)) : note(`${key}/wait`, 'Reading…')] };
  }),
  // Every camera as one table with its figures and downtime (camreport.js).
  { key: 'camreport', kind: 'page', title: 'Camera report', icon: 'pulse' }] };
}

/** "Servers", as Management Client has them: the recording servers with their hardware, the failover servers in their groups, the mobile servers. */
function serversNode() {
  const recorders = [...(lastStatus()?.recorders || [])].sort(byNameOf);
  const s = serversData();
  const one = (x, key, icon = 'server') => { const [tone, why] = reachOf(x); return { key, kind: 'server', title: x.name, icon, tone, tip: [x.name, why, x.hostName || x.address].filter(Boolean).join('\n'), search: x.hostName || x.address || '' }; };
  const groups = [...(s?.failover?.groups || [])].sort(byNameOf);
  const loose = [...(s?.failover?.ungrouped || [])].sort(byNameOf);
  const wait = (key) => (s ? [] : [note(`${key}/wait`, 'Reading…')]);
  return { key: 'servers', kind: 'category', title: 'Servers', icon: 'server', kids: [
    // Right under each recording server its hardware, each with its own cameras. The colour of an icon says how it is, the tip says why.
    { key: 'recorders', kind: 'serverfolder', title: 'Recording servers', icon: 'folder', kids: recorders.map(recorderNode) },
    { key: 'failover', kind: 'serverfolder', title: 'Failover servers', icon: 'folder', kids: [
      ...groups.map((g) => ({ key: `fo:group:${g.id}`, kind: 'fogroup', foGroup: g, title: g.name, icon: 'folder', tip: [g.name, g.description].filter(Boolean).join('\n'), kids: g.servers.map((x) => one(x, `fo:server:${x.id}`)) })),
      ...(loose.length ? [{ key: 'fo:none', kind: 'category', title: 'Not in a group', icon: 'folder', kids: loose.map((x) => one(x, `fo:server:${x.id}`)) }] : []), ...wait('failover')] },
    { key: 'mobile', kind: 'serverfolder', title: 'Mobile servers', icon: 'folder', kids: [...[...(s?.mobile || [])].sort(byNameOf).map((x) => one(x, `mobile:${x.id}`)), ...wait('mobile')] },
  ] };
}

function build() {
  const d = S.data;
  const basic = d.users.filter((u) => u.kind !== 'Windows');
  const windows = d.users.filter((u) => u.kind === 'Windows');
  const ungrouped = d.users.filter((u) => !groupsOf(u.sid).length);
  const warned = d.users.filter((u) => warningsOf(u.sid).length);
  const category = (key, title, icon, list, extra = {}) => ({ key, kind: 'category', title, icon, kids: sortedUsers(list).map((u) => userNode(key, u)), ...extra });

  const groups = d.groups.map((g) => ({
    key: `group:${g.id}`, kind: 'group', title: g.name, icon: 'group', tip: groupUseText(g), group: g,
    kids: sortedUsers(g.members).map((m) => userNode(`group:${g.id}`, user(m.sid) || m, { inGroup: g })),
  }));

  const roles = d.roles.map((r) => {
    const members = membersOf(r.id).map((m) => user(m.sid)).filter(Boolean);
    return { key: `role:${r.id}`, kind: 'role', title: r.name, icon: 'shield', role: r, kids: sortedUsers(members).map((u) => userNode(`role:${r.id}`, u, { inRole: r })) };
  });

  return [
    // The dashboard, with nothing under it. The recording servers as last read (see status.js) are under
    // "Servers"; all cameras are on the page of "Cameras" under "Devices", and in its groups.
    { key: 'overview', kind: 'status', title: 'Overview', icon: 'dashboard' },
    serversNode(),
    rulesNode(), // owner's decision: between Servers and Devices
    devicesNode(),
    // What OpenXClient keeps itself (user groups and what follows from them, work schedules, reports, Activity,
    // the log, the connection) is shown to administrators of Milestone only: the service gives it to nobody else.
    // Users, roles and work schedules stand together under "Security", as Roles and Basic users do in Milestone's own Management Client.
    { key: 'security', kind: 'category', title: 'Security', icon: 'lock', kids: [
    // What is wrong with users stands once, on top; the groups and roles they are in do not repeat it.
    ...(S.admin && warned.length ? [category('users:warnings', 'Warnings', 'warn', warned, { warn: true })] : []),
    { key: 'usersroot', kind: 'usersroot', title: 'Users', icon: 'group', kids: [
      category('users:basic', 'Basic users', 'user', basic, { menu: 'basic' }),
      category('users:windows', 'Windows users', 'windows', windows, { menu: 'windows' }),
      ...(S.admin ? [category('users:ungrouped', 'Not in any group', 'user', ungrouped),
        { key: 'groups', kind: 'groups', title: 'User groups', icon: 'folder', kids: groups }] : []),
    ] },
    { key: 'roles', kind: 'roles', title: 'Roles', icon: 'shield', kids: roles },
    ...(S.admin ? [{ key: 'works', kind: 'works', title: 'Work schedules', icon: 'calendar', kids: (d.work?.schedules || []).map((w) => ({
      key: `work:${w.id}`, kind: 'work', title: w.name, icon: 'calendar', sub: !w.enabled ? 'off' : w.onDuty.length ? 'on shift' : '', subOn: w.enabled && w.onDuty.length > 0, work: w,
    })) },
    { key: 'idp', kind: 'page', title: 'External identity provider', icon: 'login' }] : []),
    ] },
    { key: 'system', kind: 'category', title: 'System', icon: 'cog', kids: [
      ...(S.admin ? [{ key: 'openxclient', kind: 'category', title: 'OpenXClient', icon: 'folder', kids: [
        { key: 'reports', kind: 'page', title: 'Reports', icon: 'chart' },
        { key: 'activity', kind: 'page', title: 'Activity', icon: 'history' },
        { key: 'log', kind: 'page', title: 'Log', icon: 'info' },
        { key: 'connection', kind: 'page', title: 'Connection', icon: 'cog' },
      ] }] : []),
      // Read live from Milestone (XProtect 2026 R1 and newer).
      { key: 'milestone', kind: 'category', title: 'Milestone', icon: 'folder', kids: [
        { key: 'mslog:audit', kind: 'page', title: 'Audit log', icon: 'history' },
        { key: 'mslog:system', kind: 'page', title: 'System log', icon: 'info' },
        { key: 'licenses', kind: 'page', title: 'License information', icon: 'tag' },
      ] },
    ] },
  ];
}

// ---------- what is wrong below a row: a state icon on a folded row and on the area's rail button

/** What is wrong with a row itself: [tone, words], or null. A hardware says nothing of its own: its cameras say it. */
function problemOf(n) {
  if (n.key === 'users:warnings') return ['warn', `${n.kids.length === 1 ? 'One user has' : `${n.kids.length} users have`} a warning`]; // said once, by the node Warnings
  if (n.kind === 'category' || n.kind === 'hardware' || n.kind === 'note' || n.user) return null; // a user's warning is said on its row and under Warnings, not on every group and role it is in
  if (n.recorder) { const t = trouble(n.recorder); return t ? [t === 'not connected' ? 'bad' : 'warn', `${n.title}: ${t}`] : null; }
  if (n.tone === 'bad') return ['bad', `${n.title}: ${n.sub || CAM_WORD.offline}`];
  if (n.warn) return ['warn', `${n.title}: ${n.sub || (n.devGroup ? `Milestone advises fewer than ${devadmin.GROUP_LIMIT} devices in a group` : 'warning')}`];
  return null;
}
/** Everything wrong below a node, once each (a user is shown under several groups and roles). A recording server that is not connected says it for all it holds. */
function problemsIn(n, out = new Map()) {
  for (const k of n.kids || []) {
    const p = problemOf(k);
    if (p && !out.has(p[1])) out.set(p[1], p[0]);
    if (!(p && k.recorder && p[0] === 'bad')) problemsIn(k, out);
  }
  return out;
}
/** The state icon for what is wrong below `n`: red for what is down, orange for a warning; the tip names what. `own`: what the row says of itself already. */
function marker(n, cls, own = '') {
  const all = problemsIn(n);
  if (!all.size || own === 'bad') return null;
  const tone = [...all.values()].includes('bad') ? 'bad' : 'warn';
  if (own === 'warn' && tone === 'warn') return null;
  const lines = [...all].filter(([, t]) => t === tone).map(([text]) => text);
  const tip = lines.length > 8 ? [...lines.slice(0, 8), `and ${lines.length - 8} more`].join('\n') : lines.join('\n');
  return h('span', { class: `${cls} t-${tone}`, role: 'img', 'aria-label': `${tone === 'bad' ? 'Problem' : 'Warning'}: ${lines.join(', ')}`, 'data-tip': tip, prop: { innerHTML: ic(tone === 'bad' ? 'error' : 'warn') } });
}

/** Keeps what matches the search, with the path to it. */
function filter(list) {
  const low = term.trim().toLowerCase();
  if (!low) return list;
  const keep = (n) => {
    const kids = (n.kids || []).map(keep).filter(Boolean);
    const hit = n.title.toLowerCase().includes(low) || (n.search || '').toLowerCase().includes(low);
    if (!hit && !kids.length) return null;
    return { ...n, kids: kids, forced: kids.length > 0 };
  };
  return list.map(keep).filter(Boolean);
}

/** Whether this is the row of the open page. A device other than a camera that was opened from its hardware has no row there: its hardware is marked. */
const isCurrent = (n) => n.key === current || (n.kind === 'hardware' && current.startsWith(`${n.key}/dev:`));

function row(n, depth) {
  const has = n.kids && n.kids.length > 0;
  const isOpen = has && (n.forced || open.has(n.key));
  // Only what can be dropped somewhere by this user is dragged: users and user groups by administrators, devices onto device groups.
  const draggable = ((n.kind === 'user' || n.kind === 'group') && S.admin) || ((n.kind === 'camera' || n.kind === 'device' || n.kind === 'hardware') && can('management'));
  const chosen = picked.has(n.key);
  if (n.kind === 'rxkind' && isOpen) needKind(n.rxKind);
  if (n.kind === 'devkind' && isOpen) devadmin.needGroups(n.devKind); // read when first opened; not again by itself after a failure
  const el = h('div', {
    class: `tn${isCurrent(n) ? ' cur' : ''}${picked.has(n.key) ? ' sel' : ''}${(isCurrent(n) || picked.has(n.key)) && !barred.has(n.key) ? ' fresh' : ''}${n.warn ? ' warn' : ''}${n.on ? ' on' : ''}${n.tone ? ` is-${n.tone}` : ''}${n.kind === 'note' ? ' note' : ''}`, role: 'treeitem', tabindex: isCurrent(n) ? '0' : '-1',
    'aria-expanded': has ? String(isOpen) : null, 'aria-selected': String(isCurrent(n) || chosen), draggable: draggable ? 'true' : null, 'data-tip': n.tip || null, dataset: { key: n.key },
  },
    icon('chevron', `tw${has ? '' : ' none'}`),
    icon(n.icon, 'ti'),
    h('span', { class: 'tt' }, n.title),
    n.busy ? h('span', { class: 'tb', role: 'status', 'aria-label': 'Starting', prop: { innerHTML: ic('spinner') } }) : null,
    n.sub ? h('span', { class: `ts${n.subOn ? ' on' : ''}` }, n.sub) : null,
    has && !isOpen ? marker(n, 'tmk', problemOf(n)?.[0] || (n.tone === 'bad' ? 'bad' : n.warn ? 'warn' : '')) : null, // a folded branch says what is wrong inside it, unless the row says as much itself
  );
  el.style.setProperty('--d', depth);
  nodes.set(n.key, n);
  return isOpen ? [el, h('div', { class: 'tk', role: 'group' }, n.kids.flatMap((k) => row(k, depth + 1)))] : [el];
}

/** The rows of the tree as this user has them, unfiltered and all open: what the smart bar finds in the Configuration. */
export const allNodes = () => build();

/** The area that holds a key: the first of the nodes above it, else the key itself; Overview is no area. */
function areaOf(key, above) {
  const head = key.split('/')[0];
  if (head === 'overview' || key === 'status') return '';
  if (head === 'status') return 'servers';
  return above[0] || head;
}

const chooseArea = (key) => {
  area = key;
  try { sessionStorage.setItem(AREA, key); } catch { /* not kept */ }
};

/** The rail: a button per area, the one of the open page marked as the tree marks its row. Overview opens its page; an area shows its tree. */
function paintRail(all) {
  if (!rail) return;
  const had = rail.contains(document.activeElement) ? document.activeElement.dataset.area : null;
  const onOverview = current === 'overview' || current === 'status';
  rail.replaceChildren(...all.map((n, i) => {
    const on = n.key === 'overview' ? onOverview : n.key === area && !onOverview;
    const shown = n.key === area && onOverview && !term.trim(); // its tree stays beside the rail while the Overview is open (a search shows every area)
    return h('button', { class: `rb${on ? ' on' : ''}${shown ? ' shown' : ''}`, type: 'button', role: 'tab', 'aria-selected': String(on), 'aria-label': n.title, 'data-tip': `${n.title} (Alt+${i + 1})`,
      tabindex: on ? '0' : '-1', dataset: { area: n.key } },
    h('span', { class: 'rbi' }, icon(n.icon, 'ti'), n.kids ? marker(n, 'rbk') : null),
    h('span', { class: 'rbl' }, SHORT[n.key] || n.title));
  }));
  if (!rail.querySelector('[tabindex="0"]')) rail.querySelector('.rb.on, .rb.shown, .rb')?.setAttribute('tabindex', '0');
  if (had) rail.querySelector(`[data-area="${CSS.escape(had)}"]`)?.focus({ preventScroll: true });
}

/** Presses a rail button: Overview opens its page, an area shows its tree beside the rail. */
function pressArea(key) {
  if (key === 'overview') return go('overview');
  chooseArea(key);
  paint();
  return undefined;
}

export function paint() {
  if (!root) return;
  nodes = new Map();
  const top = root.scrollTop;
  const had = root.contains(document.activeElement) ? document.activeElement.dataset.key : null;
  const all = build();
  if (!all.some((n) => n.key === area && n.kids)) chooseArea('servers');
  paintRail(all);
  // Searching looks through every area: the hits stand under the name of their area. Else the tree of the chosen area alone.
  const head = (n) => h('h2', { class: 'tarea' }, n.title);
  const shown = term.trim()
    ? filter(all.filter((n) => n.kids)).flatMap((n) => [head(n), ...n.kids.flatMap((k) => row(k, 0))])
    : all.filter((n) => n.key === area).flatMap((n) => [head(n), ...n.kids.flatMap((k) => row(k, 0))]);
  root.replaceChildren(...(shown.length ? shown : [h('p', { class: 'tnone' }, 'Nothing found')]));
  for (const k of [...picked]) if (!nodes.has(k)) picked.delete(k); // what is gone from the tree is not chosen any more
  root.classList.toggle('choosing', picked.size > 0);
  barred = new Set([current, ...picked]); // their bars are in: painting the tree again does not slide them in again
  root.scrollTop = top;
  // Tab always finds the tree: when the open row is folded away or filtered out, the first row takes its place.
  if (!root.querySelector('.tn[tabindex="0"]')) root.querySelector('.tn')?.setAttribute('tabindex', '0');
  // The row that had the focus has it again: the keys (F2, Del, arrows) go on where they were.
  if (had) root.querySelector(`.tn[data-key="${CSS.escape(had)}"]`)?.focus({ preventScroll: true });
}

/** The nodes above a device group ("dg:<kind>:<id>"): Devices, its kind, the groups it is in. */
function devGroupWay(head) {
  const at = head.indexOf(':', 3);
  const kind = head.slice(3, at);
  return ['devices', `dev:${kind}`, ...(devadmin.findGroup(kind, head.slice(at + 1))?.above || []).map((g) => `dg:${kind}:${g.id}`)];
}

/** Marks a node as the open one and shows the way to it. */
export function select(key, { follow = true } = {}) {
  // A camera opened by its recording server alone is shown where the tree has it: under its hardware.
  const direct = /^status\/recorder:([^/]+)\/cam:(.+)$/.exec(key);
  const hw = direct && hardwareIn(direct[1]).find((x) => x.cameraIds.includes(direct[2]));
  if (hw) key = `status/recorder:${direct[1]}/hw:${hw.id}/cam:${direct[2]}`;
  current = key;
  picked.clear();
  const parts = key.split('/');
  const head = parts[0];
  const above = head.startsWith('dev:') || head === 'camreport' ? ['devices'] : head.startsWith('dg:') ? devGroupWay(head) : head.startsWith('users:') || head === 'groups' ? ['security', 'usersroot'] : head.startsWith('group:') ? ['security', 'usersroot', 'groups'] : head.startsWith('role:') || ['usersroot', 'roles', 'works', 'idp'].includes(head) ? ['security', ...(head.startsWith('role:') ? ['roles'] : [])] : head.startsWith('work:') ? ['security', 'works'] : ['activity', 'connection', 'reports', 'log'].includes(head) ? ['system', 'openxclient'] : head.startsWith('mslog:') || head === 'licenses' ? ['system', 'milestone']
    : ['recorders', 'failover', 'mobile'].includes(head) ? ['servers'] : head.startsWith('mobile:') ? ['servers', 'mobile'] : head.startsWith('fo:group:') ? ['servers', 'failover']
    : head.startsWith('fo:server:') ? ['servers', 'failover', failoverGroupOf(head.slice(10)) ? `fo:group:${failoverGroupOf(head.slice(10)).id}` : 'fo:none']
    : head.startsWith('rx:') ? ['rx', ...(EVENT_KINDS.has(head.slice(3)) ? [EVENTS_KEY] : [])] : [];
  const at = areaOf(key, above);
  if (at && follow) chooseArea(at); // the rail goes to the area that holds the page, not when the same page is drawn again
  for (const k of parts.length > 1 ? [...above, head] : above) open.add(k);
  if (head.startsWith('dev:')) open.add(head); // the page of a kind of device lists its groups: the tree shows them too
  if (head === 'status') {
    // A recording server, its hardware and its cameras are under "Servers".
    open.add('servers');
    open.add('recorders');
    if (parts.length > 2) {
      // The way to a camera or a hardware: its recording server, and for a camera its hardware.
      const [recorder, hw, last] = [parts.slice(0, 2).join('/'), parts.find((p) => p.startsWith('hw:')), parts[parts.length - 1]];
      open.add(recorder);
      if (hw && last.startsWith('cam:')) open.add(`${recorder}/${hw}`);
    }
  }
  paint();
  root?.querySelector('.tn.cur')?.scrollIntoView({ block: 'nearest' });
}

export function search(text) {
  term = text;
  paint();
}

// ---------- what a press does

function activate(n) {
  if (n.kind === 'camera' || n.kind === 'device') return go(n.key);
  if (n.kind === 'user' || n.kind === 'role' || n.kind === 'page' || n.kind === 'work' || n.kind === 'server' || n.kind === 'rxitem') return go(n.key);
  // A folder opens its list on the right and its children here.
  if (n.kind === 'roles' || n.kind === 'groups' || n.kind === 'works' || n.kind === 'status' || n.kind === 'hardware' || n.kind === 'devkind' || n.kind === 'devgroup' || n.kind === 'serverfolder' || n.kind === 'fogroup' || n.kind === 'rxkind' || (n.kind === 'category' && (n.key.startsWith('users:') || n.key === 'devices'))) {
    if (current === n.key) return toggle(n); // a second press folds it again
    open.add(n.key);
    return go(n.key);
  }
  return toggle(n);
}

function toggle(n) {
  if (!n.kids?.length) return;
  if (open.has(n.key)) open.delete(n.key);
  else open.add(n.key);
  paint();
}

const removeFromGroup = (u, g) => working(`Removing ${u.displayName} from “${g.name}”…`, async () => { await post(`groups/${g.id}/members/remove`, { sids: [u.sid] }); await reloadLocal(); }, `Removed ${u.displayName} from “${g.name}”`);
const removeFromRole = (u, r) => working(`Removing ${u.displayName} from “${r.name}”…`, async () => { await del(`roles/${r.id}/members/${u.sid}`); await reloadAll(); }, `Removed ${u.displayName} from “${r.name}”`);

// A delete is confirmed in a dialog whose button does it: the dialog stays until the tree has
// lost the row, and stays open with the reason should Milestone refuse.
async function deleteUser(u) {
  if (!(await confirmDialog('The basic user is deleted in Milestone.', { title: `Delete user “${u.displayName}”?`, ok: 'Delete user', danger: true,
    run: async () => { await del(`basicusers/${u.sid}`); await reloadAll(); if (current.endsWith(`user:${u.sid}`)) go('users:basic'); } }))) return;
  toast(`Deleted basic user “${u.displayName}”`, { kind: 'ok' });
}

/** Several basic users, after one question that names them all, one after another. */
export async function deleteUsers(users) {
  users = [...new Map(users.map((u) => [u.sid, u])).values()]; // the same user may be chosen under two groups
  if (users.length === 1) return deleteUser(users[0]);
  const body = h('div', { class: 'group ask-list' }, users.map((u) => h('div', { class: 'row' }, disc('user'), h('span', { class: 'grow' }, h('span', { class: 'title' }, u.displayName)))));
  if (!(await confirmDialog('The basic users are deleted in Milestone.', { title: `Delete ${users.length} users?`, ok: `Delete ${users.length} users`, danger: true, body }))) return;
  const { failed, left } = await progressDialog({ title: `Deleting ${users.length} users`, items: users, name: (u) => u.displayName, doing: 'deleting',
    job: (u) => del(`basicusers/${u.sid}`),
    after: async ({ done }) => { await reloadAll(); forget(); if (done.some((u) => current.endsWith(`user:${u.sid}`))) go('users:basic'); } });
  if (!failed.length && !left) toast(`Deleted ${users.length} basic users`, { kind: 'ok' });
}

const deleteRole = (r) => dialogs.deleteRole(r, () => current.split('/')[0] === `role:${r.id}`);

export async function deleteWork(w) {
  if (!(await confirmDialog('Users it deactivated can sign in again.', { title: `Delete work schedule “${w.name}”?`, ok: 'Delete', danger: true,
    run: async () => { await del(`workschedules/${w.id}`); await reloadLocal(); if (current === `work:${w.id}`) go('works'); } }))) return;
  toast(`Deleted work schedule “${w.name}”`, { kind: 'ok' });
}

/** What is being dragged out of the tree right now: { users }, { group } or { devices, devKind }. */
export const dragged = () => drag;
// The row a drag started on may be painted away before it ends: the document always hears the end.
document.addEventListener('dragend', () => { drag = null; });
// A drag that did not start in the tree (a file, a text from elsewhere) carries nothing of ours: what an
// earlier drag left behind (its row was painted away before it ended) is not dropped with it.
const OURS = 'application/x-openxclient';
document.addEventListener('dragenter', (e) => { if (drag && !e.dataTransfer?.types?.includes(OURS)) drag = null; }, true);
document.addEventListener('drop', () => setTimeout(() => { drag = null; }, 0));

function addWindows() {
  if (!S.data.groups.length) return toast('Create a user group first. Windows accounts are added to a group.', { kind: 'bad' });
  return dialogs.windowsAccounts();
}

function actions(n) {
  const newUser = { label: 'New basic user…', icon: 'plus', run: () => dialogs.basicUser({}) };
  const newWindows = { label: 'Add Windows accounts…', icon: 'windows', run: addWindows };
  const newGroup = { label: 'New user group…', icon: 'plus', run: () => dialogs.userGroup({}) };
  // User groups, work schedules and Windows accounts are OpenXClient's own, and Milestone lets only administrators
  // change users and roles: all of that is offered to administrators only. What Milestone may allow somebody else
  // (devices, hardware, servers) is offered unless it is known to refuse it (`can`).
  const own = S.admin;
  switch (n.kind) {
    case 'usersroot': return [own && newUser, own && newWindows, own && newGroup];
    case 'category': return n.menu === 'basic' ? [own && newUser] : n.menu === 'windows' ? [own && newWindows] : [];
    case 'status': return n.recorder ? devadmin.recorderActions(n.recorder) : [];
    case 'serverfolder': return n.key === 'failover' && can('management') ? [{ label: 'New failover group…', icon: 'plus', run: newFailoverGroup }] : [];
    case 'fogroup': return can('management') ? [{ label: 'New failover group…', icon: 'plus', run: newFailoverGroup }, { label: 'Delete group…', icon: 'trash', danger: true, run: () => deleteFailoverGroup(n.foGroup) }] : [];
    case 'rxkind': case 'rxitem': return rxActions(n);
    case 'hardware': return devadmin.hardwareActions(n.hardware); // asks Milestone first what this hardware can do
    case 'devkind': return [can('management') && { label: 'New group…', icon: 'plus', run: () => devadmin.newGroup(n.devKind) }];
    case 'devgroup': return devadmin.groupActions(n.devKind, n.devGroup);
    case 'camera': case 'device': return [...(n.kind === 'camera' ? devadmin.cameraActions(n.camera, n.key) : devadmin.deviceActions(n.devKind, n.device, n.key)), n.inDevGroup && can('management') && { label: `Remove from “${n.inDevGroup.name}”`, icon: 'minus', run: () => devadmin.removeFromGroup(n.devKind, n.inDevGroup, [n.device]) }];
    case 'groups': return [own && newGroup];
    case 'roles': return [own && { label: 'New role…', icon: 'plus', run: () => dialogs.newRole() }];
    case 'works': return [own && { label: 'New work schedule…', icon: 'plus', run: () => dialogs.newWorkSchedule() }];
    case 'work': return [own && { label: 'Delete work schedule…', icon: 'trash', danger: true, run: () => deleteWork(n.work) }];
    case 'group': return !own ? [] : [{ label: 'Edit group…', icon: 'edit', run: () => dialogs.userGroup({ existing: n.group }) }, { label: 'Delete group…', icon: 'trash', danger: true, run: () => dialogs.deleteGroup(n.group) }];
    case 'user': return !own ? [] : [
      { label: n.user.kind === 'Windows' ? 'Edit groups…' : 'Edit user…', icon: 'edit', run: () => dialogs.basicUser({ existing: n.user }) },
      n.inGroup && { label: `Remove from “${n.inGroup.name}”`, icon: 'minus', run: () => removeFromGroup(n.user, n.inGroup) },
      n.inRole && { label: `Remove from “${n.inRole.name}”`, icon: 'minus', run: () => removeFromRole(n.user, n.inRole) },
      n.user.kind !== 'Windows' && { label: 'Delete user…', icon: 'trash', danger: true, run: () => deleteUser(n.user) },
    ];
    case 'role': return !own ? [] : [{ label: 'Members…', icon: 'group', run: () => dialogs.roleMembers(n.role) }, !isAdminRole(n.role) && { label: 'Delete role…', icon: 'trash', danger: true, run: () => deleteRole(n.role) }];
    default: return [];
  }
}

// ---------- several rows at once

/** The rows that are chosen when `at` is one of several chosen ones; else `at` alone. */
const chosenWith = (at) => (picked.has(at.key) && picked.size > 1 ? [...picked].map((k) => nodes.get(k)).filter(Boolean) : [at]);
const forget = () => { picked.clear(); paint(); };

/** Users out of the group or the role each is shown under, one after another. */
async function removeUsers(list) {
  const jobs = S.admin ? list.filter((n) => n.kind === 'user' && (n.inGroup || n.inRole)) : [];
  if (!jobs.length) return;
  if (jobs.length === 1) { const n = jobs[0]; return void (n.inGroup ? removeFromGroup(n.user, n.inGroup) : removeFromRole(n.user, n.inRole)); }
  await progressDialog({ title: `Removing ${plural(jobs.length, 'user')}`, items: jobs, name: (n) => `${n.user.displayName} from “${(n.inGroup || n.inRole).name}”`,
    job: (n) => (n.inGroup ? post(`groups/${n.inGroup.id}/members/remove`, { sids: [n.user.sid] }) : del(`roles/${n.inRole.id}/members/${n.user.sid}`)),
    after: async () => { await reloadAll(); forget(); } });
}

/** What the menu offers for several chosen rows: only what is valid for all of them. */
function actionsOfMany(list) {
  if (list.every((n) => n.kind === 'user')) {
    const all = S.admin && list.every((n) => n.inGroup || n.inRole);
    return [all && { label: `Remove ${plural(list.length, 'user')} from where they are shown`, icon: 'minus', run: () => removeUsers(list) },
      S.admin && list.every((n) => n.user.kind !== 'Windows') && { label: `Delete ${plural(new Set(list.map((n) => n.user.sid)).size, 'user')}…`, icon: 'trash', danger: true, run: () => deleteUsers(list.map((n) => n.user)) }];
  }
  return devadmin.bulkActions(list, { done: forget });
}

/**
 * The keys of the tree beside the entries that do the same (the keys below: Enter opens, F2 renames, Delete as `removeChosen`).
 * Found by the words of the entry, so an entry the key does not do gets no key.
 */
function keyed(list, items) {
  const one = list.length === 1 ? list[0] : null;
  const shownUnder = one && (one.inGroup || one.inRole || one.inDevGroup);
  const del = list.every((n) => n.kind === 'user')
    ? (list.every((n) => n.key.startsWith('users:basic/') && n.user.kind !== 'Windows') ? (l) => /^Delete (user|\d+ users)…$/.test(l)
      : shownUnder ? (l) => l === `Remove from “${shownUnder.name}”` : (l) => /^Remove \d+ users from where they are shown$/.test(l))
    : one?.kind === 'hardware' ? (l) => l === 'Remove hardware…' : one?.kind === 'devgroup' ? (l) => l === 'Delete…' : shownUnder ? (l) => l === `Remove from “${shownUnder.name}”` : () => false;
  const f2 = one && ['hardware', 'camera', 'device', 'devgroup'].includes(one.kind);
  return items.map((it) => !it || it.sep ? it : f2 && it.label === 'Rename…' ? { ...it, key: 'F2' } : del(it.label) ? { ...it, key: 'Del' } : one && it.label === 'Open' ? { ...it, key: 'Enter' } : it);
}

/** The Delete key: users out of the group or role they are shown under (in the list of basic users: deleted, after a question), devices out of their group, hardware and device groups after a question. With the other chosen rows when it is one of them. */
function removeChosen(at) {
  const list = chosenWith(at);
  if (list.every((n) => n.kind === 'user')) {
    // Deleted only from the list of basic users: in "Not in any group" and "Warnings" the key takes nobody out of anything.
    if (S.admin && list.every((n) => n.key.startsWith('users:basic/') && n.user.kind !== 'Windows')) return deleteUsers(list.map((n) => n.user));
    return removeUsers(list);
  }
  return devadmin.bulkDelete(list, { done: forget });
}

// ---------- dragging

let drag = null;

/**
 * Users go onto a group, onto "User groups" (a new group) or onto a role. Groups only go onto the days of a work schedule.
 * Devices go onto a device group of their kind: they are added, and stay where they were.
 */
function dropKind(target) {
  if (drag?.devices && target?.kind === 'devgroup' && target.devKind === drag.devKind) return can('management') ? 'devgroup' : '';
  if (!drag?.users || !target) return '';
  if (!S.admin) return ''; // user groups are OpenXClient's own, and Milestone lets only administrators change who is in a role
  return ['group', 'groups', 'role'].includes(target.kind) ? target.kind : '';
}

async function drop(target) {
  if (drag.devices) {
    const { devices, several } = drag;
    drag = null;
    // Several chosen rows go in one after another, each with its own entry in Activity; a hardware stands for its cameras in one go.
    return several ? devadmin.bulkAddToGroup(target.devKind, devices, target.devGroup, { done: forget }) : devadmin.addToGroup(target.devKind, target.devGroup, devices);
  }
  const users = drag.users;
  drag = null;
  if (target.kind === 'groups') return dialogs.userGroup({ users });
  if (target.kind === 'group') {
    const g = target.group;
    const { ok, admins } = withoutAdmins(users);
    if (admins.length) toast(`${admins.map((u) => u.displayName).join(', ')}: administrators cannot be in a user group.`, { kind: 'warn' });
    if (!ok.length) return undefined;
    users.splice(0, users.length, ...ok);
    return working(`Adding ${plural(users.length, 'user')} to “${g.name}”…`, async () => {
      const { added } = await post(`groups/${g.id}/members`, { members: users });
      await reloadLocal();
      toast(added ? `Added ${plural(added, 'user')} to “${g.name}”${added < users.length ? ` (${users.length - added} were already in)` : ''}` : `Already in “${g.name}”`, { kind: 'ok' });
    });
  }
  const r = target.role;
  return working(`Adding ${plural(users.length, 'user')} to “${r.name}”…`, async () => {
    const { added } = await post(`roles/${r.id}/members`, { sids: users.map((u) => u.sid) });
    await reloadAll();
    toast(added ? `Added ${added === 1 && users.length === 1 ? users[0].displayName : plural(added, 'user')} to “${r.name}”` : 'Already in this role.', { kind: 'ok' });
  });
}

// ---------- wiring

/** Alt+1… chooses the area of that place on the rail (1 is the Overview), while the Configuration shows and no dialog is open. */
document.addEventListener('keydown', (e) => {
  if (!rail?.isConnected || !e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || !/^Digit[1-9]$/.test(e.code || '')) return;
  if (rail.closest('[hidden]') || document.querySelector('dialog[open]')) return;
  const b = rail.querySelectorAll('.rb')[Number(e.code.slice(5)) - 1];
  if (!b) return;
  e.preventDefault();
  pressArea(b.dataset.area);
  rail.querySelector(`[data-area="${CSS.escape(b.dataset.area)}"]`)?.focus({ preventScroll: true });
});

export function mount(container, onOpen, railBox = null) {
  // A new shell (somebody else signed in, or other rights): nothing of the search, the selection or the open row of the one before.
  picked.clear();
  barred = new Set();
  [current, term, lastPicked] = ['', '', ''];
  root = container;
  go = onOpen;
  root.setAttribute('role', 'tree');
  root.setAttribute('aria-label', 'Configuration');
  rail = railBox;
  if (rail) {
    rail.setAttribute('role', 'tablist');
    rail.setAttribute('aria-orientation', 'vertical');
    rail.setAttribute('aria-label', 'Areas');
    rail.addEventListener('click', (e) => { const b = e.target.closest('.rb'); if (b) pressArea(b.dataset.area); });
    rail.addEventListener('keydown', (e) => {
      const b = e.target.closest('.rb');
      if (!b) return;
      const all = [...rail.querySelectorAll('.rb')];
      const to = { ArrowDown: all.indexOf(b) + 1, ArrowUp: all.indexOf(b) - 1, Home: 0, End: all.length - 1 }[e.key];
      if (to !== undefined) { e.preventDefault(); const t = all[Math.max(0, Math.min(all.length - 1, to))]; all.forEach((x) => { x.tabIndex = x === t ? 0 : -1; }); t.focus(); }
      else if (e.key === 'ArrowRight') { e.preventDefault(); root.querySelector('.tn[tabindex="0"]')?.focus(); }
    });
  }
  const nodeOf = (e) => nodes.get(e.target.closest?.('.tn')?.dataset.key);
  // The menu of a hardware is asked from Milestone first: only the one asked for last is shown, under the name of its row.
  let menuAsked = 0;
  const showMenu = (n, x, y) => { const mine = ++menuAsked; Promise.resolve(actions(n)).then((items) => { if (mine === menuAsked) menuAt(x, y, keyed([n], items), n.title); }); };

  root.addEventListener('click', (e) => {
    const n = nodeOf(e);
    menuAsked += 1; // a menu that is still asked for belongs to before this press
    if (!n) return;
    if (e.target.closest('.tw') && n.kids?.length) return toggle(n);
    // Ctrl toggles a row, Shift takes the rows from the last one pressed to this one; a plain press chooses one and opens it.
    if (CHOOSABLE.has(n.kind) && (e.ctrlKey || e.metaKey || e.shiftKey)) {
      const rows = [...root.querySelectorAll('.tn')].map((el) => el.dataset.key).filter((k) => CHOOSABLE.has(nodes.get(k)?.kind));
      if (e.shiftKey && lastPicked && rows.includes(lastPicked)) {
        const [a, b] = [rows.indexOf(lastPicked), rows.indexOf(n.key)].sort((x, y) => x - y);
        rows.slice(a, b + 1).forEach((k) => picked.add(k));
      } else {
        // The row that was pressed plainly before is chosen already, as it looks: Ctrl adds to it.
        if (!picked.size && lastPicked && lastPicked !== n.key && lastPicked === current && rows.includes(lastPicked)) picked.add(lastPicked);
        if (picked.has(n.key)) picked.delete(n.key);
        else picked.add(n.key);
      }
      lastPicked = n.key;
      return paint();
    }
    lastPicked = n.key;
    return activate(n);
  });

  root.addEventListener('contextmenu', (e) => {
    const n = nodeOf(e);
    if (!n) return;
    e.preventDefault();
    // On one of several chosen rows the menu is about all of them; on any other row about that one alone.
    if (picked.has(n.key) && picked.size > 1) { menuAsked += 1; return menuAt(e.clientX, e.clientY, keyed(chosenWith(n), actionsOfMany(chosenWith(n))), `${picked.size} selected`); }
    if (picked.size) forget();
    return showMenu(n, e.clientX, e.clientY);
  });

  root.addEventListener('keydown', (e) => {
    const el = e.target.closest('.tn');
    const n = el && nodes.get(el.dataset.key);
    // The keys act on the row that has the focus: not while something is typed or a dialog is open.
    if (!n || e.target !== el || document.querySelector('dialog[open]')) return;
    const rows = [...root.querySelectorAll('.tn')];
    const at = rows.indexOf(el);
    const focus = (to) => { if (to) { to.tabIndex = 0; to.focus(); } };
    if (e.key === 'ArrowDown') { e.preventDefault(); focus(rows[at + 1]); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); focus(rows[at - 1]); }
    else if (e.key === 'ArrowRight' && n.kids?.length && !open.has(n.key)) { e.preventDefault(); toggle(n); focus(root.querySelector(`[data-key="${CSS.escape(n.key)}"]`)); }
    else if (e.key === 'ArrowLeft' && open.has(n.key) && n.kids?.length) { e.preventDefault(); toggle(n); focus(root.querySelector(`[data-key="${CSS.escape(n.key)}"]`)); }
    else if (e.key === 'ArrowLeft' && el.style.getPropertyValue('--d') === '0') { e.preventDefault(); rail?.querySelector('.rb[tabindex="0"]')?.focus(); } // from the top of the tree to its rail
    else if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); activate(n); }
    else if (e.key === 'Escape' && picked.size) { e.preventDefault(); forget(); focus(root.querySelector(`[data-key="${CSS.escape(n.key)}"]`)); }
    else if (e.key === 'Delete') { e.preventDefault(); removeChosen(n); }
    // As in Management Client: F2 renames, F5 reads the tree again (only while the tree has the focus).
    else if (e.key === 'F2' && n.kind === 'hardware' && can('hardware')) { e.preventDefault(); devadmin.renameItem(`hardware/${n.hardware.id}`, n.hardware, 'hardware'); }
    else if (e.key === 'F2' && n.kind === 'camera' && can('cameras')) { e.preventDefault(); devadmin.renameItem(`cameras/${n.camera.id}`, n.camera, 'camera'); }
    else if (e.key === 'F2' && n.kind === 'device' && can(n.devKind)) { e.preventDefault(); devadmin.renameItem(`devices/${n.devKind}/${n.device.id}`, { ...n.device, devKind: n.devKind }, devadmin.DEVICE_KINDS.find((k) => k.kind === n.devKind).one); }
    else if (e.key === 'F2' && n.kind === 'devgroup' && !n.devGroup.builtIn && can('management')) { e.preventDefault(); devadmin.renameGroup(n.devKind, n.devGroup); }
    else if (e.key === 'F5' && !e.ctrlKey) { e.preventDefault(); reloadKinds(); devadmin.refreshTree(); }
    else if (isMenuKey(e)) {
      e.preventDefault();
      const r = el.getBoundingClientRect();
      if (picked.has(n.key) && picked.size > 1) menuAt(r.left + 40, r.bottom, keyed(chosenWith(n), actionsOfMany(chosenWith(n))), `${picked.size} selected`);
      else showMenu(n, r.left + 40, r.bottom);
    }
  });

  root.addEventListener('dragstart', (e) => {
    const n = nodeOf(e);
    if (!n) return;
    if (n.kind === 'user') {
      const keys = picked.has(n.key) ? [...picked] : [n.key];
      const users = [...new Map(keys.map((k) => nodes.get(k)?.user).filter(Boolean).map((u) => [u.sid.toUpperCase(), u])).values()];
      drag = { users };
      e.dataTransfer.setData('text/plain', users.map((u) => u.displayName).join(', '));
    } else if (n.group) {
      drag = { group: n.group };
      e.dataTransfer.setData('text/plain', n.group.name);
    } else if (n.kind === 'camera' || n.kind === 'device' || n.kind === 'hardware') {
      // A camera or another device, from a recording server or out of a group; a hardware stands for its
      // cameras. One of several chosen rows takes the others of its kind of device with it.
      const of = (x) => (x.kind === 'hardware' ? (x.kids || []).map((k) => ({ id: k.camera.id, name: k.camera.name })) : x.kind === 'camera' || x.kind === 'device' ? [x.device || { id: x.camera.id, name: x.camera.name }] : []);
      const devKind = n.devKind || 'cameras';
      const rows = chosenWith(n).filter((x) => (x.devKind || 'cameras') === devKind);
      const devices = [...new Map(rows.flatMap(of).map((d) => [d.id, d])).values()];
      if (!devices.length) return;
      drag = { devices, devKind, several: rows.length > 1 };
      e.dataTransfer.setData('text/plain', devices.map((x) => x.name).join(', '));
    } else return;
    e.dataTransfer.setData(OURS, '1');
    e.dataTransfer.effectAllowed = 'copy';
  });
  root.addEventListener('dragover', (e) => {
    const el = e.target.closest('.tn');
    root.querySelector('.tn.drop')?.classList.remove('drop');
    if (!el || !dropKind(nodes.get(el.dataset.key))) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = 'copy';
    el.classList.add('drop');
  });
  root.addEventListener('dragleave', (e) => { if (!root.contains(e.relatedTarget)) root.querySelector('.tn.drop')?.classList.remove('drop'); });
  root.addEventListener('dragend', () => { drag = null; root.querySelector('.tn.drop')?.classList.remove('drop'); });
  root.addEventListener('drop', (e) => {
    const target = nodeOf(e);
    root.querySelector('.tn.drop')?.classList.remove('drop');
    if (!dropKind(target)) return;
    e.preventDefault();
    drop(target);
  });
  paint();
}
