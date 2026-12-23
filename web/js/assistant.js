// The assistant: a question in words, answered by a helper on the computer of the service with a plan of
// OpenXClient actions (api/assistant.rs). The plan names things by words; this page finds them among what it
// shows this user already (the trees, the Viewing mode's lists, the users and roles it has read), and asks
// when a name fits several. Steps that only show something run at once; a plan that changes something runs
// when Run is pressed, step by step, through the routes the page uses anyway, with the user's own login.
//
//   askAssistant(text)   opens the dialog; with text the question is asked at once
import { h, toast, plural, byNameOf, bytes } from './util.js';
import { lasted } from './camreport.js';
import { get, post, put, del, download } from './api.js';
import { S, reloadAll, isAdminUser, isAdminRole } from './state.js';
import { go, view } from './nav.js';
import { allNodes } from './tree.js';
import { said } from './ui.js';
import { reloadGroups } from './devadmin.js';
import { partBodies } from './device.js';
import { SCHEDULED, everyWords } from './pages.js';

const POLL = 2000; // how often an open question is asked about
const CHOICES = 20; // names offered when a word fits several things
const ALL_AT_MOST = 64; // things one word may stand for at once (cameras a grid shows)
const SHOWS = new Set(['showCameras', 'showGroup', 'showView', 'showAlarms', 'openPage', 'cameraReport', 'checkHealth']);
// What the answers of `checkHealth` are about: the words of the plan, what the step says, and where the answer comes from.
const HEALTH = {
  offline: ['Which cameras are offline', 'offline'], problems: ['Which cameras have a problem', 'problem'],
  notrecording: ['Which online cameras are not recording now', 'notrecording'], recordingoff: ['Which cameras have recording switched off', 'recordingoff'],
  storage: ['Which storages are nearly full or not available', null], servers: ['Which recording servers are not connected', null],
  storageuse: ['Which cameras use the most space', null], downtime: ['Which cameras were down in the last week', null],
};
const ANSWERS_AT_MOST = 10; // names an answer lists before "and N more"
const NAME_AT_MOST = 256; // as the service takes a name (NAME_AT_MOST)
const RIGHTS = { live: 'live', archive: 'archive', export: 'export', none: '' }; // templates of catalog.rs
// Words that stand for all of a kind, in a list of names: every camera, every user in no administrator role
// (also written without the hyphen, or "admins").
const EVERY = { cameras: /^all cameras$/, users: /^all non[- ]?admin(istrator)?s$/ };
const lower = (s) => String(s || '').toLowerCase();
const isEvery = (kind, word) => !!EVERY[kind]?.test(lower(word).trim());
const WEEK = ['monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday', 'sunday'];
const quoted = (list) => list.map((x) => `“${x}”`).join(', ');

/** What the page shows this user, by kind: { cameras, groups, views, pages, cameraGroups, roles, users, basic }. */
async function known() {
  const nodes = [];
  try { const walk = (list) => { for (const n of list) { nodes.push(n); if (n.kids?.length) walk(n.kids); } }; walk(allNodes()); } catch { /* no tree yet */ }
  const [cams, views, xviews] = await Promise.all(['viewing/cameras', 'viewing/views', 'viewing/xprotect'].map((p) => get(p).catch(() => null)));
  const once = (list) => { const seen = new Map(); for (const x of list) if (x.id && !seen.has(lower(x.id))) seen.set(lower(x.id), x); return [...seen.values()]; };
  const groups = [{ id: 'all', name: 'All cameras' }]; // the Viewing tree's All cameras, shown like a group
  const walkGroups = (list) => { for (const g of list || []) { groups.push({ id: g.id, name: g.name }); walkGroups(g.groups); } };
  walkGroups(cams?.groups);
  const xv = [];
  const walkX = (list) => { for (const g of list || []) { for (const v of g.views || []) xv.push({ id: `x:${v.id}`, name: v.name, xview: v.id }); walkX(g.groups); } };
  walkX(xviews?.groups);
  return {
    cameras: once([...(cams?.cameras || []).map((c) => ({ id: c.id, name: c.name })), ...nodes.filter((n) => n.kind === 'camera' && n.camera?.id).map((n) => ({ id: n.camera.id, name: n.title }))]),
    groups,
    views: [...(views?.views || []).map((v) => ({ id: v.id, name: v.name })), ...xv],
    pages: once(nodes.filter((n) => n.key && n.title).map((n) => ({ id: n.key, name: n.title }))),
    // the Configuration tree reads device groups only when opened; the Viewing tree's groups are Milestone's camera groups too
    cameraGroups: once([...nodes.filter((n) => n.kind === 'devgroup' && n.devKind === 'cameras' && n.devGroup).map((n) => ({ id: n.devGroup.id, name: n.title })), ...groups.slice(1)]),
    roles: (S.data.roles || []).map((r) => ({ id: r.id, name: r.name })),
    users: (S.data.users || []).map((u) => ({ id: u.sid, name: u.displayName, also: u.account })),
    basic: (S.data.users || []).filter((u) => u.kind !== 'Windows').map((u) => ({ id: u.sid, name: u.displayName, also: u.account })),
    making: [], // roles the plan makes (`createRole`), filled in by the plan
  };
}

/** The things a word names: the one of that name, else those whose name holds it. */
function fits(list, word, kind) {
  const w = lower(word);
  if (isEvery(kind, w)) return kind === 'users' ? list.filter((u) => !isAdminUser(u.id)) : list;
  const same = list.filter((x) => lower(x.name) === w || lower(x.also) === w);
  return same.length ? same : list.filter((x) => lower(x.name).includes(w));
}

// What each step names (the key in the plan, where it is looked for, what it is called) and says.
const NAMES = {
  cameras: ['cameras', 'camera'], camera: ['cameras', 'camera'], group: ['groups', 'camera group'], view: ['views', 'view'], page: ['pages', 'page'],
  users: ['users', 'user'], role: ['roles', 'role'],
};
const where = (action, key) => (['createRole', 'scheduleReport', 'checkHealth'].includes(action) ? null : ['addToGroup', 'removeFromGroup'].includes(action) && key === 'group' ? ['cameraGroups', 'camera group']
  : ['enableUsers', 'disableUsers'].includes(action) && key === 'users' ? ['basic', 'basic user'] : NAMES[key]);

/** A schedule as the plan says it ({report, every, time} in words), in the form the service keeps; null where a part is not understood. */
function scheduleOf(s) {
  const report = Object.keys(SCHEDULED).find((k) => lower(k) === lower(s.report).trim()) || null;
  const e = lower(s.every).trim().replace(/\s+/g, ' ');
  let every = null;
  let day = 0;
  let m;
  if (/^(day|daily|every day)$/.test(e)) every = 'day';
  else if ((m = e.match(/^(?:every )?(?:week|weekly)?\s*(?:on )?(monday|tuesday|wednesday|thursday|friday|saturday|sunday)s?$/))) { every = 'week'; day = WEEK.indexOf(m[1]) + 1; }
  else if ((m = e.match(/^(?:every )?(?:month|monthly)?\s*(?:on )?(?:the )?(?:day )?(\d{1,2})(?:st|nd|rd|th)?$/))) { every = 'month'; day = Number(m[1]); }
  const t = String(s.time || '').trim().match(/^(\d{1,2}):(\d{2})$/);
  const time = t && Number(t[1]) < 24 && Number(t[2]) < 60 ? `${t[1].padStart(2, '0')}:${t[2]}` : null;
  return { id: '', report, every, day, time, enabled: true };
}
const currentFolder = (s) => /^(current|same|)$/.test(lower(s.folder).trim());

function words(s, n, r = {}) {
  switch (s.action) {
    case 'showCameras': return ['Show ', n('cameras')];
    case 'showGroup': return ['Show the camera group ', n('group')];
    case 'showView': return ['Show the view ', n('view')];
    case 'showAlarms': return ['Show the alarms'];
    case 'openPage': return ['Open the page ', n('page')];
    case 'enableCameras': return ['Enable ', n('cameras')];
    case 'disableCameras': return ['Disable ', n('cameras')];
    case 'renameCamera': return ['Rename ', n('camera'), ` to “${s.to}”`];
    case 'addToGroup': return ['Add ', n('cameras'), ' to ', n('group')];
    case 'removeFromGroup': return ['Remove ', n('cameras'), ' from ', n('group')];
    case 'addToRole': return ['Add ', n('users'), ' to the role ', n('role')];
    case 'removeFromRole': return ['Remove ', n('users'), ' from the role ', n('role')];
    case 'enableUsers': return ['Let ', n('users'), ' sign in'];
    case 'disableUsers': return ['Stop ', n('users'), ' from signing in'];
    case 'cameraReport': return ['Download the camera report'];
    case 'checkHealth': return [HEALTH[lower(s.which).trim()]?.[0] || `Check “${s.which}”`];
    case 'setFrameRate': return ['Set the frame rate of ', n('cameras'), ` to ${s.fps} frames a second`];
    case 'renameCameras': return ['Rename ', n('cameras'), ` as “${s.pattern}”`];
    case 'createRole': return ['Make the role ', h('b', null, s.role), RIGHTS[lower(s.rights)] ? ` with the rights “${lower(s.rights)}”` : ''];
    case 'scheduleReport': {
      // What the confirmation has to show: which report, how often, and into which folder.
      const x = scheduleOf(s);
      const folder = currentFolder(s) ? r.reports?.folder : String(s.folder).trim();
      return ['Write ', h('b', null, SCHEDULED[x.report] || s.report), ' ', x.every && x.time ? everyWords(x) : `every ${s.every} at ${s.time}`,
        ' into ', h('b', null, folder || 'the folder of the reports'), currentFolder(s) || !r.reports ? '' : ' (the folder of every report from then on)'];
    }
    default: return [s.action];
  }
}

/** A step with every name found: `slots[key]` is a list of { word, found: [...], all, pick }. Where the step takes a
 *  list, a word may stand for all it fits (`pick.all`); showing cameras takes them all at once, a change only when chosen. */
function resolve(step, things) {
  const slots = {};
  for (const key of Object.keys(step)) {
    const at = where(step.action, key);
    if (!at) continue;
    const list = Array.isArray(step[key]) ? step[key] : [step[key]];
    const many = Array.isArray(step[key]);
    slots[key] = list.map((word) => {
      // a role an earlier step of the plan makes is known by its name until it has an id
      const made = at[0] === 'roles' ? things.making.find((n) => lower(n) === lower(word)) : null;
      if (made) return { word, what: at[1], found: [{ id: '', name: made, making: true }], all: false, pick: { id: '', name: made, making: true } };
      const found = fits(things[at[0]], word, at[0]);
      const every = many && isEvery(at[0], word);
      const all = many && found.length > 1 && (every || found.length <= ALL_AT_MOST);
      return { word, what: at[1], found, all, pick: found.length === 1 ? found[0] : all && (every || step.action === 'showCameras') ? { all: found } : null };
    });
  }
  return { step, slots, done: false };
}
const ready = (r) => Object.values(r.slots).every((list) => list.every((x) => x.pick));
const picked = (r, key) => { const seen = new Set(); return r.slots[key].flatMap((x) => (x.pick.all ? [...x.pick.all].sort(byNameOf) : [x.pick])).filter((t) => !seen.has(t.id) && seen.add(t.id)); };
const one = (r, key) => r.slots[key][0].pick;

// ---------- the frame rate of a camera's streams, among the settings of its driver
// [U] Each driver names it its own way; these are the names looked for (measured where a lab had them: AGENTS.md 6.8).
const FPS_KEY = /^(fps|framerate|framespersecond|maxfps|maxframerate)$/;

/** The frame-rate values of a camera's settings (`GET cameras/{id}`): [{ path, def, value }], path from the part's list. */
function frameRates(cfg) {
  const out = [];
  const walk = (v, d, path) => {
    if (Array.isArray(v)) { v.forEach((x, i) => walk(x, Array.isArray(d) ? d[i] || d[0] : d, [...path, i])); return; }
    if (!v || typeof v !== 'object') return;
    for (const [k, x] of Object.entries(v)) {
      const dk = d?.[k];
      if (x && typeof x === 'object') walk(x, dk, [...path, k]);
      else if (FPS_KEY.test(lower(k).replace(/[^a-z]/g, '')) && dk?.canSet !== false) out.push({ path: [...path, k], def: dk || {}, value: x });
    }
  };
  walk(cfg?.settings, cfg?.definitions?.settings, []);
  return out;
}

/** The value to write for `fps`, in the form Milestone has it, or why it cannot be. */
function frameRateValue(f, fps) {
  const d = f.def;
  if (Array.isArray(d.options) && d.options.length) {
    const o = d.options.find((x) => Number(x.value) === fps);
    return o ? { value: o.value } : { why: `takes ${d.options.map((x) => x.displayName || x.value).join(', ')}` };
  }
  const min = d.MinValue ?? d.minValue;
  const max = d.MaxValue ?? d.maxValue;
  if ((min != null && fps < Number(min)) || (max != null && fps > Number(max))) return { why: `takes ${min ?? 0} to ${max} frames a second` };
  if (d.valueType === 'int' && !Number.isInteger(fps)) return { why: 'takes whole numbers only' };
  return { value: typeof f.value === 'string' ? String(fps) : fps };
}

/** The new names of a bulk rename, in the order the cameras are listed: `{name}` the old name, `{n}` from 1. */
function renamed(cams, pattern) {
  return cams.map((c, i) => ({ c, to: String(pattern).replaceAll('{name}', c.name).replaceAll('{n}', String(i + 1)).trim() }));
}

/** Checks a step before anything of the plan runs, and reads what it needs: the plan runs whole or not at all
 *  when one of its values cannot be taken. Throws the sentence that says why. */
async function prepare(r, plan) {
  const s = r.step;
  switch (s.action) {
    case 'setFrameRate': {
      const fps = Number(String(s.fps).replace(',', '.'));
      if (!Number.isFinite(fps) || fps <= 0 || fps > 1000) throw new Error(`“${s.fps}” is no frame rate.`);
      r.bodies = [];
      for (const c of picked(r, 'cameras')) {
        const found = frameRates(await get(`cameras/${encodeURIComponent(c.id)}`));
        if (!found.length) throw new Error(`Milestone names no frame rate among the settings of “${c.name}”.`);
        const values = found.map((f) => ({ f, ...frameRateValue(f, fps) }));
        const bad = values.find((x) => x.why);
        if (bad) throw new Error(`The frame rate of “${c.name}” cannot be ${fps}: it ${bad.why}.`);
        r.bodies.push({ c, body: partBodies(values.map(({ f, value }) => ({ part: 'settings', path: f.path, value }))).settings });
      }
      return;
    }
    case 'renameCamera': {
      const c = one(r, 'camera');
      if (String(s.to).trim() === c.name) throw new Error(`“${c.name}” has that name already.`);
      return;
    }
    case 'renameCameras': {
      const cams = picked(r, 'cameras');
      if (cams.length > 1 && !/\{(name|n)\}/.test(s.pattern)) throw new Error(`“${s.pattern}” would give ${cams.length} cameras one name: put {name} or {n} into it.`);
      const names = renamed(cams, s.pattern);
      const wrong = names.find((x) => !x.to || x.to.length > NAME_AT_MOST || /[\u0000-\u001f]/.test(x.to));
      if (wrong) throw new Error(`“${wrong.c.name}” cannot be called “${wrong.to}”.`);
      const seen = new Set();
      const twice = names.find((x) => seen.has(lower(x.to)) || !seen.add(lower(x.to)));
      if (twice) throw new Error(`Two cameras would be called “${twice.to}”.`);
      if (names.every((x) => x.to === x.c.name)) throw new Error('Every camera would keep its name.');
      r.names = names;
      return;
    }
    case 'addToRole': {
      // Who becomes an administrator is decided on the role's page, never by a sentence (a model once planned it).
      const x = one(r, 'role');
      const role = !x.making && (S.data.roles || []).find((y) => y.id === x.id);
      if (role && isAdminRole(role)) throw new Error(`The assistant does not add users to the administrator role “${role.name}”; do it on the role's page.`);
      return;
    }
    case 'createRole': {
      if (!(lower(s.rights) in RIGHTS)) throw new Error(`“${s.rights}” are no rights a new role is made with here: live, archive, export or none.`);
      if ((S.data.roles || []).some((x) => lower(x.name) === lower(s.role))) throw new Error(`A role named “${s.role}” exists already.`);
      if (plan.filter((x) => x.step.action === 'createRole' && lower(x.step.role) === lower(s.role)).length > 1) throw new Error(`The plan makes the role “${s.role}” twice.`);
      return;
    }
    case 'scheduleReport': {
      if (!S.admin) throw new Error('Only administrators schedule reports.');
      const x = scheduleOf(s);
      if (!x.report) throw new Error(`“${s.report}” is no report that is written on a schedule: roles and users, camera permissions or the camera report.`);
      if (!x.every) throw new Error(`“${s.every}” is no schedule: every day, every week on a day, or every month on a day.`);
      if (x.every === 'month' && (x.day < 1 || x.day > 28)) throw new Error('A monthly report is written on a day from 1 to 28, which every month has.');
      if (!x.time) throw new Error(`“${s.time}” is no time of day, like 06:00.`);
      // The service checks the folder too (on this computer, and that it can write there); a share is refused here already.
      if (!currentFolder(s) && !/^[a-z]:[\\/]/i.test(String(s.folder).trim())) throw new Error(`“${s.folder}” is no folder on a drive of this computer, like D:\\Reports. Reports are not written to a share or sent anywhere.`);
      r.schedule = x;
      return;
    }
    default:
  }
}

/** Does one step through the page's routes. `made`: the ids of the roles earlier steps made, by name. */
async function run(r, made = new Map()) {
  const s = r.step;
  const cams = () => picked(r, 'cameras');
  switch (s.action) {
    case 'showCameras': return view(`cam/${cams().map((c) => c.id).join(',')}`);
    case 'showGroup': return view(`group/${one(r, 'group').id}`);
    case 'showView': { const v = one(r, 'view'); return view(v.xview ? `xview/${v.xview}` : `view/${v.id}`); }
    case 'showAlarms': return view('alarms');
    case 'openPage': return go(one(r, 'page').id);
    case 'enableCameras': case 'disableCameras':
      for (const c of cams()) await put(`cameras/${encodeURIComponent(c.id)}`, { enabled: s.action === 'enableCameras' });
      return;
    case 'renameCamera': return put(`cameras/${encodeURIComponent(one(r, 'camera').id)}`, { name: s.to });
    case 'addToGroup': {
      const g = one(r, 'group');
      const { added = 0 } = await post(`devicegroups/cameras/${g.id}/members`, { ids: cams().map((c) => c.id) }) || {};
      // the service counts a camera already in the group as done; say so instead of a plain Done
      return added < cams().length ? (added ? `${cams().length - added} already in ${g.name}` : `Already in ${g.name}`) : '';
    }
    case 'removeFromGroup': for (const c of cams()) await del(`devicegroups/cameras/${one(r, 'group').id}/members/${c.id}`); return;
    case 'addToRole': return post(`roles/${roleId(r, made)}/members`, { sids: picked(r, 'users').map((u) => u.id) });
    case 'removeFromRole': for (const u of picked(r, 'users')) await del(`roles/${roleId(r, made)}/members/${u.id}`); return;
    case 'enableUsers': case 'disableUsers':
      for (const u of picked(r, 'users')) await put(`basicusers/${u.id}/enabled`, { enabled: s.action === 'enableUsers' });
      return;
    case 'cameraReport': {
      const left = await download('status/cameras/csv');
      if (left) toast(left, { kind: 'warn' });
      return;
    }
    case 'checkHealth': return health(r, lower(s.which).trim());
    case 'setFrameRate': for (const { c, body } of r.bodies) await put(`cameras/${encodeURIComponent(c.id)}/settings`, body); return;
    case 'renameCameras': for (const { c, to } of r.names) if (to !== c.name) await put(`cameras/${encodeURIComponent(c.id)}`, { name: to }); return;
    case 'scheduleReport': {
      const now = await get('reports');
      const folder = currentFolder(s) ? now.settings.folder : String(s.folder).trim();
      // Every other setting (the naming pattern among them) is sent back as it was read.
      await put('reports/settings', { ...now.settings, schedules: [...(now.settings.schedules || []), r.schedule], folder });
      return '';
    }
    case 'createRole': {
      const role = await post('roleeditor/roles', { name: s.role, description: '', templateId: RIGHTS[lower(s.rights)] || null });
      made.set(lower(s.role), role.id);
      return;
    }
    default: throw new Error(`The assistant asked for “${s.action}”, which this page does not know.`);
  }
}
/** Answers a question about how the system is, out of the system status as this user may see it: the answer is the step's
 *  note, the names its list (`r.items`). Reads only. */
async function health(r, which) {
  const about = HEALTH[which];
  if (!about) throw new Error(`The assistant asked about “${r.step.which}”, which this page cannot answer.`);
  let system = await get('status/system');
  if (!system.ready) system = await post('status/refresh');
  if (about[1]) {
    const found = await get(`status/devices?state=${about[1]}&take=200`);
    r.items = found.rows.map((c) => (c.reason ? `${c.name}: ${c.reason}` : c.name));
    return found.total ? plural(found.total, 'camera') : 'None';
  }
  if (which === 'storageuse') {
    const top = (await get(`status/devices?sort=used&take=${ANSWERS_AT_MOST}`)).rows.filter((c) => c.usedBytes > 0);
    r.items = top.map((c) => `${c.name}: ${bytes(c.usedBytes)}`);
    return top.length ? `${top[0].name} uses the most: ${bytes(top[0].usedBytes)}` : 'The recording servers have not said yet how much space the cameras use';
  }
  if (which === 'downtime') {
    const down = (await get('status/downtime?days=7')).cameras || [];
    r.items = down.map((c) => `${c.name}: down ${lasted(c.downMs)}${c.outages > 1 ? `, ${c.outages} times` : ''}${c.downNow ? ', down now' : ''}`);
    return down.length ? plural(down.length, 'camera') : 'None';
  }
  if (which === 'storage') {
    const bad = system.recorders.flatMap((x) => x.storages.filter((st) => st.level !== 'ok').map((st) => `${x.name} / ${st.name}: ${st.available ? `${st.percent} % full` : 'not available'}`));
    r.items = bad;
    return bad.length ? plural(bad.length, 'storage') : 'None';
  }
  const down = system.recorders.filter((x) => !x.ok);
  r.items = down.map((x) => (x.error ? `${x.name}: ${x.error}` : x.name));
  return down.length ? plural(down.length, 'recording server') : 'None';
}

const roleId = (r, made) => { const x = one(r, 'role'); const id = x.making ? made.get(lower(x.name)) : x.id; if (!id) throw new Error(`The role “${x.name}” was not made.`); return id; };

/** Opens the assistant; with `text` the question goes out at once. */
export function askAssistant(text = '') {
  const question = h('ak-field', { label: 'Question', value: text, maxlength: '2000' });
  const state = h('div', { class: 'as-state', role: 'status' });
  const sayLine = h('p', { class: 'as-say', hidden: true });
  const list = h('ol', { class: 'as-steps' });
  const error = h('p', { class: 'form-error', hidden: true, role: 'alert' });
  const act = h('button', { slot: 'foot', class: 'pill primary', type: 'button' }, 'Ask');
  const close = h('button', { slot: 'foot', class: 'pill', type: 'button', 'data-close': true }, 'Close');
  const d = h('ak-dialog', { label: 'Assistant', class: 'wide' }, question, state, sayLine, list, error, close, act);
  let id = null; // the question on its way
  let timer = 0;
  let plan = null; // the steps with their names found
  let busy = false;
  const made = new Map(); // roles this plan made, by name: "Run the rest" goes on with them
  const fail = (text) => { error.textContent = text; error.hidden = !text; };

  const stopAsking = () => {
    clearTimeout(timer);
    if (id) { del(`assistant/${id}`).catch(() => {}); id = null; }
  };
  const ask = async () => {
    const text = String(question.value || '').trim();
    if (!text) { fail('Type a question first.'); return; }
    fail('');
    plan = null;
    list.replaceChildren();
    sayLine.hidden = true;
    act.disabled = true;
    state.replaceChildren(said('clock', 'Asking…'));
    try { id = (await post('assistant', { text })).id; } catch (e) { fail(e.message); state.replaceChildren(); act.disabled = false; return; }
    poll();
  };
  const poll = async () => {
    if (!id || !d.isConnected) return;
    const mine = id;
    let a;
    try { a = await get(`assistant/${mine}`); } catch (e) { if (id === mine) { id = null; fail(e.message); state.replaceChildren(); act.disabled = false; } return; }
    if (id !== mine) return; // cancelled, or asked anew meanwhile
    if (a.state === 'waiting') state.replaceChildren(said('clock', a.ahead ? `Waiting: ${plural(a.ahead, 'question')} before this one` : 'Waiting for the assistant'));
    else if (a.state === 'thinking') state.replaceChildren(said('clock', `The assistant is thinking (${a.seconds} s)`));
    if (a.state === 'waiting' || a.state === 'thinking') { timer = setTimeout(poll, POLL); return; }
    id = null;
    del(`assistant/${mine}`).catch(() => {}); // read: nothing to keep it for
    state.replaceChildren();
    act.disabled = false;
    if (a.state === 'failed') { fail(a.error); act.textContent = 'Ask'; return; }
    await answered(a.plan);
  };
  const answered = async (p) => {
    sayLine.textContent = p.say || '';
    sayLine.hidden = !p.say;
    if (!p.steps.length) { act.textContent = 'Ask'; return; }
    const things = await known();
    if (!d.isConnected) return;
    things.making = p.steps.filter((s) => s.action === 'createRole').map((s) => s.role);
    plan = p.steps.map((s) => resolve(s, things));
    // The folder a schedule writes into is shown before Run; who may not read it learns why at Run.
    if (S.admin && plan.some((r) => r.step.action === 'scheduleReport')) {
      const reports = await get('reports').catch(() => null);
      for (const r of plan) r.reports = reports;
      if (!d.isConnected) return;
    }
    paint();
    // A plan that only shows something is done at once: nothing in it changes anything.
    if (plan.every((r) => SHOWS.has(r.step.action) && ready(r))) {
      for (const r of plan) {
        const note = await run(r).catch((e) => { fail(e.message); return null; });
        if (r.step.action === 'checkHealth' && typeof note === 'string') { r.note = note; r.done = true; }
      }
      // An answer stays in the dialog; the rest has been shown elsewhere.
      if (!plan.some((r) => r.step.action === 'checkHealth')) { d.close(); return; }
      paint();
      plan = null;
      act.textContent = 'Ask';
      return;
    }
    act.textContent = plan.some((r) => !SHOWS.has(r.step.action)) ? `Run ${plural(plan.length, 'step')}` : 'Show';
  };
  const paint = () => {
    list.replaceChildren(...plan.map((r) => {
      const name = (key) => {
        const slot = r.slots[key];
        return h('span', { class: 'as-names' }, slot.map((x, i) => [i ? ', ' : '', x.pick && x.found.length === 1 ? h('b', null, x.pick.name)
          : x.found.length ? h('ak-select', { 'aria-label': `Which ${x.what} is “${x.word}”`, value: x.pick?.all ? '*' : x.pick?.id || '', onchange: (e) => { x.pick = e.target.value === '*' ? { all: x.found } : x.found.find((f) => f.id === e.target.value) || null; if (r.step.action === 'renameCameras') paint(); } },
            h('option', { value: '' }, `Which “${x.word}”?`), x.all ? h('option', { value: '*' }, `All ${x.found.length}`) : null, x.found.slice(0, CHOICES).map((f) => h('option', { value: f.id }, f.name)))
            : h('span', { class: 'as-missing' }, `“${x.word}” (no ${x.what} of this name)`)]));
      };
      const preview = r.step.action === 'renameCameras' && ready(r) ? renamed(picked(r, 'cameras'), r.step.pattern) : [];
      return h('li', { class: `as-step${r.done ? ' done' : ''}` }, h('span', null, words(r.step, name, r)), r.done ? said('done', r.note || 'Done', 'on') : null,
        preview.length ? h('ul', { class: 'as-preview' }, preview.slice(0, 10).map((x) => h('li', null, `${x.c.name} → ${x.to}`)), preview.length > 10 ? h('li', null, `and ${preview.length - 10} more`) : null) : null,
        r.items?.length ? h('ul', { class: 'as-preview' }, r.items.slice(0, ANSWERS_AT_MOST).map((x) => h('li', null, x)), r.items.length > ANSWERS_AT_MOST ? h('li', null, `and ${r.items.length - ANSWERS_AT_MOST} more`) : null) : null);
    }));
  };
  const runAll = async () => {
    if (!plan) return ask();
    if (busy) return;
    const left = plan.filter((r) => !r.done);
    const missing = left.find((r) => !ready(r));
    if (missing) { fail(`Choose every name first, or ask again: ${quoted(Object.values(missing.slots).flat().filter((x) => !x.pick).map((x) => x.word))}.`); return; }
    busy = true;
    fail('');
    act.disabled = true;
    close.disabled = true;
    d.toggleAttribute('fixed', true);
    let changed = false;
    try {
      for (const r of left) await prepare(r, plan);
      for (const r of left) {
        const note = await run(r, made);
        r.note = typeof note === 'string' ? note : ''; // other steps answer with the route's JSON
        r.done = true;
        changed ||= !SHOWS.has(r.step.action);
        paint();
      }
      toast(`The assistant's plan ran: ${plural(plan.length, 'step')}`, { kind: 'ok' });
      d.close();
    } catch (e) {
      fail(e.message);
      // After a refused check nothing ran: the button stays as it was.
      if (plan.some((r) => r.done)) act.textContent = 'Run the rest';
    } finally {
      busy = false;
      act.disabled = false;
      close.disabled = false;
      d.toggleAttribute('fixed', false);
      if (changed) { reloadAll(true).catch(() => {}); reloadGroups().catch(() => {}); }
    }
  };
  act.addEventListener('click', () => (plan ? runAll() : ask()));
  question.addEventListener('input', () => { if (plan) { plan = null; list.replaceChildren(); sayLine.hidden = true; act.textContent = 'Ask'; } });
  d.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && busy) { e.preventDefault(); return; }
    if (e.key === 'Enter' && !e.shiftKey && e.target.closest('ak-field') && !act.disabled) { e.preventDefault(); act.click(); }
  });
  d.addEventListener('close', (e) => {
    // A select inside that closes its list makes the kit's dialog say "close" too: only a real closing counts.
    if (e.target !== d || d.querySelector('dialog')?.open) return;
    if (busy) { d.open(); return; }
    stopAsking();
    setTimeout(() => d.remove(), 400);
  });
  document.body.append(d);
  d.open();
  setTimeout(() => { if (text) ask(); else question.focus(); }, 50);
}
