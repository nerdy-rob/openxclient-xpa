// The alarms of Milestone in the Viewing mode: the panel that takes the place of the camera tree,
// the reading of what changed every 5 s (for the number on the switch and the toast of a new
// alarm), the dialog of one alarm, and what is done to one or several of them. What a user sees
// and may change is Milestone's decision: the service asks with the user's own login.
//
//   alarmCenter({ cameras, onCount, onPanel })
//     .el            the panel (search, state filter, saved filters, list)
//     .open(id)      opens the dialog of an alarm: its cameras play inside it, the grid of the Viewing mode stays as it is
//     .focus()       puts the cursor into the search
//     .shown(on)     the panel is in sight (or not)
//     .destroy()
import { h, fill, toast, when, matches, plural, ic, icon, keep, kept } from './util.js';
import { get, post } from './api.js';
import { liveView } from './live.js';
import { archiveSession, momentTimeline } from './archive.js';
import { askReason } from './reasons.js';
import { client, onClient } from './client.js';
import { chimeFor } from './chime.js';
import { pickDialog } from './picker.js';
import { formDialog, menuAt, isMenuKey, keepFocus, working } from './ui.js';
import { S } from './state.js';

// Milestone writes a person as "name ([basic]\\name)" or "name (DOMAIN\\name)"; the name alone is enough.
const person = (v) => (v || '').replace(/ \((\[[^\]]*\]|[^\\()]+)\\[^()]*\)$/, '');

const EVERY = 5000;
const FILTERS = [['open', 'Open'], ['new', 'New'], ['inprogress', 'In progress'], ['onhold', 'On hold'], ['closed', 'Closed']];
const LEVEL = { new: 1, inprogress: 4, onhold: 9, closed: 11 };
const PRIORITY = { 1: 'high', 2: 'medium', 3: 'low' };
const STATE_ICON = { 1: 'bell', 4: 'tick', 9: 'pause', 11: 'done' }; // New, In progress, On hold, Closed
const thisYear = new Date().getFullYear();
const rowTime = (t) => when(t, new Date(t).getFullYear() === thisYear ? 'stamp' : 'near');
const ACTS = { acknowledge: 'Acknowledge', hold: 'Put on hold', close: 'Close…', assign: 'Assign to me' };
const NOBODY = { id: '', name: 'Nobody' };
/** Somebody in Milestone's form as an item of the picker. */
function personItem(who) {
  const account = /\(([^()]*)\)$/.exec(who)?.[1] || '';
  const basic = /^\[basic\]/i.test(account);
  return { id: who, name: person(who), sub: basic ? 'Basic user' : account, icon: basic ? 'user' : 'windows' };
}
/** What an action may be done to: not to what it would leave as it is. */
const fits = (act, a) => (act === 'acknowledge' ? ![4, 11].includes(a.state.level) : act === 'hold' ? ![9, 11].includes(a.state.level) : act === 'close' ? a.state.level !== 11 : true);

export function alarmCenter({ cameras = () => new Map(), onCount = () => {}, onPanel = () => {} } = {}) {
  let dead = false;
  const open = new Map(); // id → alarm: the open ones, as read and then followed
  let closed = null; // the closed ones while the filter asks for them
  let cursor = null;
  let priorities = []; // [{ id, level, name }]: what Milestone has, as the list of alarms says
  let first = true; // the alarms there are when the page comes are no news
  let since = Date.now();
  let error = '';
  let filter = FILTERS.some(([v]) => v === kept('oxc.alarms.filter')) ? kept('oxc.alarms.filter') : 'open';
  let term = '';
  let picked = new Set();
  let anchor = null;
  let inSight = false;
  let timer = null;
  let readingClosed = false;
  let begun = 0; // readings of the changes, and the latest of them that was answered
  let answered = 0;
  let asked = 0; // alarms asked for to be opened: the last one is shown, whatever answers first
  const told = new Set(); // the toasts of new alarms that may still stand: they go with the Viewing mode

  // ---------- the panel

  const search = h('ak-field', { type: 'search', placeholder: 'Search alarms…' });
  const state = h('ak-select', { value: filter, 'aria-label': 'State', class: 'al-filter' }, FILTERS.map(([v, text]) => h('option', { value: v }, text)));
  const list = h('div', { class: 'tree al-list', role: 'listbox', 'aria-label': 'Alarms', 'aria-multiselectable': 'true', tabindex: '-1' });
  // Saved filters: a state and a search under a name the user gave, in this browser per user (their values are kept, by their choice).
  const savedKey = () => `oxc.alarms.saved.${String(S.user || '').toLowerCase()}`;
  const saved = () => { try { const list = JSON.parse(kept(savedKey(), '[]')); return Array.isArray(list) ? list.filter((x) => x && typeof x.name === 'string' && FILTERS.some(([v]) => v === x.state)) : []; } catch { return []; } };
  const savedButton = h('button', { class: 'pill icon', type: 'button', 'aria-label': 'Saved filters', 'data-tip': 'Saved filters', 'aria-haspopup': 'menu', prop: { innerHTML: ic('filter') } });
  const el = h('div', { class: 'al-panel', hidden: true }, h('div', { class: 'al-head' }, search, state, savedButton), list);

  const all = () => (filter === 'closed' ? closed || [] : [...open.values()].filter((a) => filter === 'open' || a.state.level === LEVEL[filter]));
  const hit = (a) => !term || matches(`${a.name} ${a.message} ${a.source} ${a.localId}`, term);
  const rows = () => all().filter(hit).sort((x, y) => String(y.time).localeCompare(String(x.time)));
  const byId = (id) => open.get(id) || closed?.find((a) => a.id === id) || null;

  function row(a) {
    const level = PRIORITY[a.priority?.level] || 'low';
    // One line: the icon says the state in the colour of the priority; the words are in the tip and for a screen reader.
    const words = [a.priority?.name ? `${a.priority.name} priority` : '', a.state?.name, a.source].filter(Boolean).join(' · ');
    const r = h('div', { class: `tn al-row${picked.has(a.id) ? ' sel' : ''}${a.state?.level === 1 ? ' fresh' : ''}`, role: 'option', tabindex: '-1', 'aria-selected': String(picked.has(a.id)), 'aria-label': `${a.name || ''}, ${words}`, 'data-tip': words, dataset: { id: a.id } },
      icon(STATE_ICON[a.state?.level] || 'bell', `al-i ${level}`), h('span', { class: 'al-name' }, a.name || ''), h('span', { class: 'al-time' }, rowTime(a.time)));
    r.style.setProperty('--d', 0);
    return r;
  }

  let painted = '';
  function paint() {
    if (dead) return;
    const shown = rows();
    // The same rows as before are left as they are: nothing is built anew under the pointer.
    const sign = JSON.stringify([error, filter, term, closed === null, shown.map((a) => [a.id, a.state.level, a.priority?.level, a.assignedTo, a.name, a.source])]);
    // Only the selection changed: the rows there are marked anew.
    if (sign === painted) {
      for (const r of list.querySelectorAll('.al-row')) { const on = picked.has(r.dataset.id); r.classList.toggle('sel', on); r.setAttribute('aria-selected', String(on)); }
      return;
    }
    painted = sign;
    const had = list.contains(document.activeElement) ? document.activeElement.dataset?.id : null;
    const top = list.scrollTop;
    if (error) fill(list, h('ak-empty', { kind: 'error', heading: error }));
    else if (filter === 'closed' && closed === null) fill(list, h('ak-empty', { kind: 'loading', heading: 'Reading the closed alarms' }));
    else if (first && !cursor) fill(list, h('ak-empty', { kind: 'loading', heading: 'Reading the alarms' }));
    else if (!shown.length) fill(list, h('ak-empty', { heading: term ? 'No alarm matches the search' : filter === 'open' ? 'No open alarms' : `No alarms ${FILTERS.find(([v]) => v === filter)[1].toLowerCase()}` }));
    else fill(list, ...shown.map(row));
    list.scrollTop = top;
    const stop = (had && list.querySelector(`[data-id="${CSS.escape(had)}"]`)) || list.querySelector('.al-row.sel') || list.querySelector('.al-row');
    stop?.setAttribute('tabindex', '0');
    if (had) stop?.focus({ preventScroll: true });
  }

  search.addEventListener('input', () => { term = search.value.trim(); paint(); });
  const chooseState = (value) => {
    filter = value;
    keep('oxc.alarms.filter', filter);
    picked = new Set();
    if (filter === 'closed') readClosed(); else closed = null;
    paint();
  };
  state.addEventListener('change', (e) => { if (e.target === state) chooseState(state.value); });
  const apply = (x) => {
    search.value = x.term || '';
    term = search.value.trim();
    state.value = x.state;
    if (x.state !== filter) chooseState(x.state); else paint();
  };
  const SAVED_AT_MOST = 20;
  const saveFilter = async () => {
    const name = h('ak-field', { label: 'Name', value: term || FILTERS.find(([v]) => v === filter)[1] });
    await formDialog({ title: 'Save this filter', body: [name], primary: { label: 'Save', run: () => {
      const text = (name.value || '').trim();
      if (!text) throw new Error('Give the filter a name.');
      if (text.length > 100) throw new Error('A name has at most 100 characters.');
      const others = saved().filter((x) => x.name.toLowerCase() !== text.toLowerCase());
      if (others.length >= SAVED_AT_MOST) throw new Error(`At most ${SAVED_AT_MOST} filters are kept. Delete one first.`);
      keep(savedKey(), JSON.stringify([...others, { name: text, state: filter, term }]));
      toast(`Saved the filter “${text}”`, { kind: 'ok' });
    } } });
  };
  const dropFilter = (x) => { keep(savedKey(), JSON.stringify(saved().filter((y) => y.name !== x.name))); toast(`Deleted the filter “${x.name}”`, { kind: 'ok' }); };
  savedButton.addEventListener('click', () => {
    const list = saved();
    const box = savedButton.getBoundingClientRect();
    menuAt(box.left, box.bottom, [
      ...list.map((x) => ({ label: x.name, icon: 'filter', run: () => apply(x) })),
      ...(list.length ? [{ sep: true }] : []),
      { label: 'Save this filter…', icon: 'plus', run: saveFilter },
      ...(list.length ? [{ sep: true }, { label: 'Delete a saved filter', icon: 'trash', danger: true, items: list.map((x) => ({ label: x.name, run: () => dropFilter(x) })) }] : []),
    ], 'Saved filters');
  });

  async function readClosed() {
    closed = null;
    readingClosed = true;
    paint();
    try {
      const r = await get('alarms?state=closed');
      if (filter === 'closed' && !dead) { closed = r.alarms; error = ''; }
    } catch (e) { if (filter === 'closed') error = e.message; }
    readingClosed = false;
    paint();
  }

  const idsShown = () => [...list.querySelectorAll('.al-row')].map((r) => r.dataset.id);
  const pickedList = () => idsShown().filter((id) => picked.has(id)).map(byId).filter(Boolean);
  function choose(id, { ctrl = false, shift = false } = {}) {
    if (ctrl) { if (picked.has(id)) picked.delete(id); else picked.add(id); } else if (shift && anchor) {
      const order = idsShown();
      const [x, y] = [order.indexOf(anchor), order.indexOf(id)].sort((p, q) => p - q);
      picked = new Set(x < 0 ? [id] : order.slice(x, y + 1));
    } else picked = new Set([id]);
    if (!shift) anchor = id;
    paint();
    const t = list.querySelector(`[data-id="${CSS.escape(id)}"]`);
    if (t) { for (const x of list.querySelectorAll('.al-row')) x.tabIndex = -1; t.tabIndex = 0; t.focus({ preventScroll: true }); }
  }
  list.addEventListener('click', (e) => { const r = e.target.closest('.al-row'); if (r) choose(r.dataset.id, { ctrl: e.ctrlKey || e.metaKey, shift: e.shiftKey }); });
  list.addEventListener('dblclick', (e) => { const r = e.target.closest('.al-row'); if (r) openAlarm(r.dataset.id); });
  list.addEventListener('contextmenu', (e) => {
    const r = e.target.closest('.al-row');
    if (!r) return;
    e.preventDefault();
    if (!picked.has(r.dataset.id)) choose(r.dataset.id);
    menu(e.clientX, e.clientY);
  });
  list.addEventListener('keydown', (e) => {
    const r = e.target.closest?.('.al-row');
    const order = [...list.querySelectorAll('.al-row')];
    const at = order.indexOf(r);
    const to = (n) => { const t = order[n]; if (!t) return; if (e.shiftKey) choose(t.dataset.id, { shift: true }); else { for (const x of order) x.tabIndex = -1; t.tabIndex = 0; t.focus(); } };
    if (e.key === 'ArrowDown') to(at + 1);
    else if (e.key === 'ArrowUp') to(at - 1);
    else if (e.key === 'Home') to(0);
    else if (e.key === 'End') to(order.length - 1);
    else if (e.key === ' ' && r) choose(r.dataset.id, { ctrl: e.ctrlKey || e.metaKey, shift: e.shiftKey });
    else if (e.key === 'Enter' && r) { if (e.ctrlKey || e.shiftKey) choose(r.dataset.id, { ctrl: e.ctrlKey, shift: e.shiftKey }); else openAlarm(r.dataset.id); }
    else if (e.key === 'Escape' && picked.size) { picked = new Set(); paint(); }
    else if (r && (isMenuKey(e))) { if (!picked.has(r.dataset.id)) choose(r.dataset.id); const b = r.getBoundingClientRect(); menu(b.left + 40, b.bottom); }
    else if (e.key === 'Delete') { /* nothing is deleted here */ }
    else return;
    e.preventDefault();
    e.stopPropagation(); // the arrows and Space are the Archive's elsewhere
  });

  function menu(x, y) {
    const chosen = pickedList();
    if (!chosen.length) return;
    const one = chosen.length === 1 ? chosen[0] : null;
    const item = (act) => (chosen.some((a) => fits(act, a)) ? { label: ACTS[act], run: () => (act === 'close' ? closeAsk(chosen) : act_(chosen, act)) } : null);
    menuAt(x, y, [one ? { label: 'Open', key: 'Enter', run: () => openAlarm(one.id) } : null, { sep: true }, item('acknowledge'), item('hold'), item('close'), item('assign'),
      { label: 'Assign to…', run: () => assignAsk(chosen).catch((e) => toast(e.message, { kind: 'bad' })) },
      priorities.length ? { label: 'Priority', items: priorityItems(chosen, (p) => act_(chosen, 'priority', { priority: p.id })) } : null], one ? one.name : plural(chosen.length, 'alarm'));
  }

  /** The priorities as entries of a menu; what all of the alarms have already cannot be chosen. */
  const priorityItems = (alarms, run) => priorities.map((p) => ({ label: p.name, icon: 'bell', tone: PRIORITY[p.level] || 'low', disabled: alarms.every((a) => a.priority?.id === p.id), run: () => run(p) }));

  // ---------- doing something to alarms

  /** Sends one action for some alarms, and reads what changed before it is over. Throws the sentence of a failure. */
  async function send(alarms, action, extra = {}) {
    const ids = alarms.filter((a) => (action === 'priority' ? a.priority?.id !== extra.priority : action === 'comment' || fits(action, a))).map((a) => a.id);
    if (!ids.length) return;
    const r = await post('alarms/act', { ids, action, ...extra });
    await readChanges(true);
    if (filter === 'closed') await readClosed();
    if (r.errors?.length) {
      const why = r.errors[0].error || '';
      throw new Error(ids.length === 1 ? why : `${plural(r.errors.length, 'alarm')} of ${ids.length} ${r.errors.length === 1 ? 'was' : 'were'} not changed: ${why}`);
    }
  }
  /** From the menu: nothing else is started while it runs, a small dialog says what is being done, and what went wrong is said. */
  const DOING = { acknowledge: 'Acknowledging', hold: 'Putting on hold', assign: 'Assigning', priority: 'Changing the priority of' };
  const act_ = (alarms, action, extra = {}) => working(`${DOING[action]} ${alarms.length === 1 ? `“${alarms[0].name}”` : plural(alarms.length, 'alarm')}…`, () => send(alarms, action, extra), '', 'alarms');

  /** Whom the alarms are assigned to: somebody who may see all of them, or nobody. True once it is done. */
  async function assignAsk(alarms, comment = null) {
    const { people } = await get(`alarms/people?ids=${alarms.map((a) => a.id).join(',')}`);
    if (dead) return false;
    const now = alarms[0].assignedTo || '';
    const same = alarms.every((a) => (a.assignedTo || '') === now) && (!now || people.includes(now));
    return !!await pickDialog({
      title: alarms.length === 1 ? `Assign alarm “${alarms[0].name}”` : `Assign ${plural(alarms.length, 'alarm')}`,
      items: people.map(personItem), top: () => [NOBODY], many: false, picked: new Set(same ? [now] : []), placeholder: 'Search users…', empty: 'Nobody matches.', label: 'Users',
      primary: 'Assign', need: 'Choose a person.', run: ([who]) => send(alarms, 'assign', { to: who.id, comment }),
    });
  }

  /** The question before alarms are closed: a reason (when Milestone has reasons for closing) and a comment. */
  async function closeAsk(alarms, { comment = '', after = null } = {}) {
    const one = alarms.length === 1 ? alarms[0] : null;
    let about = null;
    try { about = await get(`alarms/${alarms[0].id}`); } catch { /* asked for by Milestone, if at all, when it is sent */ }
    const reasons = about?.reasons || [];
    const reason = reasons.length ? h('ak-select', { label: 'Reason for closing', value: '' }, h('option', { value: '' }, about.reasonRequired ? 'Choose a reason…' : 'No reason'), reasons.map((r) => h('option', { value: r }, r))) : null;
    const note = h('ak-field', { label: 'Comment', rows: '3', maxlength: '1000', value: comment });
    const done = await formDialog({
      title: one ? `Close alarm “${one.name}”` : `Close ${plural(alarms.length, 'alarm')}`,
      body: [reason, note],
      primary: { label: one ? 'Close alarm' : 'Close alarms', run: async () => {
        if (reason && about.reasonRequired && !reason.value) throw new Error('Choose the reason for closing first.');
        if (one && about?.commentRequired && !note.value.trim()) throw new Error('Write a comment first: Milestone asks for one when this alarm is closed.');
        await send(alarms, 'close', { comment: note.value.trim() || null, reason: reason?.value || null });
        await after?.();
      } },
    });
    return done === 'saved';
  }

  // ---------- one alarm

  let dialog = null;
  let picsOf = null; // ends the open dialog's pictures and lets it go
  function shutDialog() {
    if (!dialog) return;
    const end = picsOf;
    dialog.dataset.gone = '1';
    dialog.removeAttribute('fixed');
    dialog.close();
    end?.(); // also when no close event comes (closed already, or taken out of the page)
  }
  async function openAlarm(id) {
    const turnOf = ++asked;
    let a;
    try { a = await get(`alarms/${encodeURIComponent(id)}`); } catch (e) { if (!dead) toast(e.message, { kind: 'bad' }); return; }
    if (dead || turnOf !== asked) return;
    shutDialog();
    const facts = h('dl', { class: 'al-facts' });
    const history = h('div', { class: 'al-history' });
    const note = h('ak-field', { label: 'Comment', rows: '3', maxlength: '1000' });
    const error = h('p', { class: 'form-error', hidden: true, role: 'alert' });
    const far = h('p', { class: 'form-busy', hidden: true, role: 'status' });
    const button = (label, run, cls = '') => { const b = h('button', { slot: 'foot', class: `pill${cls}`, type: 'button' }, label); b.addEventListener('click', () => doing(b, run)); return b; };
    const ack = button('Acknowledge', () => send([a], 'acknowledge', { comment: typed() }));
    const hold = button('Put on hold', () => send([a], 'hold', { comment: typed() }));
    const end = button('Close…', async () => { if (await closeAsk([a], { comment: note.value.trim() })) note.value = ''; });
    const mine = button('Assign to me', () => send([a], 'assign', { comment: typed() }));
    const say = button('Comment', () => send([a], 'comment', { comment: typed() }), ' primary');
    const inline = (label, run) => { const b = h('button', { class: 'pill tiny', type: 'button' }, label); b.addEventListener('click', () => run(b)); return b; };
    const other = inline('Assign to…', (b) => doing(b, async () => { if (await assignAsk([a], typed())) note.value = ''; }));
    const level = inline('Change…', (b) => { const r = b.getBoundingClientRect(); menuAt(r.left, r.bottom, priorityItems([a], (p) => doing(b, () => send([a], 'priority', { priority: p.id, comment: typed() }))), 'Priority'); });
    const typed = () => note.value.trim() || null;
    const pics = alarmPictures(a);
    const d = h('ak-dialog', { label: a.name || 'Alarm', class: `wide al-dialog${pics ? ' with-cams' : ''}` }, pics?.el, facts, h('div', { class: 'cap' }, 'History'), history, note, far, error, ack, hold, end, mine, say);
    let working = false;
    async function doing(b, run) {
      if (working) return;
      working = true;
      error.hidden = true;
      const all = [ack, hold, end, mine, say, other, level];
      for (const x of all) x.disabled = true;
      b.classList.add('busy');
      d.toggleAttribute('fixed', true);
      try {
        await run();
        if (b !== end && b !== other) note.value = '';
        a = await get(`alarms/${encodeURIComponent(a.id)}`);
        if (!dead) paintOne();
      } catch (e) {
        error.textContent = e.message;
        error.hidden = false;
      } finally {
        working = false;
        b.classList.remove('busy');
        d.toggleAttribute('fixed', false);
        paintButtons();
        if (!dead) keepFocus(b.disabled ? mine : b);
      }
    }
    const cams = () => { const known = cameras(); return a.cameras.filter((c) => known.has(c)).map((c) => known.get(c).name); };
    const fact = (label, value, cls = '', tool = null) => [h('dt', {}, label), h('dd', { class: cls }, value || '–', tool)];
    function paintButtons() {
      ack.disabled = !fits('acknowledge', a);
      hold.disabled = !fits('hold', a);
      end.disabled = !fits('close', a);
      mine.disabled = other.disabled = level.disabled = false;
      say.disabled = !note.value.trim();
    }
    function paintOne() {
      fill(facts, ...[
        fact('Number', String(a.localId ?? '')),
        fact('Message', a.message),
        a.description ? fact('Description', a.description) : [],
        fact('Source', a.source),
        fact('Time', when(a.time)),
        fact('Priority', a.priority?.name, `al-pri ${PRIORITY[a.priority?.level] || 'low'}`, priorities.length ? level : null),
        fact('State', a.state?.name),
        fact('Assigned to', person(a.assignedTo), '', other),
        pics ? [] : fact('Cameras', cams().join(', ')), // the pictures name them
      ].flat());
      fill(history, ...(a.history?.length ? a.history.map((x) => h('div', { class: 'al-step' },
        h('div', { class: 'al-when' }, h('span', {}, when(x.time)), x.by ? h('span', { class: 'sec' }, person(x.by)) : null),
        x.changes?.length ? h('div', {}, x.changes.join(', ')) : null,
        x.comment ? h('div', { class: 'al-comment' }, x.comment) : null)) : [h('p', { class: 'sec' }, a.historyError || 'No history')]));
      paintButtons();
    }
    note.addEventListener('input', () => { say.disabled = working || !note.value.trim(); });
    // While an action is on its way the dialog stays, unless it is taken down (another alarm, closeDialogs, the end of the mode): then its pictures end with it.
    const gone = () => { pics?.destroy(); if (dialog === d) { dialog = null; picsOf = null; } setTimeout(() => d.remove(), 400); };
    d.addEventListener('close', (e) => { if (e.target !== d) return; if (working && !dead && !d.dataset.gone) { d.open(); return; } gone(); });
    d.addEventListener('keydown', (e) => { if (e.key === 'Escape' && working) e.preventDefault(); });
    paintOne();
    dialog = d;
    picsOf = gone;
    document.body.append(d);
    d.open();
  }

  /**
   * The cameras of an alarm inside its dialog (those the user may see, four at most): Live, or the recordings from the
   * moment of the alarm (owner's decision). They are the dialog's own players: the grid of the Viewing mode is not touched.
   */
  function alarmPictures(a) {
    const known = cameras();
    const list = (a.cameras || []).filter((id) => known.has(id)).map((id) => known.get(id)).slice(0, 4);
    if (!list.length) return null;
    const from = Date.parse(a.time);
    const mayPlay = Number.isFinite(from) && list.some((c) => c.playback !== false);
    const seg = h('ak-seg', { value: 'live', label: 'Live or at the alarm' }, h('option', { value: 'live' }, 'Live'), mayPlay ? h('option', { value: 'archive' }, 'At the alarm') : null);
    const playIcon = (on) => ic(on ? 'pause' : 'play');
    const playBtn = h('button', { class: 'pill icon', type: 'button', 'aria-label': 'Pause', prop: { innerHTML: playIcon(true) } });
    const again = h('button', { class: 'pill', type: 'button' }, 'From the alarm');
    const clock = h('span', { class: 'al-clock' });
    const tools = h('div', { class: 'al-play', hidden: true }, playBtn, again, clock);
    const grid = h('div', { class: `al-cams n${list.length}` });
    const scrub = h('div', { class: 'al-scrub', hidden: true });
    const el = h('div', { class: 'al-pics' }, grid, scrub, h('div', { class: 'al-picbar' }, seg, tools));
    let lives = [];
    let session = null;
    let strip = null; // the short timeline round the alarm, while its recordings play
    let timer = 0;
    let playing = true;
    let ended = false; // the dialog is gone: an answer to the question that comes after it opens nothing
    const here = () => !ended && !dead && el.isConnected;
    const stopAll = () => {
      for (const v of lives) v.destroy();
      lives = [];
      session?.close();
      session = null;
      strip?.destroy();
      strip = null;
      scrub.hidden = true;
      scrub.replaceChildren();
      clearInterval(timer);
    };
    const live = () => {
      stopAll();
      tools.hidden = true;
      lives = list.map((c) => liveView({ cameraId: c.id, name: c.name, size: 'tile', open: false }));
      fill(grid, ...lives.map((v) => h('div', { class: 'al-cell' }, v.el)));
      for (const v of lives) v.start();
    };
    let why = null; // the reason given in this dialog, when one is asked (reasons.js): asked once
    // The service refused the recordings for want of a reason (asked since the dialog was opened): Live, and the question.
    const owed = (text) => {
      if (!session) return;
      why = null;
      seg.value = 'live';
      grid.className = `al-cams n${list.length}`;
      live();
      askReason({ refused: true }).then((given) => {
        if (!here()) return;
        // No question came: the session says no reason is asked now, so the service's sentence is said (as the Viewing mode does).
        if (given === '') { toast(text || 'Give a reason for opening the recordings first.', { kind: 'bad' }); return; }
        if (!given) return;
        why = given; seg.value = 'archive'; recorded();
      });
    };
    const recorded = () => {
      stopAll();
      tools.hidden = false;
      const played = list.filter((c) => c.playback !== false);
      session = archiveSession({ cameras: played.map((c) => ({ id: c.id, name: c.name })), time: from, play: 1, reason: why || '', onEnd: (text, state) => { if (state === 'reason') setTimeout(() => owed(text)); } });
      playing = true;
      fill(grid, ...played.map((c, i) => h('div', { class: 'al-cell' }, session.cells[i].el)));
      grid.className = `al-cams n${played.length}`;
      const s = session;
      strip = momentTimeline({ moment: from, cameras: played, now: () => s.now(), seek: (to, exact) => s.seek(to, exact) });
      scrub.replaceChildren(strip.el);
      scrub.hidden = false;
      const paint = () => {
        if (!session) return;
        const on = !!session.clock.playing;
        if (on !== playing) { playing = on; playBtn.innerHTML = playIcon(on); playBtn.setAttribute('aria-label', on ? 'Pause' : 'Play'); }
        const text = when(session.now(), 'stamp');
        if (clock.textContent !== text) clock.textContent = text;
      };
      timer = setInterval(paint, 250);
      paint();
    };
    playBtn.addEventListener('click', () => { if (!session) return; if (session.clock.playing) session.pause(); else session.play(1); });
    again.addEventListener('click', () => { if (!session) return; strip?.home(); session.seek(from, true); session.play(1); });
    seg.addEventListener('change', (e) => { if (e.target !== seg) return; grid.className = `al-cams n${list.length}`; if (e.detail !== 'archive') { live(); return; }
      if (why !== null) { recorded(); return; }
      askReason().then((given) => { if (!here()) return; if (given === null) { seg.value = 'live'; return; } why = given; if (seg.value === 'archive') recorded(); });
    });
    // The settings of this browser for the cells of the Viewing mode (client.js), as classes: no player is touched.
    const dress = () => { el.classList.toggle('dots', client.dots); el.classList.toggle('fills', client.fit === 'fill'); el.classList.toggle('name-hover', client.name === 'hover'); };
    const undress = onClient(dress);
    dress();
    live();
    return { el, destroy() { ended = true; undress(); stopAll(); } };
  }

  // ---------- what changed

  function count() {
    let n = 0;
    for (const a of open.values()) if (a.state.level === 1) n++;
    onCount(n);
  }

  /** Takes changed alarms in: open ones are kept, closed ones go (and join the closed list while it is shown). Answers the new ones. */
  function takeIn(alarms) {
    const fresh = [];
    for (const a of alarms) {
      const known = open.has(a.id) || closed?.some((c) => c.id === a.id);
      if (a.state.level >= 11) {
        open.delete(a.id);
        if (closed && !closed.some((c) => c.id === a.id)) closed.push(a);
      } else {
        if (closed) closed = closed.filter((c) => c.id !== a.id);
        open.set(a.id, a);
      }
      if (!known && !first && a.state.level === 1 && Date.parse(a.time) >= since - 60000) fresh.push(a);
    }
    return fresh;
  }

  function tell(fresh) {
    if (!fresh.length) return;
    if (client.sound) chimeFor(fresh.map((a) => a.id));
    const one = fresh.length === 1 ? fresh[0] : null;
    const go = () => (one ? openAlarm(one.id) : onPanel());
    const leave = toast(one ? `New alarm: ${one.name} – ${one.source || 'unknown source'}` : `${fresh.length} new alarms`, { kind: 'alarm', stay: 10000, action: { label: one ? 'Open' : 'Show', run: go } });
    told.add(leave);
    setTimeout(() => told.delete(leave), 11000);
    // The whole toast opens it, not only its button.
    const t = document.querySelector('.ak-toasts > .ak-toast:last-child');
    if (t) { t.classList.add('al-toast'); t.addEventListener('click', (e) => { if (e.target.closest('button')) return; leave(); go(); }); }
  }

  async function readAll() {
    try {
      const r = await get('alarms?state=open');
      if (dead) return;
      open.clear();
      for (const a of r.alarms) open.set(a.id, a);
      cursor = r.cursor;
      priorities = r.priorities || [];
      error = '';
    } catch (e) { error = e.message; }
  }

  async function readChanges(now = false) {
    if (dead || (!now && document.hidden)) return;
    if (!cursor) { await readAll(); first = false; since = Date.now(); count(); paint(); return; }
    const turnOf = ++begun;
    try {
      const r = await get(`alarms/changes?since=${encodeURIComponent(cursor)}`);
      // An answer overtaken by that of a later reading is older than what is shown: the later one had all of it.
      if (dead || turnOf < answered) return;
      answered = turnOf;
      const before = cursor;
      if (r.cursor) cursor = r.cursor;
      error = '';
      const fresh = takeIn(r.alarms);
      // A reading that was full may have passed changes over: the open list is read again and taken in the same way (a new alarm
      // of the window passed over gets its toast, with the others in one), what left it is closed or gone, and the cursor goes on
      // from the later of the two. When that reading fails, the changes are asked again from where they were.
      if (r.more) {
        const went = cursor;
        let all;
        try { all = await get('alarms?state=open'); } catch (e) { cursor = before; throw e; }
        if (dead) return;
        const still = new Set(all.alarms.map((a) => a.id));
        const left = [...open.keys()].filter((id) => !still.has(id));
        for (const id of left) open.delete(id);
        for (const a of takeIn(all.alarms)) if (!fresh.some((f) => f.id === a.id)) fresh.push(a);
        if (all.priorities?.length) priorities = all.priorities;
        if (all.cursor) cursor = all.cursor;
        if (went && (!cursor || cursor < went)) cursor = went;
        if (left.length && filter === 'closed') { // the closed list learns them as they are now, without a reading shown in between
          const c = await get('alarms?state=closed').catch(() => null);
          if (c && filter === 'closed' && !dead) closed = c.alarms;
        }
      }
      tell(fresh);
    } catch (e) {
      // A limit of the service or a Milestone that does not answer: asked again with the next turn.
      if (e.status !== 429 && e.status !== 503) error = e.message;
    }
    count();
    paint();
  }

  async function turn() {
    clearTimeout(timer);
    if (dead) return;
    await readChanges();
    // The closed ones could not be read: asked for again as long as they are wanted.
    if (!dead && !document.hidden && filter === 'closed' && closed === null && !readingClosed) await readClosed();
    // Alarms Milestone does not give this user (no permission, no Alarm Manager) are asked for once a minute only.
    if (!dead) timer = setTimeout(turn, error && !cursor ? 60000 : EVERY);
  }
  const onVisible = () => { if (!document.hidden) turn(); };
  document.addEventListener('visibilitychange', onVisible);
  turn();

  return {
    el,
    open: openAlarm,
    focus: () => search.querySelector('input')?.focus(),
    shown(on) { inSight = on; el.hidden = !on; if (on) paint(); },
    get inSight() { return inSight; },
    destroy() {
      dead = true;
      clearTimeout(timer);
      document.removeEventListener('visibilitychange', onVisible);
      shutDialog();
      for (const leave of told) leave();
      el.remove();
    },
  };
}
