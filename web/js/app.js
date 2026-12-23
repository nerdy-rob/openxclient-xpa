// Start: once the setup of the service account, then sign in with one's own Milestone account, then the shell with the tree and the pages.
import '../kit/kit.js';
import { h, fill, ic, icon, byName, matches, plural, kept, keep, toast, findToggle } from './util.js';
import { get, post, isOutdated, whenSignedOut, whenHeld, whenRefusedAsNoAdmin } from './api.js';
import { S, watch, reloadAll, refreshStatus, resetAll, signedIn, warningsOf, sortedUsers, groupsOf, membershipsOf, role, user, isAdminRole, isOffShift, isDisabled } from './state.js';
import { onGo, go, onView } from './nav.js';
import { mountViewing } from './view.js';
import { openSettings, closeSettings, client } from './client.js';
import { smartBar, openSmartBar, closeSmartBar } from './smartbar.js';
import { dial, closeDial } from './dial.js';
import { offerTour } from './tour.js';
import { startWall, stopWall, wallViewing } from './wall.js';
import * as tree from './tree.js';
import * as pages from './pages.js';
import { rolesPage } from './roles.js';
import { rolePage } from './role.js';
import * as dialogs from './dialogs.js';
import { workPage, workList } from './work.js';
import { statusPage, recorderPage, whenRecordersChange, watchTree, stopTree, tell } from './status.js';
import { cameraReportPage } from './camreport.js';
import { cameraPage, hardwarePage } from './device.js';
import { devicePage } from './devicepage.js';
import { deviceKindPage, deviceGroupPage, whenGroupsChange, reloadGroups } from './devadmin.js';
import { rxPage, whenRulesChange } from './rules.js';
import './alarmdefs.js';
import './walls.js'; // hangs XVideo-Wall into rules.js
import './rulewiz.js'; // hangs its pages into rules.js
import { unsavedDialog, closeDialogs, menuAt, divider, initials, said, tag, tags, rowKeys } from './ui.js';
import { licensePage } from './licenses.js';
import * as idp from './idp.js';
import { recorderFrame, serverFolderPage, failoverGroupPage, failoverServerPage, mobilePage, whenServersChange, watchServers, stopServers } from './servers.js';

const app = document.getElementById('app');
let page = null; // { key, options, view }
let timer = null;
let viewing = null; // the Viewing mode while it is on the screen
const MODE = 'oxc.mode'; // which of the two modes this browser was in
const PAGE = 'oxc.page'; // the page of the Configuration this tab had open: a reload or the browser's Back comes back to it
// Kept with the name of who had it open: somebody else who signs in in this tab starts on the Overview.
const keptPage = () => { try { const [user, key] = JSON.parse(sessionStorage.getItem(PAGE) || '[]'); return user === S.user && typeof key === 'string' ? key : ''; } catch { return ''; } };
const keepPage = (key) => { try { if (key) sessionStorage.setItem(PAGE, JSON.stringify([S.user, key])); else sessionStorage.removeItem(PAGE); } catch { /* not kept */ } };

/**
 * Ends everything the shell and its pages do: the open page (its polls and live pictures), the
 * Viewing mode, the readings for the tree, every dialog and menu, and what the modules remember.
 * Before the sign-in is shown and before the shell is built again for other rights.
 */
function leave() {
  clearInterval(timer);
  clearInterval(rightsLater);
  rightsNote.remove();
  timer = null;
  try { page?.view?.stop?.(); } catch { /* it is going anyway */ }
  page = null;
  viewing?.destroy();
  viewing = null;
  stopWall();
  stopTree();
  stopServers();
  closeDialogs();
  closeSettings();
  closeSmartBar();
  closeDial();
  resetAll();
  window.onbeforeunload = null;
}

// ---------- sign in

const REMEMBERED = 'oxc.user'; // the user name of who ticked "Remember me": never a password
const recall = () => kept(REMEMBERED);
const keepName = (name) => keep(REMEMBERED, name || null);
const WHY = {
  restarted: 'The OpenXClient service was restarted. Your password is kept in memory only, so sign in again.',
  ended: 'Your session has ended. Sign in again.',
};

// ---------- the name and the mark

/** The mark: an X of boxes, 5 by 5, one stroke in the fill colour, the other in the ink. Each box knows its place (--c column, --n along its stroke, --d from the middle) for the motion in app.css. */
function mark(cls = 'mark') {
  const [s, g] = [48 / 5, (48 / 5) * 0.16];
  let out = '';
  for (let r = 0; r < 5; r++) for (let c = 0; c < 5; c++) {
    if (r !== c && r + c !== 4) continue;
    out += `<rect class="${r === c ? '' : 'ink'}" style="--c:${c};--n:${r === c ? r : 5 + r};--d:${Math.max(Math.abs(r - 2), Math.abs(c - 2))}" x="${(c * s + g / 2).toFixed(2)}" y="${(r * s + g / 2).toFixed(2)}" width="${(s - g).toFixed(2)}" height="${(s - g).toFixed(2)}" rx="${((s - g) * 0.14).toFixed(2)}" fill="${r === c ? 'var(--fill)' : 'currentColor'}"/>`;
  }
  return h('span', { class: cls, 'aria-hidden': 'true', prop: { innerHTML: `<svg viewBox="0 0 48 48">${out}</svg>` } });
}
const wordmark = () => h('h1', { 'aria-label': 'OpenXClient' }, h('span', { class: 'lt' }, 'Open'), h('span', { class: 'x' }, 'X'), 'Client');
const still = () => window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
const pause = (ms) => new Promise((done) => { setTimeout(done, still() ? 0 : ms); });

/**
 * The card of the sign-in and of the first setup: the name, the mark and the rows. The card rises
 * on arrival and the mark pops in; `card.mark(state)` sets what the mark shows after that: "busy"
 * while a request is answered, "ok" when it went well, "fail" (a shake, the ink in red) when it
 * was refused, "" at rest (a slow ripple).
 */
function brandCard(...rows) {
  const m = mark('mark intro');
  const card = h('div', { class: 'login enter' },
    h('div', { class: 'brand' }, h('div', {}, wordmark(), h('p', { class: 'tag' }, 'Open client for XProtect®')), m),
    rows);
  [...card.children].forEach((row, i) => row.style.setProperty('--row', i));
  let turn = 0;
  card.mark = (state, forMs = 0) => {
    const mine = ++turn;
    m.classList.remove('intro', 'busy', 'ok', 'fail');
    void m.getBoundingClientRect(); // so that the same state plays again
    if (state) m.classList.add(state);
    if (forMs) setTimeout(() => { if (mine === turn) m.classList.remove(state); }, forMs);
  };
  setTimeout(() => { card.classList.remove('enter'); if (turn === 0) m.classList.remove('intro'); }, 1300);
  return card;
}

// What the address bar held when the page went to an external identity provider: the link somebody followed is open again afterwards.
const LINK = 'oxc.link';
/**
 * Back from Milestone after a sign-in through an external identity provider: `code` and `state` (or `error`) are in the address.
 * They leave it at once, before anything else is loaded; the service asks for the tokens, the page never sees one.
 */
function cameBack() {
  const q = new URLSearchParams(location.search);
  if (!q.get('state') || !(q.get('code') || q.get('error'))) return null;
  let link = '';
  try { link = sessionStorage.getItem(LINK) || ''; sessionStorage.removeItem(LINK); } catch { /* not kept */ }
  history.replaceState(null, '', location.pathname.replace(/index\.html$/i, '') + (link.startsWith('#') ? link : ''));
  return { code: q.get('code') || '', state: q.get('state'), error: q.get('error') || '' };
}

/** The sign-in page; before that, once, the first setup of the service account. `said` is why the user is here again. */
function login(session, said = '') {
  leave();
  // An upgrade restarts the service, which signs everybody out: the page of the new one is loaded before the next sign-in.
  if (isOutdated()) { location.reload(); return; }
  document.title = 'OpenXClient';
  if (session.setup) return setup(session);
  const known = recall();
  const name = h('ak-field', { placeholder: 'User name or DOMAIN\\name', autocomplete: 'username', value: known });
  const pass = h('ak-field', { type: 'password', placeholder: 'Password', autocomplete: 'current-password' });
  // Shown once Milestone asks for a new password, and gone when another user or password is typed.
  const fresh = h('ak-field', { type: 'password', placeholder: 'New password', autocomplete: 'new-password', hidden: true });
  const again = h('ak-field', { type: 'password', placeholder: 'Repeat new password', autocomplete: 'new-password', hidden: true });
  const askNew = (on) => {
    fresh.hidden = again.hidden = !on;
    if (!on) fresh.value = again.value = '';
    button.textContent = on ? 'Set password and sign in' : 'Sign in';
  };
  for (const field of [name, pass]) field.addEventListener('input', () => { if (!fresh.hidden) { askNew(false); error.hidden = true; } });
  const remember = h('ak-check', { checked: known ? true : null, 'data-tip': 'Stay signed in on this browser for 30 days. Only your user name is kept here, never your password.' }, 'Remember me');
  const note = h('p', { class: 'sec', hidden: !(said || WHY[session.why]) }, said || WHY[session.why] || '');
  const error = h('p', { class: 'form-error', hidden: true, role: 'alert' });
  const button = h('button', { class: 'pill primary', type: 'button' }, 'Sign in');
  const enter = async () => {
    if (button.disabled) return;
    error.hidden = true;
    if (!fresh.hidden && (!fresh.value || fresh.value !== again.value)) {
      error.textContent = fresh.value ? 'The two new passwords differ.' : 'Type the new password.';
      error.hidden = false;
      return;
    }
    button.disabled = true;
    card.mark('busy');
    try {
      const answer = await post('login', { username: name.value.trim(), password: pass.value, newPassword: fresh.value || undefined, remember: !!remember.checked });
      keepName(remember.checked ? answer.user : '');
      signedIn(answer);
      card.mark('ok');
      await pause(520); // one beat of the mark before the app takes its place
      if (isOutdated()) { location.reload(); return; } // the card stood open during an upgrade
      await shell({ fresh: true });
    } catch (e) {
      if (e.status === 409) return login(await get('session').catch(() => ({})));
      if (e.body?.passwordSet) { pass.value = fresh.value; askNew(false); }
      const first = e.body?.newPassword && fresh.hidden;
      if (first) askNew(true);
      if (first) card.mark(''); else card.mark('fail', 1200);
      error.textContent = e.message;
      error.hidden = false;
      if (first) fresh.querySelector('input')?.focus();
    } finally {
      button.disabled = false;
    }
  };
  button.addEventListener('click', enter);
  // A button per identity provider Milestone has; nothing while it has none or they cannot be read.
  const others = h('div', { class: 'login-others', hidden: true });
  get('signin/providers').then((list) => {
    fill(others, list.map((p) => h('button', { class: 'pill', type: 'button', onclick: (e) => elsewhere(e.currentTarget, p.choice) }, `Sign in with ${p.name}`)));
    others.hidden = !list.length;
  }, () => {});
  const elsewhere = async (pressed, choice) => {
    if (button.disabled) return;
    error.hidden = true;
    button.disabled = pressed.disabled = true;
    card.mark('busy');
    try {
      const { go: to } = await post('signin/start', { choice, remember: !!remember.checked });
      try { if (location.hash) sessionStorage.setItem(LINK, location.hash); else sessionStorage.removeItem(LINK); } catch { /* the link is not opened afterwards */ }
      location.assign(to);
    } catch (e) {
      card.mark('fail', 1200);
      error.textContent = e.message;
      error.hidden = false;
      button.disabled = pressed.disabled = false;
    }
  };
  const card = brandCard(session.serverUrl ? h('p', { class: 'sec' }, session.serverUrl) : null, note, name, pass, fresh, again, remember, error, button, others);
  card.addEventListener('keydown', (e) => { if (e.key === 'Enter' && e.target.closest('input')) enter(); });
  fill(app, h('div', { class: 'login-screen' }, card));
  setTimeout(() => (known ? pass : name).querySelector('input')?.focus(), 50);
}

/** Once: the Milestone server and the account the service works with in the background. Nobody is signed in by it. */
function setup(session) {
  const url = h('ak-field', { placeholder: 'https://management-server', value: session.serverUrl || 'https://localhost' });
  const name = h('ak-field', { placeholder: 'User name of the service account', autocomplete: 'off' });
  const pass = h('ak-field', { type: 'password', placeholder: 'Password', autocomplete: 'new-password' });
  const untrusted = h('ak-check', {}, 'Accept untrusted certificates');
  const error = h('p', { class: 'form-error', hidden: true, role: 'alert' });
  const button = h('button', { class: 'pill primary', type: 'button' }, 'Save and connect');
  const enter = async () => {
    if (button.disabled) return;
    error.hidden = true;
    button.disabled = true;
    card.mark('busy');
    try {
      const answer = await post('setup', { serverUrl: url.value.trim(), acceptInvalidCertificates: !!untrusted.checked, username: name.value.trim(), password: pass.value });
      card.mark('ok');
      await pause(520);
      login(await get('session'), ['The service account is stored. Now sign in with your own Milestone account.', answer?.warning].filter(Boolean).join(' '));
    } catch (e) {
      if (e.status === 409) return login(await get('session').catch(() => ({})));
      card.mark('fail', 1200);
      error.textContent = e.message;
      error.hidden = false;
    } finally {
      button.disabled = false;
    }
  };
  button.addEventListener('click', enter);
  const card = brandCard(
    h('p', { class: 'sec' }, 'First setup: the service account, a member of the Administrators role in Milestone.'),
    url, name, pass, untrusted, error, button);
  card.addEventListener('keydown', (e) => { if (e.key === 'Enter' && e.target.closest('input')) enter(); });
  fill(app, h('div', { class: 'login-screen' }, card));
  setTimeout(() => name.querySelector('input')?.focus(), 50);
}

// Installing the page as an app: the browser hands out its prompt when the page can be
// installed (a secure address: localhost or a trusted certificate, and the manifest). It is
// kept until "Install as app" in the Client Settings is pressed; after an installation the row is gone.
let installPrompt = null;
window.addEventListener('beforeinstallprompt', (e) => { e.preventDefault(); installPrompt = e; });
window.addEventListener('appinstalled', () => { installPrompt = null; });
// The frame of the installed app has the colour of the page behind it, in both themes.
new MutationObserver(() => document.querySelector('meta[name="theme-color"]')?.setAttribute('content', document.documentElement.dataset.theme === 'light' ? '#e9e9ee' : '#000000')).observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
async function installApp() {
  const prompt = installPrompt;
  if (!prompt) return;
  installPrompt = null; // a prompt can be shown once
  try { await prompt.prompt(); await prompt.userChoice; } catch { /* closed without a choice */ }
}

async function signOut() {
  // Unsaved changes are asked about as on leaving the page: save, discard or stay.
  if (page?.view?.dirty?.()) {
    const how = await unsavedDialog(!!page.view.save);
    if (!how || (how === 'save' && !(await page.view.save()))) return;
  }
  try { await post('logout'); } catch { /* signed out anyway */ }
  signedIn({});
  keepPage('');
  login({ ...(await get('session').catch(() => ({}))), why: null });
}

// ---------- list pages of the tree's folders

/** A list of users as a directory: cards under the first letter of the name, the letters at the side. */
function userList(main, { chrome, param }) {
  const sets = {
    basic: ['Basic users', 'user', (u) => u.kind !== 'Windows'], windows: ['Windows users', 'windows', (u) => u.kind === 'Windows'],
    ungrouped: ['Not in any group', 'user', (u) => !groupsOf(u.sid).length], warnings: ['Warnings', 'warn', (u) => warningsOf(u.sid).length > 0],
  };
  const [title, iconName, test] = sets[param] || sets.basic;
  // The list has no row of its own for the search: its icon stands with the buttons of the page.
  const search = h('ak-field', { type: 'search', placeholder: 'Search users…', oninput: (e) => { term = e.currentTarget.value; paint(); } });
  const find = findToggle(search, 'Search users');
  chrome({ title, icon: iconName, actions: param === 'windows' ? (S.admin ? [find, h('button', { class: 'pill primary', type: 'button', onclick: () => (S.data.groups.length ? dialogs.windowsAccounts() : toast('Create a user group first', { kind: 'bad' })) }, 'Add Windows accounts')] : [find]) : (S.admin ? [find, h('button', { class: 'pill primary', type: 'button', onclick: () => dialogs.basicUser({}) }, 'New basic user')] : [find]) });
  let all = sortedUsers(S.data.users.filter(test));
  let term = '';
  let shown = [];
  const picked = new Set(); // sids, as in the tree: Ctrl adds, Shift takes the range
  let anchor = null;
  const box = h('div', { class: 'ud-dir' });
  const index = h('nav', { class: 'ud-index', 'aria-label': 'Letters' });
  const letterOf = (u) => { const c = (u.displayName || '?')[0].toUpperCase(); return /[A-Z]/.test(c) ? c : '#'; };
  const state = (u) => isOffShift(u.sid) ? ['clock', 'Off shift', 'warn'] : u.kind !== 'Windows' && isDisabled(u.sid) ? ['lock', 'Deactivated', 'bad'] : null;
  // The account under the name only where it says something the name does not; the kind where the list holds both.
  const mixed = param === 'ungrouped' || param === 'warnings';
  const sub = (u) => {
    const account = u.account && u.account !== u.displayName ? u.account : mixed ? (u.kind === 'Windows' ? 'Windows user' : 'Basic user') : '';
    return account ? h('span', { class: 'sub' }, icon(u.kind === 'Windows' ? 'windows' : 'user'), h('span', { class: 'ud-acc' }, account)) : null;
  };
  const card = (u) => {
    const roles = membershipsOf(u.sid).map((m) => role(m.roleId)).filter(Boolean).sort((a, b) => byName(a.name, b.name));
    const admin = roles.some(isAdminRole);
    const st = state(u);
    const warn = warningsOf(u.sid)[0];
    return h('button', { class: `ud-card${st ? ' dim' : ''}${picked.has(u.sid) ? ' sel' : ''}`, type: 'button', dataset: { sid: u.sid }, 'aria-selected': picked.has(u.sid) ? 'true' : null },
      h('span', { class: 'ud-head' }, h('span', { class: `ud-av${admin ? ' acc' : ''}`, 'aria-hidden': 'true' }, initials(u.displayName)),
        h('span', { class: 'grow' }, h('span', { class: 'title' }, u.displayName), sub(u)),
        st ? said(...st) : null),
      warn ? said('warn', warn.text, 'warn', 'wraps') : null, // the warning itself, not only that there is one
      roles.length || groupsOf(u.sid).length ? tags(roles.map((r) => tag('shield', r.name, { acc: isAdminRole(r) })), groupsOf(u.sid).map((g) => tag('group', g.name))) : null);
  };
  const paint = () => {
    const hits = all.filter((u) => matches(`${u.displayName} ${u.account}`, term));
    shown = hits.slice(0, 300);
    const more = hits.length - shown.length;
    const letters = [...new Set(shown.map(letterOf))];
    fill(index, ...[...'ABCDEFGHIJKLMNOPQRSTUVWXYZ', ...(letters.includes('#') ? ['#'] : [])].map((l) => h('button', { type: 'button', disabled: !letters.includes(l), 'aria-label': `Users under ${l}`, onclick: () => box.querySelector(`[data-l="${l}"]`)?.scrollIntoView({ behavior: 'smooth', block: 'start' }) }, l)));
    fill(box, ...(shown.length ? letters.map((l) => h('section', { class: 'ud-sec', dataset: { l } }, h('div', { class: 'cap ud-letter' }, l), h('div', { class: 'ud-cards' }, shown.filter((u) => letterOf(u) === l).map(card)))) : [h('ak-empty', { heading: 'Nobody here' })]),
      ...(more > 0 ? [h('p', { class: 'pk-note' }, `${more} more. Narrow the search to see them.`)] : []));
  };
  const mark = () => box.querySelectorAll('.ud-card').forEach((c) => { const on = picked.has(c.dataset.sid); c.classList.toggle('sel', on); c.setAttribute('aria-selected', on ? 'true' : 'false'); });
  const chosen = (sid) => (picked.has(sid) && picked.size > 1 ? shown.filter((u) => picked.has(u.sid)) : [user(sid)].filter(Boolean));
  const choose = (sid, e) => {
    if (e.shiftKey && anchor) { const ids = shown.map((u) => u.sid); const [a, b] = [ids.indexOf(anchor), ids.indexOf(sid)].sort((x, y) => x - y); if (a >= 0) { if (!e.ctrlKey) picked.clear(); ids.slice(a, b + 1).forEach((x) => picked.add(x)); } }
    else if (e.ctrlKey || e.metaKey) { picked.has(sid) ? picked.delete(sid) : picked.add(sid); anchor = sid; }
    else return false;
    mark();
    return true;
  };
  // Deleted only in the list of basic users, as the Delete key of the tree; the menu offers it wherever a basic user is shown.
  const deletable = (list) => S.admin && list.length && list.every((u) => u.kind !== 'Windows');
  const menu = (sid, x, y) => {
    if (!picked.has(sid)) { picked.clear(); picked.add(sid); anchor = sid; mark(); }
    const list = chosen(sid);
    const one = list.length === 1 ? list[0] : null;
    menuAt(x, y, [
      one && { label: 'Open', icon: 'next', key: 'Enter', run: () => go(`users:${param}/user:${one.sid}`) },
      one && S.admin && { label: one.kind === 'Windows' ? 'Edit groups…' : 'Edit user…', icon: 'edit', run: () => dialogs.basicUser({ existing: one }) },
      deletable(list) && { label: one ? 'Delete user…' : `Delete ${plural(list.length, 'user')}…`, icon: 'trash', danger: true, key: param === 'basic' ? 'Del' : null, run: () => tree.deleteUsers(list) },
    ], one ? one.displayName : plural(list.length, 'user'));
  };
  box.addEventListener('click', (e) => {
    const c = e.target.closest('.ud-card');
    if (!c || choose(c.dataset.sid, e)) return;
    picked.clear(); picked.add(c.dataset.sid); anchor = c.dataset.sid; mark();
    go(`users:${param}/user:${c.dataset.sid}`);
  });
  rowKeys(box, '.ud-card', { across: true, menu: (c, x, y) => menu(c.dataset.sid, x, y),
    del: param === 'basic' ? (c) => { const list = chosen(c.dataset.sid); if (deletable(list)) tree.deleteUsers(list); } : null });
  box.addEventListener('keydown', (e) => { if (e.key === 'Escape' && picked.size) { e.preventDefault(); picked.clear(); mark(); } });
  fill(main, h('div', { class: 'ud-wrap' }, box, index));
  paint();
  // New data: the list follows, and what is typed into the search stays.
  return { update: () => { all = sortedUsers(S.data.users.filter(test)); const now = new Set(all.map((u) => u.sid)); [...picked].forEach((sid) => now.has(sid) || picked.delete(sid)); paint(); return true; } };
}

function route(key) {
  const last = key.split('/').pop();
  if ((key.startsWith('status/') || key.startsWith('dg:')) && last.startsWith('cam:')) return [cameraPage, last.slice(4)]; // from its recording server or out of a device group
  if ((key.startsWith('status/') || key.startsWith('dg:')) && last.startsWith('dev:')) return [devicePage, last.slice(4)]; // "<kind>:<id>", from its hardware or out of a device group
  if (key.startsWith('dg:')) return [deviceGroupPage, key.split('/')[0].slice(3)];
  if (key === 'devices') return [deviceKindPage, 'all']; // the device groups of every kind
  if (key.startsWith('dev:')) return [deviceKindPage, key.slice(4)];
  if (key.startsWith('rx:')) return [rxPage, key.slice(3)];
  if (key.startsWith('status/') && last.startsWith('hw:')) return [hardwarePage, last.slice(3)];
  if (key.startsWith('status/recorder:')) return [(box, ctx) => recorderPage(box, { ...ctx, frame: recorderFrame }), key.slice(16)];
  if (key.startsWith('fo:group:')) return [failoverGroupPage, key.slice(9)];
  if (key.startsWith('fo:server:')) return [failoverServerPage, key.slice(10)];
  if (key.startsWith('mobile:')) return [mobilePage, key.slice(7)];
  if (key === 'recorders' || key === 'failover' || key === 'mobile') return [serverFolderPage, key];
  if (last.startsWith('user:')) return [pages.userPage, last.slice(5)];
  if (key.startsWith('users:')) return !S.admin && (key === 'users:ungrouped' || key === 'users:warnings') ? [overview, ''] : [userList, key.slice(6)];
  if (key.startsWith('role:')) return [rolePage, key.slice(5)];
  // What OpenXClient keeps itself (user groups, work schedules, reports, Activity, the log, the connection) is for administrators: the others have no such page.
  if (key.startsWith('work:')) return S.admin ? [workPage, key.slice(5)] : [overview, ''];
  if (key.startsWith('mslog:')) return [pages.milestoneLogPage, key.slice(6)];
  return [{ overview, status: overview, camreport: cameraReportPage, roles: rolesPage, licenses: licensePage, ...(S.admin ? { groups: pages.groupsPage, activity: pages.activityPage, reports: pages.reportsPage, works: workList, log: pages.logPage, connection: pages.settingsPage, idp: idp.mount } : {}) }[key] || overview, ''];
}

// The first page: how Milestone is doing (recording servers, cameras, storage) and who is on shift.
function overview(box, ctx) {
  return statusPage(box, { ...ctx, options: { ...ctx.options, people: pages.overviewFigures } });
}

// ---------- the shell

async function shell({ fresh = false } = {}) {
  // A link that names something (more than the mode) brought the user for that: the first-start tour waits for a start without one.
  const linked = location.hash.length > 1 && location.hash !== '#viewing';
  startWall();
  const search = h('ak-field', { type: 'search', placeholder: 'Search users, groups, roles… (Ctrl+F)' });
  const treeBox = h('div', { class: 'tree' });
  const railBox = h('div', { class: 'rail' }); // the areas; the tree beside it shows the chosen one
  const state = h('span', { class: 'badge' });
  const where = h('span', { class: 'title' });
  const next = h('span', { class: 'sub', hidden: true }); // why there is no connection; nothing while there is one
  // Owner's decision: nothing is said while Milestone answers; only a connection that is lost or not answering shows, above the search.
  const trouble = h('div', { class: 'group status', hidden: true }, h('div', { class: 'row' }, h('span', { class: 'grow' }, where, next), state));
  const title = h('h2', {});
  const titleIcon = h('span', { class: 'i' });
  const actions = h('div', { class: 'notch bc actions', hidden: true });
  const main = h('div', { class: 'scroll pad' });
  const banner = h('ak-banner', { kind: 'bad', hidden: true });

  // The side can be dragged wider; its first width is the least.
  const resizer = h('div', { class: 'resizer', role: 'separator', 'aria-orientation': 'vertical', 'aria-label': 'Width of the side', tabindex: '0' });
  let side = null;
  let least = 0;
  const setWidth = (px, remember = true) => {
    least = least || side.getBoundingClientRect().width;
    const width = Math.round(Math.min(Math.max(px, least), window.innerWidth * 0.6));
    side.style.width = width > least ? `${width}px` : '';
    if (remember) keep('oxc.side', width);
  };
  divider(resizer, { move: (e) => setWidth(e.clientX - side.getBoundingClientRect().left), step: (by) => setWidth(side.getBoundingClientRect().width + by), reset: () => setWidth(0) });

  fill(app, h('div', { class: 'screen' },
    side = h('div', { class: 'pane side', density: 'compact' },
      resizer,
      h('div', { class: 'surface' },
        h('div', { class: 'side-in' }, h('div', { class: 'tsplit' }, railBox, treeBox), trouble, search)),
    ),
    h('div', { class: 'pane' },
      h('div', { class: 'surface' }, main),
      h('div', { class: 'notch tl' }, titleIcon, title),
      h('div', { class: 'notch tr' }, corner('config')),
      actions),
  ));
  const config = app.firstElementChild;

  // The two modes: Configuration is this screen, Viewing is one of its own (view.js) that is
  // built when it is asked for and taken down when it is left. Remembered per browser; a link
  // that ends in #viewing… opens the Viewing mode with what it names.
  // While the Viewing mode is on the screen the Configuration does nothing: its page is stopped (polls, live
  // pictures) and taken out, the tree and the status are not read. Coming back builds the page again.
  const rest = () => {
    try { page?.view?.stop?.(); } catch { /* it is taken out anyway */ }
    if (page) page.view = null;
    fill(main);
    stopTree();
    stopServers();
  };
  const wake = () => {
    watchServers();
    watchTree();
    if (page) open(page.key, page.options, false);
    refreshStatus();
    reloadAll();
  };
  const setMode = async (mode, target = '') => {
    closeDial();
    closeSettings();
    if (mode === 'viewing') {
      if (viewing) { if (target) viewing.open(target); return; }
      // Unsaved changes are asked about as on leaving the page: the page is taken down while the other mode shows.
      if (page?.view?.dirty?.()) {
        const how = await unsavedDialog(!!page.view.save);
        if (!how || (how === 'save' && !(await page.view.save()))) {
          if (location.hash) history.replaceState(null, '', location.pathname + location.search);
          return;
        }
      }
      if (viewing || !S.user) return;
      keep(MODE, mode);
      rest();
      config.hidden = true;
      viewing = mountViewing({ tools: corner('viewing'), target, configure: S.admin ? () => setMode('config') : null });
      app.append(viewing.el);
      wallViewing(viewing.wall);
      if (!location.hash.startsWith('#viewing')) history.replaceState(null, '', '#viewing');
    } else {
      keep(MODE, mode);
      const was = viewing;
      viewing?.destroy();
      viewing = null;
      wallViewing(null);
      config.hidden = false;
      if (was) wake();
      document.title = title.textContent === 'OpenXClient' || !title.textContent ? 'OpenXClient' : `${title.textContent} · OpenXClient`;
      if (location.hash) history.replaceState(null, '', location.pathname + location.search);
    }
  };
  function corner(mode) {
    // The other mode first: the one that shows needs no entry. The Client Settings are offered in the Viewing mode only.
    // The documentation is the copy of the website that came with the service, when this build carries it. The settings
    // offer "Install as app" when the browser says the page can be installed (a secure address, and not installed yet).
    return dial(() => [
      mode === 'viewing' ? { label: 'Configuration', icon: 'cog', run: () => setMode('config') } : { label: 'Viewing', icon: 'camera', run: () => setMode('viewing') },
      { label: `Smart bar (${client.keys})`, icon: 'search', run: openSmartBar },
      mode === 'viewing' ? { label: 'Client Settings', icon: 'tune', run: () => openSettings({ install: installPrompt ? installApp : null }) } : null,
      S.docs ? { label: 'Documentation', icon: 'help', href: 'docs/index.html' } : null,
      { label: `Sign out ${S.user || ''}`.trim(), icon: 'logout', run: signOut },
    ]);
  }
  onView((target) => setMode('viewing', target));
  // The smart bar works in both modes: it switches the mode, opens the settings and signs out as the corner does.
  smartBar({ mode: () => (viewing ? 'viewing' : 'config'), setMode, settings: () => openSettings({ install: installPrompt ? installApp : null }), signOut });
  window.onhashchange = () => { if (!S.user) return; if (location.hash.startsWith('#viewing')) setMode('viewing', location.hash.slice(9)); else if (viewing) setMode('config'); };

  if (Number(kept('oxc.side'))) setWidth(Number(kept('oxc.side')), false);

  const chrome = ({ title: text, icon = 'home', actions: list = [] }) => {
    title.textContent = text;
    document.title = text === 'OpenXClient' ? text : `${text} · OpenXClient`;
    titleIcon.innerHTML = ic(icon);
    const shown = list.filter(Boolean);
    fill(actions, ...shown);
    actions.hidden = !shown.length;
  };

  const open = async (key, options = {}, ask = true) => {
    // A page with unsaved changes is not left without a word: save, discard or stay.
    if (ask && page?.view?.dirty?.() && page.key !== key) {
      const how = await unsavedDialog(!!page.view.save);
      if (!how || (how === 'save' && !(await page.view.save()))) return;
    }
    try { page?.view?.stop?.(); } catch { /* the next page comes all the same */ }
    const [mount, param] = route(key);
    keepPage(key);
    const box = h('div', { class: `page stagger${key.startsWith('work:') || key.startsWith('mslog:') || key.startsWith('status') || key.startsWith('dg:') || key === 'overview' || key === 'camreport' || key === 'log' || key === 'activity' ? ' wide' : ''}` });
    fill(main, banner, box);
    main.scrollTop = 0;
    const again = page?.key === key && !page.asked;
    page = { key, options };
    tree.select(key, { follow: !again }); // the same page drawn anew leaves the rail where the user put it
    // A late answer of a page that is gone puts no title and no buttons on the one that shows now.
    page.view = mount(box, { chrome: (x) => { if (box.isConnected) chrome(x); }, param, options, signOut }) || null;
  };
  // A page asked for while the Viewing mode shows (the smart bar): the Configuration comes back with that page.
  onGo((key, options) => { if (viewing) { page = { key, options, view: null, asked: true }; setMode('config'); return; } open(key, options, !(page && page.key === key)); });
  tree.mount(treeBox, (key) => go(key), railBox);
  whenRecordersChange(() => tree.paint()); // the recording servers and cameras under Servers
  whenServersChange(() => tree.paint()); // the failover and mobile servers
  watchServers();
  if (!shell.groups) shell.groups = whenGroupsChange(() => tree.paint()); // the device groups under Devices
  if (!shell.rules) shell.rules = whenRulesChange(() => tree.paint()); // what is under Rules and events
  watchTree();
  reloadGroups(); // after signing in again: the device groups that could not be read meanwhile

  search.addEventListener('input', () => tree.search(search.value));
  // Reloading or closing the tab with unsaved changes: the browser asks in its own words.
  window.onbeforeunload = (e) => { if (page?.view?.dirty?.()) { e.preventDefault(); e.returnValue = ''; return ''; } return undefined; };
  // One listener for the life of the page, however often the shell is built: it finds the search of the shell there is now.
  shell.find = () => (document.body.contains(search) && !config.hidden ? search.querySelector('input') : null);
  if (!shell.keys) {
    shell.keys = true;
    document.addEventListener('keydown', (e) => {
      const field = (e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f' ? shell.find?.() : null;
      if (field) { e.preventDefault(); field.focus(); }
    });
  }

  const paintStatus = () => {
    const st = S.status;
    // Milestone stopped answering: the service leaves it alone for a moment and says for how long.
    const wait = st.heldUntil ? Math.ceil((st.heldUntil - Date.now()) / 1000) : 0;
    const held = st.connected && wait > 0;
    trouble.hidden = st.connected && !held;
    state.className = `badge ${st.connected && !held ? 'on' : 'bad'}`;
    state.textContent = held ? 'Not answering' : st.connected ? 'Connected' : 'Not connected';
    where.textContent = st.connected ? `${st.server || ''} · XProtect ${st.version || ''}` : 'Milestone';
    next.textContent = held ? `Milestone is not answering, trying again in ${wait} s` : st.connected ? '' : st.lastError || '';
    next.hidden = !next.textContent;
    clearTimeout(shell.counting);
    if (held) shell.counting = setTimeout(() => shell.paintStatus?.(), 1000);
    else if (st.heldUntil) { st.heldUntil = 0; refreshStatus(); }
  };
  if (!shell.watching) {
    shell.watching = true;
    watch('status', () => shell.paintStatus?.());
    watch('data', () => shell.onData?.());
  }
  shell.paintStatus = paintStatus;
  let dataSign = '';
  shell.onData = () => {
    tell(banner, S.error);
    if (viewing) return; // the Configuration is at rest: it reads again when it comes back
    tree.paint();
    // A page is built again only when something it shows changed: the clock of the service alone is no change.
    const sign = JSON.stringify([{ ...S.data, now: null }, S.error, S.admin, S.may]);
    const same = sign === dataSign;
    dataSign = sign;
    // A page that keeps edits says so with update(); the others are simply built again.
    if (page && !page.view?.update?.() && !same) {
      const top = main.scrollTop; // the same page, built again: stay where the user was
      open(page.key, page.options, false).then(() => { main.scrollTop = top; });
    }
  };

  chrome({ title: 'OpenXClient' });
  fill(main, h('ak-empty', { kind: 'loading', heading: 'Reading Milestone' }));
  await Promise.all([refreshStatus(), reloadAll()]);
  if (!S.user) return; // signed out while it was read
  // Where this browser was, or what the link asks for.
  const was = kept(MODE);
  // Straight into the Viewing mode: the page of the Configuration is only noted, and built when that mode is left.
  if (!page && (location.hash.startsWith('#viewing') || was === 'viewing')) page = { key: keptPage() || 'overview', options: {}, view: null };
  if (!page) open(keptPage() || 'overview');
  if (location.hash.startsWith('#viewing')) setMode('viewing', location.hash.slice(9)); else if (was === 'viewing') setMode('viewing');
  // Once per installation, at a sign-in or a start of the page, never when the shell is built again for changed rights.
  if (fresh && !linked) offerTour();
  clearInterval(timer);
  let ticks = 0;
  let quiet = 0; // rounds since the data was read
  let seen = S.status.changes; // the count of changes the data that shows was read at
  timer = setInterval(async () => {
    if (!S.user) return;
    if (++ticks % 6 === 0) rights(); // once a minute, in both modes: whether the user is still, or now, an administrator
    if (viewing) return; // the Configuration rests while the Viewing mode is on the screen
    await refreshStatus();
    // Something was changed (a shift started or ended, somebody else works in OpenXClient, Milestone announced it): show
    // it, behind an open dialog once that is closed. What nobody announces is read every five minutes.
    quiet++;
    const changed = S.status.changes !== undefined && S.status.changes !== seen;
    if (document.hidden || document.querySelector('dialog[open]') || !(changed || quiet >= 30)) return;
    quiet = 0;
    seen = S.status.changes;
    reloadAll();
  }, 10000);
}

// ---------- start

whenHeld((seconds) => { S.status = { ...S.status, heldUntil: Date.now() + seconds * 1000 }; shell.paintStatus?.(); });
/**
 * Whether the user is an administrator can change while they are signed in. When the service says
 * otherwise than the page thinks, the shell is built again for the rights there are now.
 */
let asking = false;
let rightsLater = null;
const rightsNote = h('div', { class: 'badge warn rights-note', role: 'status' }, 'Your rights changed; the page updates when you are done');
async function rights() {
  if (asking || !S.user) return;
  asking = true;
  try {
    const who = S.user;
    const session = await get('session');
    if (!S.user || !session.user || S.user !== who || session.user !== who) return; // the answer is for who was signed in when it was asked
    S.reason = !!session.reason;
    const mayChanged = JSON.stringify(session.may || {}) !== JSON.stringify(S.may || {});
    if (!!session.admin !== S.admin) {
      // Not under somebody's hands: unsaved changes and an open dialog are finished first (the
      // service goes by the rights there are now all the same), and a quiet line says why.
      if (page?.view?.dirty?.() || document.querySelector('dialog[open]')) {
        if (!rightsNote.isConnected) document.body.append(rightsNote);
        // The service is asked again when the hands are free, not every two seconds until then.
        clearInterval(rightsLater);
        rightsLater = setInterval(() => { if (asking) return; if (!S.user || !(page?.view?.dirty?.() || document.querySelector('dialog[open]'))) { clearInterval(rightsLater); rightsLater = null; rights(); } }, 1000);
        return;
      }
      rightsNote.remove();
      leave();
      signedIn(session);
      toast(S.admin ? 'You are in the Administrators role of Milestone now.' : 'You are no longer in the Administrators role of Milestone.', { kind: 'warn' });
      await shell();
      return;
    }
    rightsNote.remove(); // taken back before the hands were free
    if (mayChanged) { S.may = session.may || {}; shell.onData?.(); }
  } catch { /* asked again with the next round */ } finally { asking = false; }
}
whenRefusedAsNoAdmin(() => { if (S.admin) rights(); });
whenSignedOut((said) => { if (S.user) { signedIn({}); get('session').then((session) => login(session, said), () => login({}, said)); } });
// The kit takes a tip away when the pointer leaves its element. An element that is drawn anew or hidden under a pointer that
// rests is never left, and its tip would lie over whatever comes next: it is told so then. For the life of the page.
setInterval(() => {
  const tip = document.querySelector('.ak-tip:popover-open');
  if (!tip || document.querySelector(`[aria-describedby="${tip.id}"]`)?.checkVisibility()) return;
  const left = h('i', { hidden: true, 'data-tip': ' ' });
  document.body.append(left);
  left.dispatchEvent(new PointerEvent('pointerout', { bubbles: true }));
  left.remove();
}, 500);
(async () => {
  const back = cameBack();
  let refused = '';
  if (back) {
    fill(app, h('ak-empty', { kind: 'loading', heading: 'Signing in' }));
    try { await post('signin/finish', back); } catch (e) { refused = e.message; }
  }
  let session = {};
  try { session = await get('session'); } catch (e) { if (e.status !== 401) { fill(app, h('ak-empty', { kind: 'error', heading: 'The service does not answer', text: e.message })); return; } session = e.body || {}; }
  S.docs = !!session.docs; // said to everybody, signed in or not: it is no secret that the build carries its documentation
  if (!session.user) return login(session, refused);
  signedIn(session);
  await shell({ fresh: true });
})();
