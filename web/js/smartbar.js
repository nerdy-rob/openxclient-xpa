// The smart bar: one field in the middle of the screen, opened by a key (Ctrl+K unless the Client Settings
// say another) or from the menu of the corner, in both modes. It finds cameras, camera groups, views, views of
// XProtect, open alarms, the pages of the Configuration (servers, hardware, users, roles, ...) and a few commands,
// and goes there: into the Viewing mode with what was chosen, or to the page in the Configuration.
// What it offers is what the page may show this user: the Viewing mode's lists come from the service
// (already filtered), the pages from the tree of the Configuration (which leaves out what is not theirs).
//
//   smartBar({ mode, setMode, settings, signOut })   the shell says how the modes, the settings and the sign-out are reached
//   openSmartBar()                                   opens it (again a press of its key closes it)
//   closeSmartBar()
import { h, ic, icon, svg, keep, kept, byName, toast, when } from './util.js';
import { get } from './api.js';
import { S, CAM_TONE, onReset } from './state.js';
import { go, view } from './nav.js';
import { client, comboOf, setTheme, theme } from './client.js';
import { allNodes as treeNodes } from './tree.js';
import { lastStatus, rereadTree } from './status.js';
import { serversData, rereadServers } from './servers.js';
import * as dialogs from './dialogs.js';
import { formDialog, momentField } from './ui.js';
import { askAssistant } from './assistant.js';

const MOST = 50; // rows shown: the best of what matches
const RECENT = 10; // picks remembered per user
const GRID = svg('M3,11H11V3H3M3,21H11V13H3M13,21H21V13H13M13,3V11H21V3');
const SHARED = svg('M16,13C15.71,13 15.38,13 15.03,13.05C16.19,13.89 17,15 17,16.5V19H23V16.5C23,14.17 18.33,13 16,13M8,13C5.67,13 1,14.17 1,16.5V19H15V16.5C15,14.17 10.33,13 8,13M8,11A3,3 0 0,0 11,8A3,3 0 0,0 8,5A3,3 0 0,0 5,8A3,3 0 0,0 8,11M16,11A3,3 0 0,0 19,8A3,3 0 0,0 16,5A3,3 0 0,0 13,8A3,3 0 0,0 16,11Z');
const FULL = svg('M5,5H10V7H7V10H5V5M14,5H19V10H17V7H14V5M17,14H19V19H14V17H17V14M10,17V19H5V14H7V17H10Z');
const CHAT = svg('M20,2H4A2,2 0 0,0 2,4V22L6,18H20A2,2 0 0,0 22,16V4A2,2 0 0,0 20,2Z');
// XProtect Assistant serves its page here and only to its own computer (its HOST setting is 127.0.0.1), so the
// command is offered only to a page opened on the computer of the service, where both are meant to run.
const ASSISTANT = 'http://127.0.0.1:8000/';
const onThisComputer = () => ['localhost', '127.0.0.1', '[::1]'].includes(location.hostname);

// The kinds, in the order they come when nothing else decides, each with its heading.
const KINDS = {
  recent: 'Recent', cmd: 'Commands', cam: 'Cameras', grp: 'Camera groups', view: 'Views', xview: 'XProtect views', alarm: 'Alarms',
  page: 'Pages', recorder: 'Recording servers', hardware: 'Hardware', devgroup: 'Device groups', server: 'Servers',
  user: 'Users', role: 'Roles', usergroup: 'User groups', work: 'Work schedules',
};
const ORDER = Object.keys(KINDS);
// How much of the way in the tree a row shows under its name: not the folders its heading names already.
const DEPTH = { page: 0, user: 1, devgroup: 1, hardware: 2, server: 2, recorder: 9, role: 9, work: 9, usergroup: 9 };
// How a camera is, as both trees say it: the colour of its icon and, when it is not online, the word.
const WORD = { offline: 'offline', unlicensed: 'not licensed', disabled: 'disabled', unknown: 'unknown' };
const VIEWING = new Set(['cam', 'grp', 'view', 'xview', 'alarm']);
// The chips under the field: one kind of thing at a time (Alt+1…, Alt+0 all). A chip is there only when something of its kind is.
const CHIPS = [
  { key: 'cam', label: 'Cameras', kinds: ['cam'] },
  { key: 'grp', label: 'Groups', kinds: ['grp'] },
  { key: 'view', label: 'Views', kinds: ['view', 'xview'] },
  { key: 'alarm', label: 'Alarms', kinds: ['alarm'] },
  { key: 'cfg', label: 'Configuration', kinds: ['page', 'recorder', 'hardware', 'devgroup', 'server'] },
  { key: 'people', label: 'Users and roles', kinds: ['user', 'role', 'usergroup', 'work'] },
  { key: 'cmd', label: 'Commands', kinds: ['cmd'] },
];

let shell = null; // { mode, setMode, settings, signOut }
let dialog = null;

/** The shell says how the modes, the Client Settings and the sign-out are reached. */
export function smartBar(how) { shell = how; }
export const closeSmartBar = () => dialog?.close();

// ---------- what the Viewing mode offers, read from the service and kept for a moment

const cache = { cams: null, views: null, xview: null, alarms: null };
const AGE = { cams: 120000, views: 60000, xview: 120000, alarms: 15000 };
const PATH = { cams: 'viewing/cameras', views: 'viewing/views', xview: 'viewing/xprotect', alarms: 'alarms?state=open' };
let readFor = ''; // whose lists the cache holds
onReset(() => { for (const k of Object.keys(cache)) cache[k] = null; readFor = ''; });
/** Reads what is older than its age; answers when all of it is there (or failed: then what was there stays, and the next opening asks again). */
function readViewing() {
  if (readFor !== S.user) { for (const k of Object.keys(cache)) cache[k] = null; readFor = S.user; }
  const now = Date.now();
  return Promise.all(Object.keys(cache).map(async (k) => {
    const had = cache[k];
    if (had && (had.busy || now - had.at < AGE[k])) return had.busy;
    const who = S.user;
    const busy = get(PATH[k]).then((body) => { if (S.user === who) cache[k] = { at: Date.now(), body }; }, () => { if (S.user === who) cache[k] = { at: had?.at || 0, body: had?.body || null }; });
    cache[k] = { at: had?.at || 0, body: had?.body || null, busy };
    return busy;
  }));
}

// ---------- the items

const lower = (s) => String(s || '').toLowerCase();

/** The pages of the Configuration, out of the tree it shows this user, and the camera pages by camera. */
function configItems() {
  const out = [];
  const camPage = new Map(); // camera id → { key, path }
  const seen = new Set();
  const walk = (list, path) => {
    for (const n of list) {
      const below = [...path, n.kind === 'hardware' && n.sub ? `${n.title} ${n.sub}` : n.title]; // several of one name: with their address, as the tree has them
      const kind = n.kind === 'camera' ? 'cam' : n.kind === 'hardware' ? 'hardware' : n.kind === 'user' ? 'user' : n.kind === 'role' ? 'role' : n.kind === 'work' ? 'work'
        : n.kind === 'devgroup' ? 'devgroup' : n.kind === 'server' ? 'server' : n.kind === 'group' ? 'usergroup'
          : n.kind === 'status' ? (n.key === 'overview' ? 'page' : 'recorder')
            : ['page', 'roles', 'groups', 'works', 'devkind', 'rxkind', 'serverfolder', 'fogroup'].includes(n.kind) || (n.kind === 'category' && n.key.startsWith('users:')) ? 'page' : null;
      if (kind) {
        const id = kind === 'cam' ? n.camera?.id : kind === 'user' ? n.user?.sid : n.key;
        const mark = `${kind}:${lower(id)}`;
        if (kind === 'cam' && id && !camPage.has(lower(id))) camPage.set(lower(id), { key: n.key, title: n.title, path: path.slice(2).join(' › '), state: n.camera?.state });
        if (kind !== 'cam' && !seen.has(mark)) {
          seen.add(mark);
          const g = n.group;
          out.push({ id: kind === 'user' ? `user:${lower(id)}` : `cfg:${n.key}`, kind, title: n.title, sub: path.slice(DEPTH[kind] ?? 1).join(' › '), icon: ic(n.icon), search: n.search || n.user?.account || '',
            run: kind === 'usergroup' ? () => goTo('groups', () => dialogs.userGroup({ existing: g })) : () => goTo(n.key) });
        }
      }
      if (n.kids?.length) walk(n.kids, below);
    }
  };
  try { walk(treeNodes(), []); } catch { /* the tree is not there yet */ }
  return { out, camPage };
}

/** Goes to a page of the Configuration; `then` runs once it shows. */
function goTo(key, then = null) {
  go(key);
  if (then) setTimeout(then, 50);
}

function viewingItems(camPage) {
  const out = [];
  const cams = cache.cams?.body;
  const known = new Set();
  for (const c of cams?.cameras || []) {
    known.add(c.id);
    const page = camPage.get(c.id);
    out.push({ id: `cam:${c.id}`, kind: 'cam', cam: c.id, title: c.name, sub: page?.path || '', state: page?.state, icon: ic('cctv'), run: () => view(inMode(`cam/${c.id}`)), page: page ? () => goTo(page.key) : null });
  }
  // A camera the tree knows and the Viewing mode does not list (switched off, or not read yet): its page.
  for (const [id, page] of camPage) if (!known.has(id)) { const open = () => goTo(page.key); out.push({ id: `cam:${id}`, kind: 'cam', title: page.title, sub: page.path, state: page.state, icon: ic('cctv'), run: open, page: open }); }
  if (cams) {
    out.push({ id: 'grp:all', kind: 'grp', title: 'All cameras', sub: '', icon: ic('folder'), run: () => view(inMode('group/all')) });
    const groups = (list, path) => { for (const g of list || []) { out.push({ id: `grp:${g.id}`, kind: 'grp', title: g.name, sub: path.join(' › '), icon: ic('folder'), run: () => view(inMode(`group/${g.id}`)) }); groups(g.groups, [...path, g.name]); } };
    groups(cams.groups, []);
  }
  for (const v of cache.views?.body?.views || []) out.push({ id: `view:${v.id}`, kind: 'view', title: v.name, sub: v.shared && !v.mine ? v.owner : '', icon: v.shared ? SHARED : GRID, run: () => view(inMode(`view/${v.id}`)) });
  const xgroups = (list, path) => { for (const g of list || []) { for (const v of g.views || []) out.push({ id: `xview:${v.id}`, kind: 'xview', title: v.name, sub: [...path, g.name].join(' › '), icon: GRID, run: () => view(inMode(`xview/${v.id}`)) }); xgroups(g.groups, [...path, g.name]); } };
  xgroups(cache.xview?.body?.groups, []);
  for (const a of cache.alarms?.body?.alarms || []) {
    out.push({ id: `alarm:${a.id}`, kind: 'alarm', title: a.name || 'Alarm', sub: [a.localId, a.source, when(a.time, 'stamp')].filter((x) => x !== undefined && x !== null && x !== '').join(' · '), search: `${a.localId ?? ''} ${a.message || ''}`, icon: ic('bell'), run: () => view(`alarm/${a.id}`) });
  }
  return out;
}

/** A pick keeps Live or Archive as a pick in the tree does (one for all tabs): the Archive goes on at its moment, with its reason. */
const inMode = (t) => (shown()?.archive ? `${t}/archive` : t);

/** What is shown in the Viewing mode now ("cam/<ids>", "view/<id>", ...), and whether it plays recordings. */
function shown() {
  if (shell?.mode() !== 'viewing') return null;
  const [what, at] = location.hash.replace(/^#viewing\/?/, '').split(/\/archive\/?/);
  return what ? { what, archive: at !== undefined, at: Number(at) || 0 } : null;
}

async function goToTime(now) {
  const moment = momentField({ label: 'Date and time', value: now.at || Math.floor((Date.now() - 600000) / 1000) * 1000 });
  await formDialog({ title: 'Go to a time', body: [moment], primary: { label: 'Go', run: async () => {
    const at = moment.value;
    if (!Number.isFinite(at)) throw new Error('Type a whole date and time.');
    view(`${now.what}/archive/${Math.min(at, Date.now())}`);
  } } });
}

function commands() {
  const mode = shell?.mode();
  const now = shown();
  const full = !!document.fullscreenElement;
  const cmd = (name, icon, run, search = '') => ({ id: `cmd:${name}`, kind: 'cmd', title: name, sub: '', icon, run, search });
  return [
    mode === 'viewing' ? cmd('Configuration', ic('cog'), () => shell.setMode('config'), 'mode switch settings') : cmd('Viewing', ic('camera'), () => shell.setMode('viewing'), 'mode switch live cameras'),
    now && now.archive ? cmd('Live', ic('camera'), () => view(now.what), 'mode') : null,
    now && !now.archive ? cmd('Archive', ic('history'), () => view(`${now.what}/archive`), 'recordings playback mode') : null,
    now ? cmd('Go to a time…', ic('clock'), () => goToTime(now), 'archive recordings playback date jump') : null,
    cmd('Alarms', ic('bell'), () => view('alarms'), 'panel'),
    mode === 'viewing' ? cmd('Client Settings', ic('tune'), () => shell.settings(), 'options preferences key') : null, // as in the corner: in the Viewing mode only (owner's decision)
    theme() === 'light' ? cmd('Dark theme', ic('moon'), () => setTheme('dark'), 'colours') : cmd('Light theme', ic('sun'), () => setTheme('light'), 'colours'),
    full ? cmd('Leave full screen', FULL, () => document.exitFullscreen?.().catch(() => {}), 'fullscreen') : cmd('Full screen', FULL, () => document.documentElement.requestFullscreen?.().catch(() => toast('The browser did not allow full screen.', { kind: 'bad' })), 'fullscreen'),
    S.assistant ? cmd('Ask the assistant…', CHAT, () => askAssistant(), 'ai question plan chat') : null,
    onThisComputer() ? cmd('Assistant', CHAT, () => window.open(ASSISTANT, '_blank', 'noopener'), 'xprotect assistant ai ask chat') : null,
    S.docs ? cmd('Documentation', ic('help'), () => window.open('docs/index.html', '_blank', 'noopener'), 'help manual') : null,
    cmd(`Sign out ${S.user || ''}`.trim(), ic('logout'), () => shell.signOut(), 'log out leave'),
  ].filter(Boolean);
}

function everything() {
  const { out, camPage } = configItems();
  return [...commands(), ...viewingItems(camPage), ...out];
}

// ---------- matching: every word of what is typed must be found; where it is found decides the order

/** Whether `word` starts a word of `text` (after a space, a sign, or where letters turn into digits). */
function startsWord(text, word) {
  for (let i = text.indexOf(word); i >= 0; i = text.indexOf(word, i + 1)) {
    if (i === 0) return true;
    const before = text[i - 1];
    if (!/[a-z0-9]/i.test(before) || (/\d/.test(text[i]) && !/\d/.test(before))) return true;
  }
  return false;
}
/** Whether `word` stands in `text` as a word of its own. */
function wholeWord(text, word) {
  for (let i = text.indexOf(word); i >= 0; i = text.indexOf(word, i + 1)) {
    const [a, b] = [text[i - 1], text[i + word.length]];
    if ((i === 0 || !/[a-z0-9]/i.test(a)) && (b === undefined || !/[a-z0-9]/i.test(b))) return true;
  }
  return false;
}
const initials = (text) => text.split(/[^a-z0-9]+/i).filter(Boolean).map((w) => w[0]).join('');
function inOrder(text, word) {
  let at = 0;
  for (const ch of word) { at = text.indexOf(ch, at) + 1; if (!at) return false; }
  return true;
}
function score(item, words) {
  item.low ??= lower(item.title);
  item.rest ??= lower(`${item.sub} ${item.search || ''} ${KINDS[item.kind] || ''}`);
  item.initials ??= initials(item.low);
  let total = 0;
  for (const w of words) {
    const name = item.low;
    const s = name === w ? 120 : name.startsWith(w) ? 100 : startsWord(name, w) ? 70 : w.length > 1 && item.initials.startsWith(w) ? 60 : name.includes(w) ? 40
      : startsWord(item.rest, w) ? 20 : item.rest.includes(w) ? 10 : w.length >= 3 && inOrder(name, w) ? 4 : 0;
    if (!s) return 0;
    total += s + (s >= 70 && wholeWord(name, w) ? 10 : 0); // "1" finds "Camera 1" before "Camera 10"
  }
  return total;
}

// ---------- what was picked lately, per user

const recentKey = () => `oxc.smartbar.recent.${lower(S.user)}`;
function recent() { try { const list = JSON.parse(kept(recentKey()) || '[]'); return Array.isArray(list) ? list.filter((x) => typeof x === 'string') : []; } catch { return []; } }
function remember(id) {
  if (id.startsWith('alarm:')) return; // an alarm is over soon
  const list = [id, ...recent().filter((x) => x !== id)].slice(0, RECENT);
  keep(recentKey(), JSON.stringify(list));
}

/** The rows for what is typed: [{ kind, items }] in the order they are shown, at most MOST items in all. */
function results(all, text, only = null) {
  if (only) all = all.filter((x) => only.kinds.includes(x.kind));
  const words = lower(text).split(/\s+/).filter(Boolean);
  const lately = recent();
  const rank = new Map(lately.map((id, i) => [id, i]));
  const mode = shell?.mode();
  if (!words.length && only) { // a chip without words: all of its kind, recent first
    const list = [...all].sort((a, b) => (rank.has(b.id) - rank.has(a.id)) || ((a.state === 'disabled') - (b.state === 'disabled')) || (rank.get(a.id) ?? 0) - (rank.get(b.id) ?? 0) || ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind) || byName(a.title, b.title));
    return grouped(list.slice(0, MOST));
  }
  if (!words.length) {
    const byId = new Map(all.map((x) => [x.id, x]));
    const first = lately.map((id) => byId.get(id)).filter(Boolean);
    const taken = new Set(first.map((x) => x.id));
    const rest = all.filter((x) => !taken.has(x.id) && (x.kind === 'cmd' || x.kind === 'page')).slice(0, MOST - first.length);
    return grouped([...first.map((x) => ({ ...x, shownAs: 'recent' })), ...rest]);
  }
  const hits = [];
  for (const x of all) {
    let s = score(x, words);
    if (!s) continue;
    if (rank.has(x.id)) s += 30 - 2 * rank.get(x.id);
    if ((mode === 'viewing') === VIEWING.has(x.kind)) s += 3;
    if (x.state === 'disabled') s -= 5; // a switched-off copy of a name comes after the camera that works
    hits.push([s, x]);
  }
  hits.sort((a, b) => b[0] - a[0] || ORDER.indexOf(a[1].kind) - ORDER.indexOf(b[1].kind) || byName(a[1].title, b[1].title));
  return grouped(hits.slice(0, MOST).map(([, x]) => x));
}
function grouped(list) {
  const out = new Map();
  for (const x of list) { const k = x.shownAs || x.kind; if (!out.has(k)) out.set(k, []); out.get(k).push(x); }
  return [...out].map(([kind, items]) => ({ kind, items }));
}

// ---------- the bar

export function openSmartBar() {
  if (dialog) { dialog.close(); return; }
  if (!S.user || !shell) return;
  const input = h('input', { class: 'sb-input', type: 'text', role: 'combobox', 'aria-expanded': 'true', 'aria-controls': 'sb-list', 'aria-autocomplete': 'list', 'aria-label': 'Smart bar', placeholder: 'Cameras, views, pages, commands', autocomplete: 'off', spellcheck: 'false' });
  const list = h('div', { class: 'sb-list', id: 'sb-list', role: 'listbox', 'aria-label': 'Found' });
  const chips = h('div', { class: 'sb-chips', role: 'toolbar', 'aria-label': 'Only' });
  // The keys, at the foot as the SmartBar plugin has them (owner's wish): a key and its word, nothing more.
  const key = (keys, word) => h('span', { class: 'sb-key' }, keys.map((k) => h('kbd', null, k)), word);
  const foot = h('div', { class: 'sb-foot', 'aria-hidden': 'true' }, key(['↑', '↓'], 'Move'), key(['↵'], 'Open'), key(['Shift', '↵'], 'Settings'), key(['Tab'], 'Choose'), key(['Alt', '1…'], 'Only'), key(['Esc'], 'Close'));
  const d = h('dialog', { class: 'sb', 'aria-label': 'Smart bar' }, h('div', { class: 'sb-head' }, icon('search', 'sb-i'), input), chips, list, foot);
  let only = null; // the chip that is on, or all
  let all = [];
  let rows = []; // the items in the order of the rows
  let at = 0;
  let picked = []; // cameras chosen with Tab or Ctrl+click: Enter shows them together
  let byKeys = false; // the keyboard moved the choice: the pointer resting on a row does not take it back

  const paint = (stay = true) => {
    const was = stay ? rows[at]?.id : null;
    // With the assistant set up, what is typed can also go to it as a question.
    const typed = input.value.trim();
    const ask = S.assistant && typed && (!only || only.key === 'cmd') ? [{ id: 'cmd:ask', kind: 'cmd', title: `Ask the assistant: “${typed}”`, sub: '', icon: CHAT, run: () => askAssistant(typed) }] : [];
    const groups = results([...ask, ...all], input.value, only);
    rows = groups.flatMap((g) => g.items);
    at = Math.max(0, was ? rows.findIndex((x) => x.id === was) : 0);
    let n = 0;
    list.replaceChildren(...(rows.length ? groups.map((g) => h('div', { class: 'sb-group', role: 'group', 'aria-label': KINDS[g.kind] },
      h('div', { class: 'cap', 'aria-hidden': 'true' }, KINDS[g.kind]),
      g.items.map((x) => {
        const i = n++;
        const chosen = x.cam && picked.includes(x.cam);
        const word = WORD[x.state]; // as in the trees: the icon says it, the word is in the tip and what is read out
        const row = h('div', { class: `sb-row${chosen ? ' on' : ''}`, role: 'option', id: `sb-${i}`, 'aria-selected': String(i === at), 'aria-label': word ? [x.title, word, x.sub].filter(Boolean).join(', ') : null, 'data-tip': word ? `${x.title}: ${word}` : null, dataset: { i } },
          h('span', { class: `sb-ri${CAM_TONE[x.state] ? ` is-${CAM_TONE[x.state]}` : ''}`, prop: { innerHTML: chosen ? ic('check') : x.icon } }),
          h('span', { class: 'sb-t' }, x.title),
          x.sub ? h('span', { class: 'sb-s' }, x.sub) : null,
          x.page && x.run !== x.page ? h('button', { class: 'sb-page', type: 'button', tabindex: '-1', 'aria-label': 'Configuration', 'data-tip': 'Configuration', prop: { innerHTML: ic('cog') } }) : null);
        return row;
      }))) : [h('p', { class: 'sb-none' }, 'Nothing found')]));
    mark();
  };
  const mark = () => {
    for (const r of list.querySelectorAll('.sb-row')) r.setAttribute('aria-selected', String(Number(r.dataset.i) === at));
    const r = list.querySelector(`.sb-row[data-i="${at}"]`);
    if (r) { input.setAttribute('aria-activedescendant', r.id); r.scrollIntoView({ block: 'nearest' }); } else input.removeAttribute('aria-activedescendant');
  };
  const offered = () => CHIPS.filter((c) => all.some((x) => c.kinds.includes(x.kind)));
  const paintChips = () => {
    const there = offered();
    if (only && !there.includes(only)) only = null;
    chips.replaceChildren(...there.map((c, i) => h('button', { class: 'sb-chip', type: 'button', tabindex: '-1', 'aria-pressed': String(only === c), 'data-tip': `Alt+${i + 1}`, onclick: () => choose(c) }, c.label)));
  };
  const choose = (c) => { only = only === c ? null : c; paintChips(); paint(false); input.focus(); };
  const refresh = () => { if (dialog !== d) return; all = everything(); paintChips(); paint(); };

  const pick = (x) => {
    if (!x?.cam) return;
    picked = picked.includes(x.cam) ? picked.filter((id) => id !== x.cam) : [...picked, x.cam];
    paint();
  };
  const run = (x, how = 'run') => {
    if (!x) return;
    const job = how === 'page' && x.page ? x.page : x.cam && picked.length && how === 'run' ? () => view(inMode(`cam/${[...new Set([...picked, x.cam])].join(',')}`)) : x.run;
    remember(x.id);
    d.close();
    setTimeout(() => { try { job(); } catch (e) { toast(e.message, { kind: 'bad' }); } }, 0);
  };

  input.addEventListener('input', () => { byKeys = false; paint(false); });
  d.addEventListener('keydown', (e) => {
    const move = { ArrowDown: 1, ArrowUp: -1, PageDown: 8, PageUp: -8 }[e.key];
    if (move && rows.length) {
      e.preventDefault();
      byKeys = true;
      at = Math.abs(move) === 1 ? (at + move + rows.length) % rows.length : Math.min(rows.length - 1, Math.max(0, at + move));
      mark();
    } else if (e.key === 'Enter') {
      e.preventDefault();
      run(rows[at], e.shiftKey || e.ctrlKey || e.metaKey ? 'page' : 'run');
    } else if (e.key === 'Tab') {
      e.preventDefault(); // the field keeps the keys: Tab chooses a camera
      if (rows[at]?.cam) pick(rows[at]);
    } else if (e.altKey && !e.ctrlKey && !e.metaKey && /^Digit[0-9]$/.test(e.code || '')) {
      e.preventDefault();
      const n = Number(e.code.slice(5));
      if (!n) { if (only) choose(only); } else if (offered()[n - 1]) choose(offered()[n - 1]);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      if (picked.length) { picked = []; paint(); } else if (only) choose(only); else d.close();
    } else return;
    e.stopPropagation();
  });
  list.addEventListener('pointermove', (e) => {
    if (byKeys && e.movementX === 0 && e.movementY === 0) return;
    byKeys = false;
    const r = e.target.closest('.sb-row');
    if (r && Number(r.dataset.i) !== at) { at = Number(r.dataset.i); mark(); }
  });
  list.addEventListener('mousedown', (e) => e.preventDefault()); // the field keeps the focus
  list.addEventListener('click', (e) => {
    const r = e.target.closest('.sb-row');
    if (!r) return;
    const x = rows[Number(r.dataset.i)];
    if (e.target.closest('.sb-page')) run(x, 'page');
    else if ((e.ctrlKey || e.metaKey) && x?.cam) pick(x);
    else run(x);
  });
  // A press beside the bar closes it.
  d.addEventListener('click', (e) => { if (e.target === d) d.close(); });
  d.addEventListener('close', () => {
    if (dialog === d) dialog = null;
    d.remove();
  });

  dialog = d;
  document.body.append(d);
  d.showModal();
  input.focus();
  all = everything();
  paintChips();
  paint(false);
  // What is read for it comes in a moment later; the rows follow and the chosen one stays.
  readViewing().then(refresh);
  if (!lastStatus()) rereadTree().then(refresh);
  if (!serversData()) rereadServers().then(refresh, () => {});
}

// ---------- its key, everywhere

window.addEventListener('keydown', (e) => {
  if (!S.user || !shell || e.repeat) return;
  if (e.target?.closest?.('[data-recording]')) return; // the Client Settings are taking a new key
  if (comboOf(e) !== client.keys) return;
  // Over a dialog of the page it stays shut: that dialog is not left half done.
  if (!dialog && document.querySelector('dialog[open]')) return;
  e.preventDefault();
  e.stopPropagation();
  openSmartBar();
}, true);
