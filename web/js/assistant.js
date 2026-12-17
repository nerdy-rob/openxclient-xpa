// The assistant: a question in words, answered by a helper on the computer of the service with a plan of
// OpenXClient actions (api/assistant.rs). The plan names things by words; this page finds them among what it
// shows this user already (the trees, the Viewing mode's lists, the users and roles it has read), and asks
// when a name fits several. Steps that only show something run at once; a plan that changes something runs
// when Run is pressed, step by step, through the routes the page uses anyway, with the user's own login.
//
//   askAssistant(text)   opens the dialog; with text the question is asked at once
import { h, toast, plural } from './util.js';
import { get, post, put, del } from './api.js';
import { S, reloadAll } from './state.js';
import { go, view } from './nav.js';
import { allNodes } from './tree.js';
import { said } from './ui.js';
import { reloadGroups } from './devadmin.js';

const EVERY = 2000; // how often an open question is asked about
const CHOICES = 20; // names offered when a word fits several things
const ALL_AT_MOST = 64; // things one word may stand for at once (cameras a grid shows)
const SHOWS = new Set(['showCameras', 'showGroup', 'showView', 'showAlarms', 'openPage']);
const lower = (s) => String(s || '').toLowerCase();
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
  };
}

/** The things a word names: the one of that name, else those whose name holds it. */
function fits(list, word) {
  const w = lower(word);
  const same = list.filter((x) => lower(x.name) === w || lower(x.also) === w);
  return same.length ? same : list.filter((x) => lower(x.name).includes(w));
}

// What each step names (the key in the plan, where it is looked for, what it is called) and says.
const NAMES = {
  cameras: ['cameras', 'camera'], camera: ['cameras', 'camera'], group: ['groups', 'camera group'], view: ['views', 'view'], page: ['pages', 'page'],
  users: ['users', 'user'], role: ['roles', 'role'],
};
const where = (action, key) => (['addToGroup', 'removeFromGroup'].includes(action) && key === 'group' ? ['cameraGroups', 'camera group']
  : ['enableUsers', 'disableUsers'].includes(action) && key === 'users' ? ['basic', 'basic user'] : NAMES[key]);

function words(s, n) {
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
      const found = fits(things[at[0]], word);
      const all = many && found.length > 1 && found.length <= ALL_AT_MOST;
      return { word, what: at[1], found, all, pick: found.length === 1 ? found[0] : all && step.action === 'showCameras' ? { all: found } : null };
    });
  }
  return { step, slots, done: false };
}
const ready = (r) => Object.values(r.slots).every((list) => list.every((x) => x.pick));
const picked = (r, key) => { const seen = new Set(); return r.slots[key].flatMap((x) => x.pick.all || [x.pick]).filter((t) => !seen.has(t.id) && seen.add(t.id)); };
const one = (r, key) => r.slots[key][0].pick;

/** Does one step through the page's routes. */
async function run(r) {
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
    case 'addToRole': return post(`roles/${one(r, 'role').id}/members`, { sids: picked(r, 'users').map((u) => u.id) });
    case 'removeFromRole': for (const u of picked(r, 'users')) await del(`roles/${one(r, 'role').id}/members/${u.id}`); return;
    case 'enableUsers': case 'disableUsers':
      for (const u of picked(r, 'users')) await put(`basicusers/${u.id}/enabled`, { enabled: s.action === 'enableUsers' });
      return;
    default: throw new Error(`The assistant asked for “${s.action}”, which this page does not know.`);
  }
}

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
    if (a.state === 'waiting' || a.state === 'thinking') { timer = setTimeout(poll, EVERY); return; }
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
    plan = p.steps.map((s) => resolve(s, things));
    paint();
    // A plan that only shows something is done at once: nothing in it changes anything.
    if (plan.every((r) => SHOWS.has(r.step.action) && ready(r))) {
      for (const r of plan) await run(r);
      d.close();
      return;
    }
    act.textContent = plan.some((r) => !SHOWS.has(r.step.action)) ? `Run ${plural(plan.length, 'step')}` : 'Show';
  };
  const paint = () => {
    list.replaceChildren(...plan.map((r) => {
      const name = (key) => {
        const slot = r.slots[key];
        return h('span', { class: 'as-names' }, slot.map((x, i) => [i ? ', ' : '', x.pick && x.found.length === 1 ? h('b', null, x.pick.name)
          : x.found.length ? h('ak-select', { 'aria-label': `Which ${x.what} is “${x.word}”`, value: x.pick?.all ? '*' : x.pick?.id || '', onchange: (e) => { x.pick = e.target.value === '*' ? { all: x.found } : x.found.find((f) => f.id === e.target.value) || null; } },
            h('option', { value: '' }, `Which “${x.word}”?`), x.all ? h('option', { value: '*' }, `All ${x.found.length}`) : null, x.found.slice(0, CHOICES).map((f) => h('option', { value: f.id }, f.name)))
            : h('span', { class: 'as-missing' }, `“${x.word}” (no ${x.what} of this name)`)]));
      };
      return h('li', { class: `as-step${r.done ? ' done' : ''}` }, h('span', null, words(r.step, name)), r.done ? said('done', r.note || 'Done', 'on') : null);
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
      for (const r of left) {
        const note = await run(r);
        r.note = typeof note === 'string' ? note : ''; // other steps answer with the route's JSON
        r.done = true;
        changed ||= !SHOWS.has(r.step.action);
        paint();
      }
      toast(`The assistant's plan ran: ${plural(plan.length, 'step')}`, { kind: 'ok' });
      d.close();
    } catch (e) {
      fail(e.message);
      act.textContent = 'Run the rest';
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
