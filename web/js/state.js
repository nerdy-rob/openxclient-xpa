// What the page knows: the data of the service, read in one go, and the questions asked of it.
import { get } from './api.js';
import { byName, wall } from './util.js';

const nothing = () => ({ users: [], groups: [], roles: [], memberships: [], access: {}, work: { schedules: [], onDuty: {}, controlled: [], locked: [] }, now: null });
export const S = {
  user: null,
  admin: false, // in the Administrators role of Milestone: only then are OpenXClient's own things shown and changed
  tour: false, // whether the service has never shown its first-start tour (tour.js)
  docs: false, // whether this build carries the documentation (docs/index.html)
  may: {}, // what Milestone lets this user change: cameras, hardware, recorders, management; false is "known not to", anything else is not known
  status: {},
  data: nothing(),
  loaded: false,
  error: '',
};

/**
 * Whether a control that changes something of Milestone is shown: to administrators always, to the
 * others unless Milestone is known to refuse it (`what` is "cameras", "hardware", "recorders",
 * "management", or "addHardware": Read and "Manage hardware" of a recording server, which is not
 * its Edit). What is not known stays, and Milestone's own refusal is shown when it comes.
 */
export const can = (what) => S.admin || S.may?.[what] !== false;
/** Takes who is signed in from an answer of the service. */
export function signedIn(answer) {
  S.user = answer.user || null;
  S.admin = !!answer.admin;
  S.may = answer.may || {};
  S.reason = !!answer.reason; // a reason is asked before recordings are opened (reasons.js)
  S.tour = !!answer.tour; // the first-start tour is still owed by this installation (tour.js)
  if ('docs' in answer) S.docs = !!answer.docs;
  S.assistant = !!answer.assistant; // an administrator set up the assistant (assistant.js)
}

const resets = new Set();
/** A module says how it forgets what it read for the user who was signed in. */
export function onReset(fn) { resets.add(fn); }
/** Nobody is signed in any more: nothing of what was read for them stays in the page. */
export function resetAll() {
  asked++;
  clearTimeout(later);
  S.status = {};
  S.data = nothing();
  S.loaded = false;
  S.error = '';
  index();
  for (const fn of resets) { try { fn(); } catch { /* the others still forget */ } }
}

let asked = 0; // grows when the user changes: a reading that was on its way for the one before is dropped
let readings = 0; // numbers the full readings as they start
let newest = 0; // the number of the one shown: one that started earlier and comes later is not taken any more
let later = null;
const bus = new EventTarget();
/** Runs `fn` whenever the data or the status changed. Returns a function that stops it. */
export function watch(what, fn) {
  bus.addEventListener(what, fn);
  return () => bus.removeEventListener(what, fn);
}
const tell = (what) => bus.dispatchEvent(new Event(what));

let ix = {};
function index() {
  const d = S.data;
  // A user who is not an administrator is not given everything: what is missing is empty.
  const empty = nothing();
  for (const key of Object.keys(empty)) if (d[key] === undefined || d[key] === null) d[key] = empty[key];
  d.work = { ...empty.work, ...d.work };
  // Users, groups, their members, roles and work schedules have no order of their own: by name, once, for every list, tree and picker.
  d.users?.sort((a, b) => byName(a.displayName, b.displayName));
  d.groups?.sort((a, b) => byName(a.name, b.name));
  for (const g of d.groups || []) g.members?.sort((a, b) => byName(a.displayName, b.displayName));
  d.roles?.sort((a, b) => byName(a.name, b.name));
  d.work?.schedules?.sort((a, b) => byName(a.name, b.name));
  ix = {
    user: new Map(d.users.map((u) => [u.sid.toUpperCase(), u])),
    group: new Map(d.groups.map((g) => [g.id, g])),
    role: new Map(d.roles.map((r) => [r.id.toLowerCase(), r])),
  };
}
index();

export const user = (sid) => ix.user.get(String(sid).toUpperCase());
export const group = (id) => ix.group.get(id);
export const role = (id) => ix.role.get(String(id).toLowerCase());
export const now = () => wall(S.data.now) || new Date();
export const sameId = (a, b) => String(a).toLowerCase() === String(b).toLowerCase();
/** The tone of a camera by its state, in the trees, the pickers and the smart bar. */
export const CAM_TONE = { online: 'ok', offline: 'bad', unlicensed: 'off', disabled: 'off', unknown: 'off' };
let offList = null; // the list `offSet` was made of
let offSet = new Set();
/** Whether Milestone says this basic user cannot log in now: deactivated by a work schedule or by hand. */
export const isDisabled = (sid) => {
  if (offList !== S.data.disabled) { offList = S.data.disabled; offSet = new Set(offList || []); }
  return offSet.has(String(sid).toUpperCase());
};
/** On an active work schedule: its shifts decide when the user can log in. */
export const isControlled = (sid) => (S.data.work?.controlled || []).includes(String(sid).toUpperCase());
/** Deactivated by a work schedule, because the user is off shift. */
export const isOffShift = (sid) => (S.data.work?.locked || []).includes(String(sid).toUpperCase());
export const onShift = (sid) => S.data.work?.onDuty?.[String(sid).toUpperCase()];
export const isAdminRole = (r) => r.roleType !== 'UserDefined';
/** In an administrator role: such users are never deactivated, and stay out of user groups and work schedules. */
export const isAdminUser = (sid) => membershipsOf(sid).some((m) => { const r = role(m.roleId); return !!r && isAdminRole(r); });
export const ADMIN_WHY = 'administrator: never deactivated';
/** Splits users into those that may go into a group or onto a shift, and the administrators among them. */
export const withoutAdmins = (users) => ({ ok: users.filter((u) => !isAdminUser(u.sid)), admins: users.filter((u) => isAdminUser(u.sid)) });

export const groupsOf = (sid) => S.data.groups.filter((g) => g.members.some((m) => sameId(m.sid, sid)));
export const membershipsOf = (sid) => S.data.memberships.filter((m) => sameId(m.sid, sid));
export const membersOf = (roleId) => S.data.memberships.filter((m) => sameId(m.roleId, roleId));
export const warningsOf = (sid) => S.data.access[String(sid).toUpperCase()]?.warnings || [];
export const rolesOf = (sid) => S.data.access[String(sid).toUpperCase()]?.roles || [];
export const groupName = (id) => group(id)?.name || '(deleted group)';

/** The work schedules that name a group on any day. */
export const schedulesOf = (g) => S.data.work.schedules.filter((w) => Object.values(w.days || {}).some((d) => d.groupIds.includes(g.id))).sort((a, b) => byName(a.name, b.name));
/** "On Guards December": those schedules in words. */
export function groupUseText(g) {
  const on = schedulesOf(g).map((w) => w.name);
  return on.length ? `On ${on.join(', ')}` : 'On no work schedule';
}

export const sortedUsers = (list) => [...list].sort((a, b) => byName(a.displayName, b.displayName));

// ---------- reading

export async function refreshStatus() {
  const mine = asked;
  try {
    const status = await get('status');
    if (mine !== asked) return;
    S.status = { ...status, heldUntil: status.milestoneWait ? Date.now() + status.milestoneWait * 1000 : 0 };
  } catch (e) {
    if (mine !== asked) return;
    S.status = { connected: false, lastError: e.message };
  }
  tell('status');
}

let edits = 0; // counts the local reads, so a slow full read that started before one does not undo it
/** Reads everything. `fresh` makes the service ask Milestone again instead of using what it read a moment ago. */
export async function reloadAll(fresh = false) {
  const mine = asked;
  const number = ++readings;
  const late = () => mine !== asked || number < newest; // somebody else is signed in, or a later reading is shown already
  try {
    const before = edits;
    // "Too many requests" is the service holding this page back, not Milestone being away:
    // what it has is taken, and failing that what the page has stays as it is.
    let held = null;
    const read = (path) => get(path).catch((e) => { if (e.status !== 429) throw e; held = e; return null; });
    let data = (await read(fresh ? 'data?refresh=1' : 'data')) || (fresh ? await read('data') : null);
    if (!data) {
      if (mine === asked && S.loaded) tell('data');
      if (S.loaded) return;
      throw held; // the very first reading: nothing is there to show, and the banner says why
    }
    if (before !== edits) data = { ...data, ...(await get('data/local')) };
    if (late()) return;
    newest = number;
    S.data = data;
    S.error = '';
  } catch (e) {
    if (late() || e.status === 401) return;
    // Milestone is away: what the service keeps itself is still shown.
    S.error = e.message;
    try { const local = await get('data/local'); if (late()) return; S.data = { ...S.data, ...local }; } catch { /* the service is away too */ }
  }
  S.loaded = true;
  index();
  tell('data');
}

/**
 * After an edit of groups or work schedules: shows it at once, and reads again a moment later,
 * when the service has activated and deactivated the users in Milestone.
 */
export async function reloadLocal() {
  const mine = asked;
  try {
    const local = await get('data/local');
    if (mine !== asked) return;
    edits++;
    S.data = { ...S.data, ...local };
    index();
    tell('data');
  } catch { if (mine !== asked) return; /* else the full read below says what is wrong */ }
  clearTimeout(later);
  later = setTimeout(async () => {
    await refreshStatus();
    await reloadAll();
  }, 3000);
}
