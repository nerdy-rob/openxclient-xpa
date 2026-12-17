// One camera and one hardware: the live pictures on the left, on the right the tabs Management
// Client has for it. What Milestone lets be set is a field right in its tab; the changes are kept
// until "Save" (a bar at the bottom), also while another tab or the search is shown. The fields are
// built from Milestone's own "?definitions": whether a value can be set, its kind, its choices.
import { h, fill, bytes, debounce, truth, boolAs, numAs, toast, labelled, when, findToggle, icon, arrow, kept, keep, byName, byNameOf } from './util.js';
import { get, post, put } from './api.js';
import { presetsPane } from './presets.js';
import { can as allowed, sameId } from './state.js';
import { formDialog, confirmDialog, divider, enabledWord, keepFocus } from './ui.js';
import { pickDialog } from './picker.js';
import { go, view as openViewing } from './nav.js';
import { liveView, liveTiles, stateWord, figures } from './live.js';
import { EVERY, poll, tell, keeps, lastStatus, rereadTree, hardwareById, starting, startingHardware, notStarting } from './status.js';
import { painter, twoMasks, masksXml, SOLID, regionsParse, regionsText, resample, GRIDS, gridOf, gridName } from './regions.js';

const HIDDEN = new Set(['id', 'relations', 'displayName', 'lastModified', 'createdDate', 'streamReferenceId', 'edgeTrackId']);
// Short words that are written in capitals wherever a key has them ("ptzCOMPort" is "PTZ COM port").
const ACRONYMS = ['PTZ', 'FPS', 'COM', 'OSD', 'GOP', 'TTL', 'SSM', 'HTTPS', 'HTTP', 'MAC', 'IP', 'ID', 'URL', 'TCP', 'UDP', 'RTSP', 'RTP', 'TLS', 'SRTP', 'NTP', 'DNS', 'IR', 'WDR', 'JPEG', 'MJPEG', 'MPEG', 'H264', 'H265', 'PIR', 'LED', 'API', 'XML', 'GUID', 'SD', 'HDMI', 'USB', 'ONVIF', 'DHCP'];
const UPPER = new Map(ACRONYMS.map((a) => [a.toLowerCase(), a]));
/**
 * A key of Milestone as a label: "ptzEnabled" is "PTZ enabled", "zFpsMode" is "Zipstream FPS mode",
 * "maxGOPSize" is "Max GOP size". A key that starts with an abbreviation has its first letter
 * small ("hTTPSPort", "mACAddress", "fPS"): that letter belongs to the capitals after it. Only
 * the keys of Zipstream start with a "z" that means it; "zOrder" is "Z order".
 */
export function label(key) {
  const words = key.replace(/^([a-z])(?=[A-Z]{2})/, (c) => c.toUpperCase()).replace(/^httpS(?=[A-Z])/, 'HTTPS').replace(/^z(?=Fps|Gop|Strength|Profile)/, 'Zipstream')
    .replace(/([a-z0-9])([A-Z])/g, '$1 $2').replace(/([A-Z]+)([A-Z][a-z])/g, '$1 $2').split(/[\s_]+/).filter(Boolean);
  return words.map((w, i) => UPPER.get(w.toLowerCase()) || (/^[A-Z0-9]+$/.test(w) ? w : i === 0 ? w[0].toUpperCase() + w.slice(1).toLowerCase() : w.toLowerCase())).join(' ');
}
export const yes = (v) => (v === undefined || v === null ? '' : v ? 'Yes' : 'No');
export const day = (iso) => when(iso, 'near');
// A value of Milestone as a short text: what is nested or empty is left out.
/** What a device does while a failover server stands in for its recording server. */
export const DURING = [['FullSupport', 'Full support'], ['LiveOnly', 'Live only'], ['Disabled', 'Disabled']];
export const plain = (v) => (v === null || v === undefined || v === '' || typeof v === 'object' ? '' : typeof v === 'boolean' ? yes(v) : String(v));
export const fact = (text, value, cls = '') => (value === null || value === undefined || value === '' ? null : h('div', { class: 'row' }, h('span', { class: 'sec cam-key' }, text), h('span', { class: `grow cam-value ${cls}` }, value)));
export const jump = (text, value, key) => h('button', { class: 'row', type: 'button', onclick: () => go(key) }, h('span', { class: 'sec cam-key' }, text), h('span', { class: 'grow cam-value' }, value), arrow());
export const section = (title, ...rows) => (rows.flat().some(Boolean) ? [h('div', { class: 'cap' }, title), h('div', { class: 'group' }, rows)] : null);
const SETTABLE = ['enum', 'bool', 'int', 'double', 'slider', 'string'];
/**
 * Whether a value is a document of the driver (what a PTZ camera can do, its presets): a text
 * that starts with "<" and ends with ">", however short or odd. Milestone marks those as not
 * settable; one it does not mark stays read-only all the same, never a one-line field. A text
 * with a "<" somewhere in it ("Gate <north>") is none, and a property of the item itself (its
 * name, its description: `def.own`) never is, whatever it holds.
 */
function driverXml(v, def) {
  if (def?.own || typeof v !== 'string') return false;
  const t = v.trim();
  return t.length > 1 && t.startsWith('<') && t.endsWith('>');
}
const settable = (v, def) => !!def?.canSet && SETTABLE.includes(def.valueType) && !driverXml(v, def);
/** "true" and "false" as a choice of the driver are Yes and No, whatever it calls them. */
const optionName = (o) => (/^(true|false)$/i.test(String(o.displayName ?? o.value)) ? yes(truth(String(o.value))) : o.displayName || String(o.value) || 'None');
const shown = (v, def) => {
  if (typeof v === 'boolean') return yes(v);
  if (v === null || v === '' || v === undefined) return '–';
  if (driverXml(v, def)) return v.trim().length < 40 ? v.trim() : '(set by the driver)';
  const option = def?.options?.find((o) => String(o.value) === String(v));
  return option ? optionName(option) : def?.valueType === 'enum' && /^(true|false)$/i.test(String(v)) ? yes(truth(String(v))) : String(v);
};
/** Why a typed number cannot be saved, as a sentence, or nothing: the definition's least and largest value (text in the server's language too: "0,01"), and whole numbers where it takes only those. */
export function numberError(text, def, typed) {
  const n = Number(typed);
  if (String(typed).trim() === '' || !Number.isFinite(n)) return 'Type a number.';
  const [min, max] = [def?.MinValue, def?.MaxValue].map((x) => { const b = x === undefined || x === null || x === '' ? NaN : Number(String(x).replace(',', '.')); return Number.isFinite(b) ? b : null; });
  if ((min !== null && n < min) || (max !== null && n > max)) return min !== null && max !== null ? `${text} must be between ${min} and ${max}.` : min !== null ? `${text} must be at least ${min}.` : `${text} must be at most ${max}.`;
  if ((def?.whole || def?.valueType === 'int') && !Number.isInteger(n)) return `${text} takes whole numbers only.`;
  return '';
}

/**
 * One value: a field when Milestone lets it be set and this page saves its part, else a text.
 * `edit.get(path)` and `edit.set(path, value, original)` keep what was changed; `edit.bad(path, on)`
 * says that a field shows no number. A value goes back as it came: "30" as a text, "False" as "True".
 */
function control(k, v, def, path, edit, text = label(k)) {
  if (!edit.can || !settable(v, def)) return h('span', { class: 'grow cam-value' }, def?.secret ? 'Not shown' : shown(v, def));
  const kind = def.valueType;
  const now = edit.get(path);
  const cur = now === undefined ? v : now;
  if (def.slider) {
    const el = labelled(h('ak-slider', { value: String(cur ?? def.MinValue), min: String(def.MinValue), max: String(def.MaxValue), step: String(def.StepValue || 1), class: 'cam-slide', 'data-tip': `${def.MinValue} to ${def.MaxValue}` }), text);
    el.addEventListener('change', (e) => { if (e.target === el) edit.set(path, numAs(v, Number(e.detail ?? el.value)), v); });
    return h('span', { class: 'grow cam-ctl' }, el);
  }
  if (kind === 'bool' || typeof v === 'boolean') {
    const el = h('ak-switch', { checked: truth(cur), 'aria-label': text });
    el.addEventListener('change', () => edit.set(path, boolAs(v, !!el.checked), v));
    return h('span', { class: 'grow cam-ctl' }, el);
  }
  if (kind === 'enum') {
    const options = [...(def.options || [])];
    // A value that is none of the choices is one more choice; no value at all (null) is "Not set".
    const unset = v === null || v === undefined;
    if (!options.some((o) => String(o.value) === String(cur))) options.unshift({ value: cur, displayName: cur === null || cur === undefined ? 'Not set' : String(cur) });
    const el = h('ak-select', { value: String(cur), 'aria-label': text, class: 'cam-in' }, options.map((o) => h('option', { value: String(o.value) }, optionName(o))));
    el.addEventListener('change', (e) => {
      if (e.target !== el) return;
      const picked = String(e.detail ?? el.value);
      // "Not set" chosen again is the value as it came (null), not the text "null".
      edit.set(path, unset && picked === String(v) ? v : typeof v === 'number' ? Number(picked) : picked, v);
    });
    return h('span', { class: 'grow cam-ctl' }, el);
  }
  const numeric = kind !== 'string';
  const none = v === null || v === undefined || v === '';
  const el = labelled(h('ak-field', { type: numeric ? 'number' : def.secret ? 'password' : 'text', autocomplete: def.secret ? 'new-password' : null, placeholder: def.secret ? 'Leave empty to keep' : null, value: String(cur ?? ''), 'aria-label': text, class: `cam-in${numeric ? '' : ' text'}`, min: def.MinValue ?? null, max: def.MaxValue ?? null, step: numeric ? (kind === 'double' ? 'any' : def.StepValue || '1') : null,
    maxlength: numeric ? null : def.maxLength ?? null, 'data-tip': def.tip || (numeric && def.MinValue !== undefined && def.MaxValue !== undefined ? `${def.MinValue} to ${def.MaxValue}` : null) }), text);
  el.addEventListener('input', () => {
    const t = String(el.value ?? '');
    if (!numeric || (none && t.trim() === '')) { el.error = ''; edit.bad?.(path, false); edit.set(path, none && t === '' ? v : t, v); return; }
    // A number that may be left out (`def.optional`) is taken away by emptying its field: sent as null.
    if (def.optional && t.trim() === '') { el.error = ''; edit.bad?.(path, false); edit.set(path, null, v); return; }
    // An emptied field is not the old number, and a number Milestone would refuse is not sent: the
    // field is marked and says why, and nothing is saved until it is put right.
    const why = numberError(text, def, t);
    el.error = why;
    edit.bad?.(path, !!why, t);
    if (!why) edit.set(path, numAs(v, t), v);
  });
  const half = numeric ? edit.typed?.(path) : undefined;
  if (half !== undefined) { el.value = half; el.error = numberError(text, def, half); }
  return h('span', { class: 'grow cam-ctl' }, el);
}

// What is not shown at all, per kind of page: values few people need. A text matches the key or its
// label, whatever the case; a pattern matches a part of either (both in small letters). Nothing is
// written for them and the search does not find them.
const among = (list) => (k) => { const key = k.toLowerCase(), text = label(k).toLowerCase(); return list.some((m) => (m instanceof RegExp ? m.test(key) || m.test(text) : key === m.toLowerCase() || text === m.toLowerCase())); };
// What a driver says its PTZ can do ("PTZ home support": yes or no) is no setting: PTZ control reads it from Milestone itself.
const PTZ_CAN = [/^ptzcenteronpositioninview$/, /^ptzcenterandzoomtorectangle$/, /^ptz\w*support$/, /^ptzipix$/, /^ptzuseptzdeviceid$/];
export const LEFT = {
  hardware: among([...PTZ_CAN, /multicast/, 'Absolute time', 'Zipstream Supported Type', 'OSD Metadata Type', 'Bandwidth', 'Serial number', 'Detected Model Name']),
  device: among([/multicast/]),
  camera: among([/^brightness$/, /^sharpness$/, /^contrast$/, /^saturation$/, /^white ?balance/, /^black ?and ?white ?mode$/, /^osd/, /multicast/, ...PTZ_CAN]),
};
// Sections by name, "General" first; the entries of a list keep their place (streams are told apart by it).
const sectionOrder = (a, b) => Number(b === 'General') - Number(a === 'General') || byName(a, b);
const NONE_LEFT = () => false;

/** A part of the configuration as folding groups, however Milestone nests it. `left(key)` says what is not shown (one of LEFT). */
export function sheet(part, defs, edit, none = 'Nothing configured', left = NONE_LEFT) {
  if (part === null || part === undefined) return h('ak-empty', { heading: 'Not available', text: 'Milestone did not give this part to the service.' });
  const items = Array.isArray(part) ? part : [part];
  if (!items.length) return h('ak-empty', { heading: none });
  const seen = (k, def) => !HIDDEN.has(k) && !def?.hidden && !left(k);
  const leaves = (x, d) => Object.entries(x).filter(([kk, vv]) => kk !== 'name' && seen(kk, d[kk]) && (vv === null || typeof vv !== 'object'));
  const group = (title, o, d, path, open) => {
    d = d || {};
    const flat = Object.entries(o).filter(([k, v]) => seen(k, d[k]) && (v === null || typeof v !== 'object')).sort(([a], [b]) => byName(label(a), label(b)));
    const titleOf = ([k, v]) => (Array.isArray(v) ? label(k) : v.displayName || v.name || label(k));
    const nested = Object.entries(o).filter(([k, v]) => seen(k, d[k]) && v && typeof v === 'object' && !(Array.isArray(v) && v.every((x) => !x || typeof x !== 'object' || ('type' in x && 'id' in x && Object.keys(x).length === 2)))).sort((a, b) => sectionOrder(titleOf(a), titleOf(b)));
    const rows = flat.map(([k, v]) => h('div', { class: 'row' }, h('span', { class: 'sec cam-key' }, label(k)), control(k, v, d[k], [...path, k], edit)));
    const inner = nested.flatMap(([k, v], at) => {
      // The first group under a part that has no values of its own is open (of a list: the only one): nobody has to press to see anything.
      if (!Array.isArray(v)) return [group(v.displayName || v.name || label(k), v, d[k], [...path, k], !title && !rows.length && at === 0)];
      const list = v.map((x, i) => [x, i]).filter(([x]) => x && typeof x === 'object');
      const dk = Array.isArray(d[k]) ? d[k] : [];
      const of = (i) => dk[i] || dk[0] || {};
      // Many small things: one row each, not a group each.
      if (list.length > 3 && list.every(([x, i]) => leaves(x, of(i)).length <= 2)) {
        return [h('div', { class: 'group' }, list.map(([x, i]) => h('div', { class: 'row' }, h('span', { class: 'grow cam-key wide' }, x.displayName || x.name || `${label(k)} ${i + 1}`),
          leaves(x, of(i)).map(([kk, vv]) => h('span', { class: 'cam-pair', 'data-tip': label(kk) }, control(kk, vv, of(i)[kk], [...path, k, i, kk], edit))))))];
      }
      return list.map(([x, i]) => group(x.displayName || x.name || `${label(k)} ${i + 1}`, x, of(i), [...path, k, i], !title && !rows.length && nested.length === 1 && list.length === 1));
    });
    if (!rows.length && !inner.length) return null;
    if (!title && !rows.length) return inner;
    return h('details', { class: 'cam-fold', open: open || null }, h('summary', {}, icon('chevron', 'tw'), title || 'General', h('span', { class: 'tc' }, rows.length ? String(rows.length) : '')), rows.length ? h('div', { class: 'group' }, rows) : null, inner);
  };
  const out = items.map((o, i) => group(items.length > 1 ? o.displayName || o.name || `${i + 1}` : '', o, Array.isArray(defs) ? defs[i] || defs[0] : defs, [i], true)).flat().filter(Boolean);
  return out.length ? out : h('ak-empty', { heading: none });
}

/** The bodies of changed values `[{ part, path, value }]`, one per part in the shape of the part. In a list the place
 *  counts: the entries before are empty objects. The first step of a path is the part itself (there is one of each). */
export function partBodies(changes) {
  const bodies = {};
  for (const { part, path, value } of changes) {
    let at = (bodies[part] ||= {});
    const steps = path.slice(1);
    steps.forEach((step, i) => {
      if (i === steps.length - 1) { at[step] = value; return; }
      if (at[step] === undefined) at[step] = typeof steps[i + 1] === 'number' ? [] : {};
      at = at[step];
    });
  }
  const fix = (v) => (Array.isArray(v) ? Array.from(v, (one) => (one === undefined ? {} : fix(one))) : v && typeof v === 'object' ? Object.fromEntries(Object.entries(v).map(([k, one]) => [k, fix(one)])) : v);
  return Object.fromEntries(Object.entries(bodies).map(([part, body]) => [part, fix(body)]));
}

// ---------- every value as an entry { tab, group, part, path, k, text, v, def }: what the purpose-made tabs and the search are built from

/** The entries of chosen properties: `spec` rows are [tab, group, key, text, what to add to the definition]. */
export function chosen(spec, part, o, defs, path = [0]) {
  return spec.filter(([, , key]) => o && o[key] !== undefined).map(([tab, group, key, text, over]) => ({ tab, group, part, path: [...path, key], k: key, text, v: o[key], def: { ...(defs || {})[key], own: true, ...over } }));
}

/** The entries of a whole part, however it is nested: the group is the way to the value. */
export function walked(tab, part, data, defs, left = NONE_LEFT) {
  const out = [];
  const walk = (o, d, path, group) => {
    for (const [k, v] of Object.entries(o || {})) {
      const def = (d || {})[k];
      if (HIDDEN.has(k) || def?.hidden || left(k)) continue;
      const under = (x, i) => [group, x.displayName || x.name || (i === undefined ? label(k) : `${label(k)} ${i + 1}`)].filter(Boolean).join(' › ');
      if (v === null || typeof v !== 'object') out.push({ tab, group, part, path: [...path, k], k, text: label(k), v, def });
      else if (!Array.isArray(v)) walk(v, def, [...path, k], under(v));
      else v.forEach((x, i) => { if (x && typeof x === 'object' && !('type' in x && 'id' in x && Object.keys(x).length === 2)) walk(x, (Array.isArray(def) ? def[i] || def[0] : null), [...path, k, i], under(x, i)); });
    }
  };
  (Array.isArray(data) ? data : []).forEach((o, i) => walk(o, Array.isArray(defs) ? defs[i] || defs[0] : defs, [i], ''));
  return out;
}

/** The label with the part that matches the search marked. */
function marked(text, low) {
  const at = low ? text.toLowerCase().indexOf(low) : -1;
  return at < 0 ? text : [text.slice(0, at), h('mark', {}, text.slice(at, at + low.length)), text.slice(at + low.length)];
}

const line = (e, x, low = '') => h('div', { class: 'row' }, h('span', { class: 'sec cam-key', 'data-tip': e.def?.tip || null }, marked(e.text, low)), control(e.k, e.v, e.def, e.path, x.edit(e.part), e.text));
/** The entries of one group of a tab as rows. */
export const rowsOf = (entries, tab, group, x) => entries.filter((e) => e.tab === tab && e.group === group).map((e) => line(e, x));
/** The entries of the stream at one place of the list: two streams may have the same name. */
const streamRows = (entries, i, x) => entries.filter((e) => e.part === 'streams' && e.path[1] === 'stream' && e.path[2] === i).map((e) => line(e, x));

/** What the search found over all tabs: one list, grouped by tab and group, every hit still a field. */
function found(entries, term, x) {
  const low = term.toLowerCase();
  const hits = entries.filter((e) => [e.text, e.k, shown(x.edit(e.part).get(e.path) ?? e.v, e.def)].some((t) => String(t).toLowerCase().includes(low)));
  if (!hits.length) return h('p', { class: 'hint cam-none' }, 'No setting matches');
  const groups = new Map();
  for (const e of hits.slice(0, 200)) { const where = [e.tab, e.group].filter(Boolean).join(' › '); if (!groups.has(where)) groups.set(where, []); groups.get(where).push(e); }
  return [[...groups].map(([where, list]) => [h('div', { class: 'cap' }, where), h('div', { class: 'group' }, list.map((e) => line(e, x, low)))]),
    hits.length > 200 ? h('p', { class: 'hint' }, `${hits.length - 200} more. Narrow the search.`) : null];
}

// ---------- events, as Management Client has them: the ones in use, "Add…", and a way to take one out

export const EVENT_LIST = 'hardwareDeviceEvent';
const eventAt = (i, key) => [0, EVENT_LIST, i, key];
const eventUsed = (e, i, edit) => edit.get(eventAt(i, 'eventUsed')) ?? !!e.eventUsed;
const eventName = (e, i) => e.displayName || e.name || `Event ${i + 1}`;

/** The entries of the events in use, for the search: whether each is enabled, and what else can be set of it. */
export function eventEntries(tab, part, data, defs, x) {
  const list = data?.[0]?.[EVENT_LIST];
  if (!Array.isArray(list)) return [];
  const edit = x.edit(part);
  const dk = defs?.[0]?.[EVENT_LIST] || [];
  return list.flatMap((e, i) => (!eventUsed(e, i, edit) ? [] : Object.entries(e).filter(([k, v]) => k !== 'eventUsed' && !HIDDEN.has(k) && (v === null || typeof v !== 'object') && !(dk[i] || dk[0] || {})[k]?.hidden)
    .map(([k, v]) => ({ tab, group: eventName(e, i), part, path: eventAt(i, k), k, text: label(k), v, def: k === 'enabled' ? { canSet: true, valueType: 'bool' } : (dk[i] || dk[0] || {})[k] }))));
}

/** The dialog that offers the events not in use yet. Resolves to the places of the chosen ones. */
async function pickEvents(unused) {
  const r = await pickDialog({ title: 'Add events', primary: 'Add', need: 'Tick at least one event.', placeholder: 'Search events…', empty: 'No event matches.', label: 'Events', tickAll: false,
    items: unused.map(([e, i]) => ({ id: String(i), name: eventName(e, i), icon: 'bolt', tip: eventName(e, i).length > 48 ? eventName(e, i) : null })) });
  return r ? r.map((x) => Number(x.id)) : [];
}

export function eventsTab(part, data, defs, x) {
  if (data === null || data === undefined) return h('ak-empty', { heading: 'Not available', text: 'Milestone did not give the events to the service.' });
  const list = data[0]?.[EVENT_LIST];
  if (!Array.isArray(list) || !list.length) return h('ak-empty', { heading: 'No events' });
  const edit = x.edit(part);
  const dk = defs?.[0]?.[EVENT_LIST] || [];
  const all = list.map((e, i) => [e, i]);
  const mine = all.filter(([e, i]) => eventUsed(e, i, edit)).sort((a, b) => byName(eventName(...a), eventName(...b)));
  const unused = all.filter(([e, i]) => !eventUsed(e, i, edit)).sort((a, b) => byName(eventName(...a), eventName(...b)));
  const add = edit.can && unused.length ? h('button', { class: 'pill tiny', type: 'button', onclick: async () => {
    for (const i of await pickEvents(unused)) {
      edit.set(eventAt(i, 'eventUsed'), true, !!list[i].eventUsed);
      edit.set(eventAt(i, 'enabled'), true, !!list[i].enabled); // a new event is on, as in Management Client
    }
    x.redraw();
  } }, 'Add…') : null;
  const remove = (e, i) => {
    edit.set(eventAt(i, 'eventUsed'), false, !!e.eventUsed);
    for (const k of Object.keys(e)) if (k !== 'eventUsed') edit.set(eventAt(i, k), e[k], e[k]); // what was changed of it is dropped
    if (e.enabled) edit.set(eventAt(i, 'enabled'), false, true); // an event that is out is off too, as before it was added
    x.redraw();
  };
  const row = ([e, i]) => {
    const d = dk[i] || dk[0] || {};
    const more = Object.entries(e).filter(([k, v]) => !['eventUsed', 'enabled'].includes(k) && !HIDDEN.has(k) && !d[k]?.hidden && (v === null || typeof v !== 'object'));
    // The event with whether it is enabled and the way out; what else can be set of it on rows of its own below.
    return [h('div', { class: 'row' },
      h('span', { class: 'grow cam-key wide' }, eventName(e, i), e.eventUsed ? null : h('span', { class: 'badge on cam-new' }, 'new')),
      'enabled' in e ? h('span', { class: 'cam-pair', 'data-tip': 'Enabled' }, control('enabled', e.enabled, { canSet: true, valueType: 'bool' }, eventAt(i, 'enabled'), edit, `${eventName(e, i)} enabled`)) : null,
      edit.can ? h('button', { class: 'pill tiny cam-pair', type: 'button', 'data-confirm': 'Press again', 'aria-label': `Remove ${eventName(e, i)}`, onclick: () => remove(e, i) }, 'Remove') : null),
      more.map(([k, v]) => h('div', { class: 'row cam-under' }, h('span', { class: 'sec cam-key' }, label(k)), control(k, v, d[k], eventAt(i, k), edit)))];
  };
  return [h('div', { class: 'caprow' }, h('span', { class: 'cap' }, mine.length ? 'Events in use' : 'Events'), add),
    mine.length ? h('div', { class: 'group' }, mine.map(row)) : h('ak-empty', { heading: 'No events configured' })];
}

// ---------- the right column: tabs, search, the chosen tab, the save bar

/**
 * `o.tabs` [[value, title, shown(cfg)]] (a tab with the third is there only while it answers yes), `o.store` (where the chosen tab is kept), `o.base` ("cameras/<id>"),
 * `o.own` (the name of the part that is the item itself, saved with PUT base), `o.parts` (the parts
 * that are saved with PUT base/part), `o.read()` (the configuration), `o.draw(tab, cfg, x)` (the
 * rows of a tab), `o.entries(cfg, x)` (every value, for the search), `o.changed()` (after the item
 * itself was saved), `o.linked(part, path, value, was, cfg, raw)` (after a value was set: sets what
 * follows from it with `raw.set` and answers whether anything did). `x` is { edit(part), redraw(),
 * reload(), changed(part) }. `o.clear()` is called before every drawing. A save that answers with a
 * `note` has it shown. `o.asks(changes)` answers a sentence when saving these changes ({ part, path,
 * value }) has a consequence to agree to first: it is asked before anything is sent.
 */
export function pane(o) {
  let cfg = null;
  let error = '';
  let term = '';
  let tab = kept(o.store, o.tabs[0][0]);
  const tabsNow = () => o.tabs.filter(([, , there]) => !there || (cfg && there(cfg)));
  const dirty = new Map(); // "part|path as JSON" -> { part, path, value, original }
  const flight = new Set(); // the keys a running save has sent: until it answered, nobody knows what "unchanged" is for them
  const invalid = new Map(); // the same keys, of number fields that show no number or one out of its range: nothing is saved while there is one
  let saving = null; // the save that is running
  const conf = h('div', { class: 'cam-conf' });
  const seg = h('ak-seg', { value: tab, label: 'Properties', class: 'cam-tabs' }, tabsNow().map(([v, t]) => h('option', { value: v }, t)));
  // Tabs that do not fit are scrolled: the side that has more is marked (it fades out), and the open tab is brought into view.
  const more = () => { seg.classList.toggle('more-left', seg.scrollLeft > 2); seg.classList.toggle('more-right', seg.scrollLeft + seg.clientWidth < seg.scrollWidth - 2); };
  seg.addEventListener('scroll', more, { passive: true });
  seg.addEventListener('change', () => seg.querySelector('[aria-checked="true"], [aria-selected="true"]')?.scrollIntoView({ block: 'nearest', inline: 'center' }));
  if ('ResizeObserver' in window) new ResizeObserver(more).observe(seg);
  const find = labelled(h('ak-field', { type: 'search', placeholder: 'Search settings…', class: 'cam-find' }), 'Search settings');
  const changes = h('span', { class: 'grow' });
  const saveButton = h('button', { class: 'pill primary', type: 'button' }, 'Save');
  const drop = h('button', { class: 'pill', type: 'button' }, 'Discard');
  const bar = h('div', { class: 'cam-save', hidden: true }, changes, drop, saveButton);
  const count = () => {
    bar.hidden = !dirty.size && !invalid.size;
    const text = [dirty.size === 1 ? 'One change not saved' : dirty.size ? `${dirty.size} changes not saved` : null, invalid.size === 1 ? 'one field cannot be saved as it is' : invalid.size ? `${invalid.size} fields cannot be saved as they are` : null].filter(Boolean).join(' · ');
    changes.textContent = text.replace(/^./, (ch) => ch.toUpperCase());
  };
  const edit = (part) => {
    const raw = {
      get: (path) => dirty.get(`${part}|${JSON.stringify(path)}`)?.value,
      // A value put back to what it was is no change, except while a save with this key runs: then
      // Milestone is getting the value that was sent, and the old one is a change again.
      set: (path, value, original) => { const key = `${part}|${JSON.stringify(path)}`; if (value === original && !flight.has(key)) dirty.delete(key); else dirty.set(key, { part, path, value, original }); },
    };
    return { can: !o.locked && (part === o.own || o.parts.has(part)), get: raw.get,
      // What was typed into a number field and is no number it takes stays as typed, also when the fields are built again.
      bad: (path, on, typed = '') => { const key = `${part}|${JSON.stringify(path)}`; if (on) invalid.set(key, typed); else invalid.delete(key); count(); },
      typed: (path) => invalid.get(`${part}|${JSON.stringify(path)}`),
      set: (path, value, original) => {
        const was = raw.get(path) ?? original;
        raw.set(path, value, original);
        const more = o.linked?.(part, path, value, was, cfg, raw);
        count();
        if (more) draw(); // the fields that followed show their new value
      } };
  };
  // Drawn when the configuration was read, a tab or a search was chosen, or changes were saved or
  // dropped: never by the reading of the state every 5 s, so a field somebody types in stays as it is.
  const x = { edit, redraw: () => draw(), reload: () => reload(), changed: (part) => [...dirty.values()].some((d) => d.part === part) };
  function draw() {
    if (!cfg && !error) return;
    const top = conf.closest('.scroll')?.scrollTop;
    o.clear?.(); // what a tab put outside the column goes with it
    fill(conf, error ? h('ak-banner', { kind: 'warn' }, `The configuration could not be read: ${error}`) : null,
      !cfg ? null : term ? found(o.entries(cfg, x), term, x) : o.draw(tab, cfg, x));
    if (top !== undefined) conf.closest('.scroll').scrollTop = top;
  }
  const reload = async () => {
    const before = tabsNow().length;
    try { cfg = await o.read(); error = ''; } catch (e) { error = e.message; }
    const now = tabsNow();
    if (cfg && !now.some(([v]) => v === tab)) tab = seg.value = now[0][0];
    if (now.length !== before) { seg.options = now.map(([value, label]) => ({ value, label })); seg.querySelector('[aria-checked="true"]')?.scrollIntoView({ block: 'nearest', inline: 'center' }); }
    // A field that is no longer there cannot be put right: what was typed into it wrongly is forgotten with it.
    if (!error && invalid.size) {
      let there = null;
      try { there = new Set(o.entries(cfg, x).map((e) => `${e.part}|${JSON.stringify(e.path)}`)); } catch { /* the fields are not known: nothing is forgotten */ }
      if (there?.size) for (const key of [...invalid.keys()]) if (!there.has(key)) invalid.delete(key);
      count();
    }
    if (el.isConnected) draw();
    return cfg;
  };
  seg.addEventListener('change', (e) => { if (e.target !== seg) return; tab = e.detail; keep(o.store, tab); if (term) { term = ''; find.value = ''; } draw(); });
  const search = debounce(() => { const now = find.value.trim(); if (now !== term) { term = now; draw(); } }, 250);
  find.addEventListener('input', search);
  find.addEventListener('keydown', (e) => { if (e.key === 'Escape' && find.value) { e.preventDefault(); e.stopPropagation(); find.value = ''; term = ''; draw(); } });
  const discard = () => { dirty.clear(); invalid.clear(); count(); };
  drop.addEventListener('click', () => { discard(); draw(); });

  /** Saves what was changed: per part one request in the shape of the part. Answers whether all of it went well. */
  async function saveNow() {
    if (invalid.size) { toast(`${invalid.size === 1 ? 'The marked field has' : `${invalid.size} marked fields have`} a value that cannot be saved. Put it right, or discard the changes.`, { kind: 'warn' }); return false; }
    // What is sent now. A value that is changed again while the request runs stays a change.
    const sent = [...dirty].map(([key, d]) => [key, { ...d }]);
    if (!sent.length) return true;
    const consequence = o.asks?.(sent.map(([, d]) => d));
    if (consequence && !(await confirmDialog(consequence, { title: 'Save these changes?', ok: 'Save' }))) return false;
    for (const [key] of sent) flight.add(key);
    const saved = new Set();
    const bodies = partBodies(sent.map(([, d]) => d));
    // The button turns until Milestone has answered and the page and the tree show what it has now.
    saveButton.disabled = drop.disabled = true;
    saveButton.classList.add('busy');
    let ok = true;
    let own = false;
    try {
      for (const [part, body] of Object.entries(bodies)) {
        const said = await put(part === o.own ? o.base : `${o.base}/${part}`, body);
        if (said?.note) toast(said.note, { kind: 'warn' });
        own = own || part === o.own;
        // Switched on: shown as starting until the recording server runs it, not as the "disabled" of a moment ago.
        if (part === o.own && typeof body.enabled === 'boolean') o.switched?.(body.enabled);
        // Saved is what was sent. A field that shows another value now (also the one from before
        // the save) is a change to what Milestone has since this answer.
        for (const [key, d] of sent) {
          if (d.part !== part) continue;
          saved.add(key);
          const now = dirty.get(key);
          if (now?.value === d.value) dirty.delete(key); else if (now) now.original = d.value;
        }
      }
      toast('Saved to Milestone', { kind: 'ok' });
    } catch (e) { ok = false; toast(e.message, { kind: 'bad' }); }
    if (own) {
      // The name or whether it is on may have changed: the status and the tree follow.
      try { await post('status/refresh'); } catch { /* the next reading shows it */ }
      try { await rereadTree(); } catch { /* the next reading shows it */ }
      o.changed?.();
    }
    await reload();
    saveButton.disabled = drop.disabled = false;
    saveButton.classList.remove('busy');
    // Settled now that the fields show what Milestone has: a key that was saved is unchanged when
    // it has the value that was sent, one that was not saved (its part failed) when it was put back.
    for (const [key, d] of sent) { const now = dirty.get(key); if (now && now.value === (saved.has(key) ? d.value : now.original)) dirty.delete(key); }
    flight.clear();
    count();
    keepFocus(saveButton);
    return ok;
  }
  /** One save at a time: a second press while one runs waits for that one. */
  const save = () => { if (!saving) saving = saveNow().finally(() => { saving = null; }); return saving; };
  /** For leaving the page: also what was changed while a save ran is saved before it answers. */
  const saveAll = async () => { let ok = await save(); if (ok && (dirty.size || invalid.size)) ok = await save(); return ok && !dirty.size; };
  saveButton.addEventListener('click', save);
  const el = h('div', { class: 'cam-side' }, h('div', { class: 'cam-head' }, seg, findToggle(find, 'Search settings')), conf, bar);
  return { el, reload, save: saveAll, discard, redraw: draw, dirty: () => dirty.size > 0 || invalid.size > 0, cfg: () => cfg };
}

/**
 * The page: the pictures on the left, the properties on the right, and between them a handle that
 * drags the properties wider or narrower. The width is kept, one for cameras and hardware; a double
 * click gives the 400 px of the start back.
 */
export function split(left, right) {
  const KEY = 'oxc.device.width'; // a new key: the default became 400 px
  const handle = h('div', { class: 'cam-split', role: 'separator', 'aria-orientation': 'vertical', 'aria-label': 'Width of the properties', tabindex: '0', 'data-tip': 'Drag to resize, double-click to reset' });
  const box = h('div', { class: 'cam' }, left, handle, right);
  const set = (px, store = true) => {
    const all = box.getBoundingClientRect().width;
    if (!all) return;
    const width = Math.round(Math.min(Math.max(px, 360), Math.max(360, all * 0.7)));
    box.style.setProperty('--side', `${width}px`);
    if (store) keep(KEY, width);
  };
  divider(handle, { move: (e) => set(box.getBoundingClientRect().right - e.clientX), step: (by) => set(right.getBoundingClientRect().width - by),
    reset: () => { box.style.removeProperty('--side'); keep(KEY, null); } });
  const was = Number(kept(KEY, 0));
  if (was) requestAnimationFrame(() => set(was, false)); // once it is in the page and has a width
  return box;
}

// ---------- the page that is open, for what acts on a hardware at once from a menu (devadmin.js)

let openPage = null; // { main, side, covers(hardwareId) }
/** Says that a page with properties of this hardware or of something on it is open. */
export const pageOpened = (page) => { openPage = page; };
const openOn = (hardwareId) => (openPage?.main.isConnected && openPage.covers(hardwareId) ? openPage.side : null);
/** Whether the open page shows this hardware or one of its cameras and has changes that are not saved. */
export const unsavedOn = (hardwareId) => !!openOn(hardwareId)?.dirty();
/** Drops the changes of the open page of this hardware or of one of its cameras: after the hardware is gone. */
export const forgetChanges = (hardwareId) => openOn(hardwareId)?.discard();

// ---------- one camera

/** The longest name of a hardware or a device: Milestone cuts a longer one off without a word. The service refuses more. */
export const NAME_AT_MOST = 256;
const CAMERA_TABS = [['info', 'Info'], ['settings', 'Settings'], ['streams', 'Streams'], ['record', 'Record'], ['motion', 'Motion'], ['events', 'Events'], ['client', 'Client'], ['privacy', 'Privacy'], ['presets', 'Presets', (cfg) => cfg.camera?.ptzEnabled === true]];
// [tab, group, key, text, what to add to Milestone's definition]: the camera's own properties, as fields.
export const CAMERA_FIELDS = [
  ['Info', 'General', 'name', 'Name', { maxLength: NAME_AT_MOST }], ['Info', 'General', 'shortName', 'Short name', { maxLength: 400 }], ['Info', 'General', 'description', 'Description', { maxLength: 400 }], ['Info', 'General', 'enabled', 'Enabled'],
  ['Record', 'Recording', 'recordingEnabled', 'Recording'], ['Record', 'Recording', 'recordOnRelatedDevices', 'Record on related devices'],
  ['Record', 'Recording', 'manualRecordingTimeoutEnabled', 'Stop manual recording by itself'], ['Record', 'Recording', 'manualRecordingTimeoutMinutes', 'Stop manual recording after (minutes)', { MinValue: 1, MaxValue: 1440, whole: true }],
  ['Record', 'Pre-buffer', 'prebufferEnabled', 'Pre-buffer'], ['Record', 'Pre-buffer', 'prebufferInMemory', 'Keep it in memory (off: on disk)'], ['Record', 'Pre-buffer', 'prebufferSeconds', 'Pre-buffer seconds', { MinValue: 0, MaxValue: 3600, whole: true }],
  ['Record', 'Recording frame rate', 'recordingFramerate', 'Frame rate (fps)', { MinValue: 0, MaxValue: 120 }], ['Record', 'Recording frame rate', 'recordKeyframesOnly', 'Key frames only'],
];
const named = (...pairs) => ({ options: pairs.map(([value, displayName]) => ({ value, displayName })) });
// A stream in use is an entry of a list; which stream of the camera it is can be chosen (measured).
// "recordTo" holds the id of the track: Milestone names them Primary recording, Secondary recording
// and, for an empty text, No recording.
const STREAM_FIELDS = [['Streams', '', 'name', 'Name'], ['Streams', '', 'streamReferenceId', 'Stream of the camera'], ['Streams', '', 'liveMode', 'Live mode', named(['Always', 'Always'], ['Never', 'Never'], ['WhenNeeded', 'When needed'])],
  ['Streams', '', 'liveDefault', 'Default live stream'], ['Streams', '', 'recordTo', 'Recording'], ['Streams', '', 'defaultPlayback', 'Default playback'], ['Streams', '', 'useEdge', 'Use edge recordings']];
// Motion detection as Management Client's Motion tab has it. Milestone's Fast, Optimized and Normal
// are the detection resolutions Management Client calls 12 %, 25 % and 100 %.
const MOTION_FIELDS = [['Motion', 'Motion detection', 'enabled', 'Motion detection'], ['Motion', 'Motion detection', 'hardwareAccelerationMode', 'Hardware acceleration'],
  ['Motion', 'Sensitivity', 'manualSensitivityEnabled', 'Manual sensitivity', { tip: 'Off: Milestone finds the sensitivity itself' }],
  ['Motion', 'Sensitivity', 'manualSensitivity', 'Sensitivity', { slider: true, MinValue: 0, MaxValue: 765, tip: 'How much a pixel must change to count. Used when manual sensitivity is on.' }],
  ['Motion', 'Sensitivity', 'threshold', 'Threshold', { slider: true, MinValue: 0, MaxValue: 10000, tip: 'How much of the picture must change to count as motion' }],
  ['Motion', 'Detection', 'keyframesOnly', 'Key frames only (MPEG-4, H.264, H.265)'],
  ['Motion', 'Detection', 'processTime', 'Process image every', named(...[100, 250, 500, 750, 1000].map((ms) => [`Ms${ms}`, `${ms} ms`]))],
  ['Motion', 'Detection', 'detectionMethod', 'Detection resolution', named(['Fast', '12 % (fast)'], ['Optimized', '25 % (optimized)'], ['Normal', '100 % (normal)'])],
  ['Motion', 'Detection', 'generateMotionMetadata', 'Generate motion data for smart search'],
  ['Motion', 'Exclude regions', 'useExcludeRegions', 'Use exclude regions']];
const PRIVACY_FIELDS = [['Privacy', 'Privacy masking', 'enabled', 'Privacy masking']];
// The shortcut may be left out: Milestone keeps none as null.
export const CLIENT_FIELDS = [['Client', 'Client settings', 'shortcut', 'Shortcut (number)', { MinValue: 0, whole: true, optional: true, tip: 'Empty for none' }], ['Client', 'Client settings', 'multicastEnabled', 'Live multicast']];
const KINDS = { cameras: 'Cameras', microphones: 'Microphones', speakers: 'Speakers', metadata: 'Metadata', inputEvents: 'Inputs', outputs: 'Outputs' };

const streamTitle = (s, i) => s.displayName || s.name || `Stream ${i + 1}`;
/** The title of a stream for the search: two of the same name are told apart by their place. */
const streamGroup = (list, i) => { const t = streamTitle(list[i], i); return list.some((s, j) => j !== i && streamTitle(s, j) === t) ? `${t} · ${i + 1}` : t; };

function cameraEntries(cfg, x) {
  const d = cfg.definitions || {};
  const list = cfg.streams?.[0]?.stream || [];
  // A stream of the camera is offered where it is not in use by another entry.
  const free = (def, s) => ({ ...def, options: (def?.options || []).filter((o) => sameId(o.value, s.streamReferenceId) || !list.some((other) => sameId(other.streamReferenceId, o.value))) });
  const streams = list.flatMap((s, i) => chosen(STREAM_FIELDS, 'streams', s, d.streams?.[0]?.stream?.[i] || d.streams?.[0]?.stream?.[0], [0, 'stream', i])
    .map((e) => ({ ...e, group: streamGroup(list, i), def: e.k === 'streamReferenceId' ? free(e.def, s) : e.def })));
  return [...chosen(CAMERA_FIELDS, 'camera', cfg.camera, d.camera), ...walked('Settings', 'settings', cfg.settings, d.settings, LEFT.camera), ...streams,
    ...chosen(MOTION_FIELDS, 'motionDetections', cfg.motionDetections?.[0], d.motionDetections?.[0]), ...eventEntries('Events', 'hardwareDeviceEvents', cfg.hardwareDeviceEvents, d.hardwareDeviceEvents, x),
    ...chosen(CLIENT_FIELDS, 'clientSettings', cfg.clientSettings?.[0], d.clientSettings?.[0]), ...chosen(PRIVACY_FIELDS, 'privacyProtections', cfg.privacyProtections?.[0], d.privacyProtections?.[0])];
}

/**
 * What follows from a value of a stream. Milestone takes one default live stream, one default
 * playback stream and one stream per recording track (measured: it refuses two), so the stream that
 * had it gives it up: the default goes off, the track is swapped.
 */
function streamLinks(part, path, value, was, cfg, raw) {
  if (part !== 'streams' || path[1] !== 'stream') return false;
  const [, , at, k] = path;
  const one = k === 'liveDefault' || k === 'defaultPlayback' ? value === true : k === 'recordTo' && !!value;
  if (!one) return false;
  let moved = false;
  (cfg?.streams?.[0]?.stream || []).forEach((s, j) => {
    const p = [0, 'stream', j, k];
    if (j === at || (raw.get(p) ?? s[k]) !== value) return;
    raw.set(p, k === 'recordTo' ? (was === value ? '' : was) : false, s[k]);
    moved = true;
  });
  return moved;
}

// ---------- picture areas: where motion is not detected, and the privacy masks

const PENS = [[1, 'Fine'], [2, 'Medium'], [4, 'Broad']];
const penPicker = (mem, p) => {
  const seg = h('ak-seg', { value: String(mem.pen), label: 'Pen', class: 'area-pen' }, PENS.map(([v, t]) => h('option', { value: String(v) }, t)));
  seg.addEventListener('change', (e) => { if (e.target !== seg) return; mem.pen = Number(e.detail) || 1; p.pen(mem.pen); });
  return seg;
};
const gridPicker = (n, to, can = true) => {
  if (!can) return h('div', { class: 'row' }, h('span', { class: 'sec cam-key' }, 'Grid size'), h('span', { class: 'grow cam-value' }, `${n} × ${n}`));
  const el = h('ak-select', { value: String(n), 'aria-label': 'Grid size', class: 'cam-in' }, GRIDS.map((g) => h('option', { value: String(g) }, `${g} × ${g}`)));
  el.addEventListener('change', (e) => { if (e.target === el) to(Number(e.detail ?? el.value)); });
  return h('div', { class: 'row' }, h('span', { class: 'sec cam-key' }, 'Grid size'), h('span', { class: 'grow cam-ctl' }, el));
};
const EXCLUDED = 'rgba(64,156,255,.55)';
const dot = (color) => h('i', { class: 'area-dot', style: `background:${color}` });
/**
 * The exclude regions of motion detection: the grid on the live picture, painted with the mouse. Gives
 * { rows, canvas, bar }: the rows for the tab, the picture and what goes under it (as privacyAreas does).
 * The grid size and the cells are saved together (Milestone wants one character per cell); the
 * cells are one change.
 */
function motionAreas(m, x, mem, source) {
  const edit = x.edit('motionDetections');
  const GRID = [0, 'gridSize'], CELLS = [0, 'excludeRegions'];
  let n = gridOf(edit.get(GRID) ?? m.gridSize);
  const tell = (cells) => { edit.set(GRID, gridName(n), m.gridSize); edit.set(CELLS, regionsText(cells), m.excludeRegions); };
  const p = painter({ size: n, cells: regionsParse(edit.get(CELLS) ?? m.excludeRegions, n), colors: { 1: EXCLUDED }, pen: mem.pen, can: edit.can, source, change: tell });
  const regrid = (to) => { if (to === n) return; const next = resample(p.cells(), n, to); n = to; p.set(next, n); tell(next); };
  return { rows: [gridPicker(n, regrid, edit.can)], canvas: p.el, bar: [h('span', { class: 'grow' }), edit.can ? [penPicker(mem, p), h('button', { class: 'pill tiny', type: 'button', onclick: () => p.all(0) }, 'Clear')] : null] };
}

const MASKS = [[1, 'Permanent mask', 'rgba(168,85,247,.62)'], [2, 'Liftable mask', 'rgba(52,199,89,.55)']];
const blurName = (v) => (v >= SOLID ? 'Solid' : `${v <= 3 ? 'Light' : v <= 6 ? 'Medium' : 'Heavy'} · ${v}`);

/** The privacy masks: two brushes on the live picture, each with its blurring. The whole mask is one change. */
function privacyAreas(pp, x, mem, source) {
  const edit = x.edit('privacyProtections');
  const PATH = [0, 'privacyMaskXml'];
  const saved = pp.privacyMaskXml ?? '';
  const was = twoMasks(saved, mem);
  const base = masksXml(was.size, was.cells, was.blur, was.motion);
  const now = twoMasks(edit.get(PATH) ?? saved, mem);
  let n = now.size;
  const tell = (cells = p.cells()) => { const xml = masksXml(n, cells, now.blur, now.motion); edit.set(PATH, xml === base ? saved : xml, saved); };
  const p = painter({ size: n, cells: now.cells, colors: Object.fromEntries(MASKS.map(([v, , color]) => [v, color])), brush: mem.brush, pen: mem.pen, can: edit.can, source, change: tell });
  const regrid = (to) => { if (to === n) return; const next = resample(p.cells(), n, to); mem.size = n = to; p.set(next, n); tell(next); };
  const which = h('ak-seg', { value: String(mem.brush), label: 'Paint with' }, MASKS.map(([v, text]) => h('option', { value: String(v) }, text)));
  which.addEventListener('change', (e) => { if (e.target !== which) return; mem.brush = Number(e.detail) || 1; p.brush(mem.brush); });
  const blurring = ([v, text, color]) => {
    const name = h('span', { class: 'area-level' }, blurName(now.blur[v]));
    const el = labelled(h('ak-slider', { value: String(now.blur[v]), min: '1', max: String(SOLID), 'no-value': true, class: 'cam-slide', disabled: !edit.can }), `${text}: blurring`);
    el.addEventListener('input', (e) => { name.textContent = blurName(Number(e.target.value)); });
    el.addEventListener('change', (e) => { if (e.target !== el) return; mem.blur[v] = now.blur[v] = Number(e.detail ?? el.value); name.textContent = blurName(now.blur[v]); tell(); });
    return h('div', { class: 'row' }, h('span', { class: 'sec cam-key' }, dot(color), `${text}: blurring`), h('span', { class: 'grow cam-ctl' }, name, el));
  };
  // Said before the first change: what Milestone has in more kinds than the two here is not kept apart.
  const note = was.simplified && edit.can ? h('ak-banner', { kind: 'warn' }, 'Milestone has this mask in more kinds than the two here. It stays as it is until you change it; a change saves it as one permanent and one liftable mask, each with one blurring.') : null;
  return { note, rows: [gridPicker(n, regrid, edit.can), MASKS.map(blurring)], canvas: p.el, bar: [edit.can ? which : null, h('span', { class: 'grow' }), edit.can ? [penPicker(mem, p), h('button', { class: 'pill tiny', type: 'button', onclick: () => p.all(0) }, 'Clear')] : null] };
}

// ---------- the Client tab: the devices that belong to the camera in the clients

const RELATED = [['microphones', 'Related microphones', 'microphone'], ['speakers', 'Related speakers', 'speaker'], ['metadata', 'Related metadata', 'metadata device']];

/** The related devices by name, with a way out and a list to add from. The whole list is one change (Milestone replaces it, measured). */
function relatedDevices(cs, cfg, x, def) {
  const edit = x.edit('clientSettings');
  const PATH = [0, 'related'];
  const saved = cs.related || [];
  const list = edit.get(PATH) ?? saved;
  const can = edit.can && !!def?.canSet;
  const key = (r) => `${r.type}|${String(r.id).toLowerCase()}`;
  const put = (next) => { const same = next.length === saved.length && next.every((r) => saved.some((s) => key(s) === key(r))); edit.set(PATH, same ? saved : next, saved); x.redraw(); };
  return RELATED.map(([kind, title, word]) => {
    const all = cfg.related?.[kind] || [];
    const mine = list.filter((r) => r.type === kind);
    const rest = all.filter((dev) => !mine.some((r) => sameId(r.id, dev.id))).sort((a, b) => Number(b.hardware === cfg.hardware?.id) - Number(a.hardware === cfg.hardware?.id) || byNameOf(a, b));
    const add = can && rest.length ? h('ak-select', { placeholder: 'Add…', 'aria-label': `Add a ${word}`, class: 'cam-in rel-add' }, rest.map((dev) => h('option', { value: dev.id }, dev.name || dev.id))) : null;
    add?.addEventListener('change', (e) => { const id = String(e.detail ?? add.value); if (e.target === add && id) put([...list, { type: kind, id }]); });
    const rows = mine.map((r) => {
      const dev = all.find((one) => sameId(one.id, r.id));
      return h('div', { class: 'row' }, h('span', { class: 'grow cam-key wide' }, dev?.name || `Unknown ${word} ${r.id}`, saved.some((s) => key(s) === key(r)) ? null : h('span', { class: 'badge on cam-new' }, 'new')),
        dev && dev.enabled === false ? h('span', { class: 'badge cam-pair' }, 'Disabled') : null,
        can ? h('button', { class: 'pill tiny cam-pair', type: 'button', 'aria-label': `Remove ${dev?.name || word}`, onclick: () => put(list.filter((one) => key(one) !== key(r))) }, 'Remove') : null);
    });
    return [h('div', { class: 'caprow' }, h('span', { class: 'cap' }, title), add), h('div', { class: 'group' }, rows.length ? rows : h('div', { class: 'row' }, h('span', { class: 'grow cam-value rel-none' }, 'None')))];
  });
}

/**
 * The storage the camera records to, among the ones of its recording server. Milestone changes it with
 * a task that is told whether to move what was recorded so far; both are one change, saved as "storage".
 */
function storagePicker(cfg, x, mem) {
  const edit = x.edit('storage');
  const PATH = [0, 'to'];
  const now = cfg.storage?.id || '';
  const list = [...(cfg.storages || [])].sort(byNameOf);
  if (!edit.can || !now || !list.some((s) => sameId(s.id, now))) return fact('Storage', cfg.storage?.name || '');
  const to = edit.get(PATH);
  const set = (storage, moveData) => { mem.move = moveData; edit.set(PATH, sameId(storage, now) ? undefined : { storage, moveData }, undefined); x.redraw(); };
  const pick = h('ak-select', { value: to?.storage || list.find((s) => sameId(s.id, now)).id, 'aria-label': 'Storage', class: 'cam-in' }, list.map((s) => h('option', { value: s.id }, s.name || s.id)));
  pick.addEventListener('change', (e) => { if (e.target === pick) set(String(e.detail ?? pick.value), mem.move); });
  const move = h('ak-switch', { checked: mem.move, 'aria-label': 'Move the recordings made so far' });
  move.addEventListener('change', () => set(to.storage, !!move.checked));
  const line = (text, el) => h('div', { class: 'row' }, h('span', { class: 'sec cam-key' }, text), h('span', { class: 'grow cam-ctl' }, el));
  return [line('Storage', pick), to ? line('Move the recordings made so far', move) : null];
}

/** The dialog that offers the streams of the camera that are not in use. Answers whether one was added. */
async function addStream(id, free, shown) {
  const pick = h('ak-select', { value: String(free[0].value), label: 'Stream of the camera' }, free.map((o) => h('option', { value: String(o.value) }, o.displayName || String(o.value))));
  const how = await formDialog({ title: 'Add stream', body: [pick, h('p', { class: 'ak-ask' }, 'The stream is added to Milestone at once. It starts as a live stream that is not recorded.')],
    // The dialog stays until the stream is in the list of the page.
    primary: { label: 'Add', run: async () => { await post(`cameras/${encodeURIComponent(id)}/streams/add`, { streamReferenceId: pick.value }); await shown(); } } });
  return how === 'saved';
}

export function cameraPage(main, { chrome, param }) {
  const id = param;
  // Recordings, the timeline, snapshots and PTZ of this camera are in the Viewing mode.
  const toViewing = [h('button', { class: 'pill', type: 'button', onclick: () => openViewing(`cam/${id}`) }, 'Open in Viewing mode')];
  chrome({ title: 'Camera', icon: 'cctv', actions: toViewing });
  let view = null;
  let named = '';
  let row = null;
  // On Motion and Privacy the picture that is painted on takes the place of the live picture. The
  // live view stays in the page behind it and goes on: it is where the painter takes its picture from.
  const holder = h('div', { class: 'cam-live' });
  const easel = h('div', { class: 'cam-easel', hidden: true });
  const stage = h('div', { class: 'cam-view' }, holder, easel);
  const figuresLine = h('div', { class: 'live-facts cam-line' });
  const toolsLine = h('div', { class: 'live-facts cam-line area-bar', hidden: true });
  const failed = h('ak-banner', { kind: 'bad', class: 'status-box', hidden: true });
  const paintOn = (a) => { fill(easel, a.canvas); fill(toolsLine, a.bar); easel.hidden = toolsLine.hidden = false; figuresLine.hidden = true; stage.classList.add('painting'); return a; };
  const paintOff = () => { if (easel.hidden) return; fill(easel); fill(toolsLine); easel.hidden = toolsLine.hidden = true; figuresLine.hidden = false; stage.classList.remove('painting'); };
  // What the tabs keep while the page is open: the pen, the brush, the grid and blurring of a mask nothing is painted with yet, and whether recordings move with a new storage.
  const mem = { pen: 1, brush: 1, size: 8, blur: { 1: SOLID, 2: 3 }, move: true };
  const picture = () => view?.el.querySelector('canvas.live-pic') || null;

  /** Adds or removes a stream at once (a task of Milestone, not a value): only with no stream changes waiting, since the places in the list move. */
  async function streamTask(x, job, said) {
    if (x.changed('streams')) { toast('Save or discard the changes to the streams first.', { kind: 'warn' }); return; }
    // The job is a dialog whose button does it and reads the page again (`shown`) before it closes.
    try { if (await job(() => x.reload())) toast(said, { kind: 'ok' }); } catch (e) { toast(e.message, { kind: 'bad' }); }
  }

  function draw(tab, cfg, x) {
    const c = cfg.camera || {};
    const hw = cfg.hardware || null;
    const st = cfg.storage || null;
    const d = cfg.definitions || {};
    const entries = cameraEntries(cfg, x);
    const recorderId = hw?.relations?.parent?.type === 'recordingServers' ? hw.relations.parent.id : row?.recorderId || '';
    const recorderName = lastStatus()?.recorders?.find((r) => r.id === recorderId)?.name || row?.recorderName || '';
    if (tab === 'info') {
      return [section('General', rowsOf(entries, 'Info', 'General', x)),
        section('Hardware',
          hw?.id && recorderId ? jump('Hardware', hw.name, `status/recorder:${recorderId}/hw:${hw.id}`) : fact('Hardware', hw?.name || row?.hardwareName),
          fact('Model', hw?.model), fact('Address', hw?.address || row?.address), fact('Enabled', hw ? yes(hw.enabled) : ''),
          recorderId ? jump('Recording server', recorderName, `status/recorder:${recorderId}`) : null),
        section('Identity', fact('Id', c.id || id, 'mono'))];
    }
    if (tab === 'record') {
      return [section('Recording', rowsOf(entries, 'Record', 'Recording', x)), section('Pre-buffer', rowsOf(entries, 'Record', 'Pre-buffer', x)), section('Recording frame rate', rowsOf(entries, 'Record', 'Recording frame rate', x)),
        section('Storage', storagePicker(cfg, x, mem), fact('Path', st ? st.diskPath : ''), fact('Used by this camera', row?.usedBytes ? bytes(row.usedBytes) : ''),
          fact('Keeps', st && st.retainMinutes ? keeps(st.retainMinutes) : ''), fact('Largest size', st && st.maxSize ? bytes(st.maxSize * 1048576) : ''),
          fact('Edge storage', yes(c.edgeStorageEnabled)), fact('Failover', DURING.find(([v]) => v === c.failoverSetting)?.[1] || plain(c.failoverSetting)))];
    }
    if (tab === 'streams') {
      const list = cfg.streams?.[0]?.stream;
      if (!Array.isArray(list)) return h('ak-empty', { heading: 'Not available', text: 'Milestone did not give the streams to the service.' });
      const offered = d.streams?.[0]?.stream?.[0]?.streamReferenceId?.options || [];
      const free = offered.filter((o) => !list.some((s) => sameId(s.streamReferenceId, o.value)));
      const can = x.edit('streams').can;
      // Milestone refuses to remove the last stream; one that is a default or recorded is not removed here, see streamTask.
      const remove = (s, i) => (can && list.length > 1 ? h('button', { class: 'pill tiny', type: 'button', 'aria-label': `Remove ${streamTitle(s, i)}`, onclick: () => streamTask(x, (shown) => confirmDialog(`The stream is removed from ${c.name ? `“${c.name}”` : 'the camera'} in Milestone at once, with what was set for it. This cannot be undone.`, { title: `Remove “${streamTitle(s, i)}”?`, ok: 'Remove stream', danger: true,
        run: async () => { await post(`cameras/${encodeURIComponent(id)}/streams/remove`, { streamReferenceId: s.streamReferenceId }); await shown(); } }), `Removed stream “${streamTitle(s, i)}”`) }, 'Remove…') : null);
      return [list.map((s, i) => [h('div', { class: 'caprow' }, h('span', { class: 'cap' }, streamTitle(s, i)), remove(s, i)), h('div', { class: 'group' }, streamRows(entries, i, x))]),
        can && free.length ? h('div', { class: 'bar end' }, h('button', { class: 'pill tiny', type: 'button', onclick: () => streamTask(x, (shown) => addStream(id, free, shown), 'Added the stream') }, 'Add stream…')) : null];
    }
    if (tab === 'events') return eventsTab('hardwareDeviceEvents', cfg.hardwareDeviceEvents, d.hardwareDeviceEvents, x);
    if (tab === 'client') {
      const cs = cfg.clientSettings?.[0];
      if (!cs) return h('ak-empty', { heading: 'Not available', text: 'Milestone did not give the client settings to the service.' });
      return [section('Client settings', rowsOf(entries, 'Client', 'Client settings', x)), relatedDevices(cs, cfg, x, d.clientSettings?.[0]?.related)];
    }
    if (tab === 'presets') return (mem.presets ||= presetsPane({ id, name: c.name || '' }));
    if (tab === 'settings') return sheet(cfg.settings, d.settings, x.edit('settings'), undefined, LEFT.camera);
    if (tab === 'motion') {
      const m = cfg.motionDetections?.[0];
      if (!m) return h('ak-empty', { heading: 'Not available', text: 'Milestone did not give the motion detection to the service.' });
      const areas = typeof m.excludeRegions === 'string' ? paintOn(motionAreas(m, x, mem, picture)) : null;
      return [['Motion detection', 'Sensitivity', 'Detection'].map((g) => section(g, rowsOf(entries, 'Motion', g, x))),
        h('div', { class: 'cap' }, 'Exclude regions'), h('div', { class: 'group' }, rowsOf(entries, 'Motion', 'Exclude regions', x), areas?.rows)];
    }
    const pp = cfg.privacyProtections?.[0];
    if (!pp) return h('ak-empty', { heading: 'Not available', text: 'Milestone did not give the privacy masking to the service.' });
    const masks = paintOn(privacyAreas(pp, x, mem, picture));
    return [masks.note, h('div', { class: 'cap' }, 'Privacy masking'), h('div', { class: 'group' }, rowsOf(entries, 'Privacy', 'Privacy masking', x), masks.rows)];
  }

  const side = pane({ tabs: CAMERA_TABS, store: 'oxc.camera.tab', base: `cameras/${encodeURIComponent(id)}`, own: 'camera', parts: new Set(['settings', 'streams', 'clientSettings', 'hardwareDeviceEvents', 'motionDetections', 'privacyProtections', 'storage']),
    locked: !allowed('cameras'), read: () => get(`cameras/${encodeURIComponent(id)}`), draw, entries: cameraEntries, linked: streamLinks, clear: paintOff, changed: () => loop?.now(),
    switched: (on) => (on ? starting([{ id, name: named, hardware: side.cfg()?.hardware?.id || '' }]) : notStarting([id])) });

  const show = (r) => {
    row = r;
    if (r.name !== named) { named = r.name; chrome({ title: r.name, icon: 'cctv', actions: toViewing }); }
    if (!view) {
      view = liveView({ cameraId: id, name: r.name, size: 'full', state: r, open: false });
      fill(holder, view.el);
      view.start();
    } else view.setState(r);
    // One line under the picture, as the enlarged view has it.
    fill(figuresLine, stateWord(r), h('span', { class: 'live-fig' }, r.state === 'online' ? figures(r) || 'No figures yet' : r.reason || ''));
  };
  openPage = { main, side, covers: (hid) => sameId(side.cfg()?.hardware?.id ?? '', hid) || (hardwareById(hid)?.cameraIds || []).includes(id) };
  fill(main, failed, split(h('div', { class: 'cam-stage' }, stage, figuresLine, toolsLine), side.el));
  fill(holder, h('ak-empty', { kind: 'loading', heading: 'Reading the camera' }));
  side.reload();
  const loop = poll(main, async () => {
    try {
      const r = await get(`status/devices/${encodeURIComponent(id)}`);
      if (!main.isConnected) return EVERY;
      tell(failed, '');
      show(r);
    } catch (e) {
      if (!view) fill(holder, h('ak-empty', { kind: 'error', heading: 'No camera', text: e.message }));
      else tell(failed, e.message);
      return e.status === 404 ? 2000 : EVERY; // right after the start the service may not know it yet
    }
    return EVERY;
  });
  return { update: () => true, dirty: side.dirty, save: side.save, stop: () => { loop.stop(); view?.destroy(); } };
}

// ---------- one hardware: its cameras as small live pictures, and its properties

const HARDWARE_TABS = [['info', 'Info'], ['settings', 'Settings'], ['ptz', 'PTZ'], ['events', 'Events'], ['devices', 'Devices']];
const HARDWARE_FIELDS = [['Info', 'General', 'name', 'Name', { maxLength: NAME_AT_MOST }], ['Info', 'General', 'description', 'Description', { maxLength: 400 }], ['Info', 'General', 'enabled', 'Enabled'],
  ['Info', 'Network', 'address', 'Address', { tip: 'http://… or https://…, with the port when it is not the usual one' }], ['Info', 'Network', 'userName', 'User name']];

const hardwareEntries = (cfg, x) => {
  const d = cfg.definitions || {};
  return [...chosen(HARDWARE_FIELDS, 'hardware', cfg.hardware, d.hardware), ...walked('Settings', 'hardwareDriverSettings', cfg.hardwareDriverSettings, d.hardwareDriverSettings, LEFT.hardware),
    ...walked('PTZ', 'hardwarePtzSettings', cfg.hardwarePtzSettings, d.hardwarePtzSettings, LEFT.hardware), ...eventEntries('Events', 'hardwareDeviceEvents', cfg.hardwareDeviceEvents, d.hardwareDeviceEvents, x)];
};

/** The dialog below for the menu of a hardware: says so when it was changed. */
export async function changeHardwarePassword(id, name) {
  if (await changePassword(id, name)) toast(`Changed the password of “${name}”`, { kind: 'ok' });
}

/**
 * The dialog for a new password of a hardware. It acts at once: by itself only what Milestone logs in
 * with is changed, on request the password on the device too. Answers whether it was changed.
 * The fields are emptied when it closes (formDialog).
 */
async function changePassword(id, name) {
  const pass = h('ak-field', { type: 'password', label: 'New password', autocomplete: 'new-password' });
  const again = h('ak-field', { type: 'password', label: 'Repeat password', autocomplete: 'new-password' });
  const where = h('ak-radio', { value: 'milestone', label: 'Change it' }, h('option', { value: 'milestone' }, 'Only in Milestone (the device already has this password)'), h('option', { value: 'device' }, 'Also set it on the device'));
  const warn = h('ak-banner', { kind: 'warn', hidden: true }, 'This changes the password on the camera itself. All other systems that use the old one lose access.');
  where.addEventListener('change', (e) => { if (e.target === where) warn.hidden = where.value !== 'device'; });
  const how = await formDialog({ title: `Password of ${name || 'the hardware'}`, body: [pass, again, where, warn],
    primary: { label: 'Change password', async run() {
      if (!pass.value) throw new Error('Type the new password.');
      if (pass.value !== again.value) throw new Error('The two passwords are not the same.');
      await put(`hardware/${encodeURIComponent(id)}/password`, { password: pass.value, onDevice: where.value === 'device' });
    } } });
  return how === 'saved';
}

export function hardwarePage(main, { chrome, param }) {
  const id = param;
  chrome({ title: 'Hardware', icon: 'chip' });
  let named = '';
  const tiles = new Map(); // camera id: its live view
  const grid = h('div', { class: 'live-grid hw-grid' });
  const stage = h('div', { class: 'cam-view' });
  const summary = h('div', { class: 'live-facts cam-line' });
  const failed = h('ak-banner', { kind: 'bad', class: 'status-box', hidden: true });
  let rows = null; // its cameras as the status has them

  function draw(tab, cfg, x) {
    const hw = cfg.hardware || {};
    const d = cfg.definitions || {};
    const entries = hardwareEntries(cfg, x);
    const general = cfg.hardwareDriverSettings?.[0]?.hardwareDriverSettings || {};
    const driver = cfg.driver || null;
    if (tab === 'info') {
      const web = /^https?:\/\//i.test(hw.address || '') ? h('a', { class: 'row', href: hw.address, target: '_blank', rel: 'noopener noreferrer' }, h('span', { class: 'sec cam-key' }, 'Web page of the device'), h('span', { class: 'grow cam-value' }, 'Open in browser'), arrow()) : null;
      return [section('General', rowsOf(entries, 'Info', 'General', x), fact('Model', hw.model), fact('MAC address', plain(general.macAddress)), fact('Firmware version', plain(general.firmwareVersion)),
        fact('Driver', driver ? [driver.name, driver.driverVersion].filter(Boolean).join(' · ') : '')),
        section('Network', rowsOf(entries, 'Info', 'Network', x),
          allowed('hardware') ? h('div', { class: 'row' }, h('span', { class: 'sec cam-key' }, 'Password'), h('span', { class: 'grow cam-ctl' }, h('button', { class: 'pill tiny', type: 'button', onclick: async () => { if (await changePassword(id, hw.name)) { toast(`Changed the password of “${hw.name}”`, { kind: 'ok' }); x.reload(); } } }, 'Change password…'))) : null,
          web, fact('Password last changed', day(hw.passwordLastModified)), fact('Changed', day(hw.lastModified))),
        section('Belongs to', cfg.recorder?.id ? jump('Recording server', cfg.recorder.name || lastStatus()?.recorders?.find((r) => r.id === cfg.recorder.id)?.name || '', `status/recorder:${cfg.recorder.id}`) : null, fact('Id', hw.id || id, 'mono'))];
    }
    if (tab === 'settings') return sheet(cfg.hardwareDriverSettings, d.hardwareDriverSettings, x.edit('hardwareDriverSettings'), 'No settings', LEFT.hardware);
    if (tab === 'ptz') return sheet(cfg.hardwarePtzSettings, d.hardwarePtzSettings, x.edit('hardwarePtzSettings'), 'No PTZ on this hardware', LEFT.hardware);
    if (tab === 'events') return eventsTab('hardwareDeviceEvents', cfg.hardwareDeviceEvents, d.hardwareDeviceEvents, x);
    const devices = cfg.devices || {};
    const state = new Map((rows || []).map((r) => [r.id, r]));
    const groups = Object.entries(KINDS).map(([kind, title]) => {
      const list = [...(devices[kind] || [])].sort((a, b) => (a.channel ?? 0) - (b.channel ?? 0) || byNameOf(a, b));
      if (!list.length) return null;
      return [h('div', { class: 'cap' }, title), h('div', { class: 'group' }, list.map((dev) => {
        const inner = [h('span', { class: 'grow' }, h('span', { class: 'title' }, dev.name || ''), dev.channel !== undefined && dev.channel !== null ? h('span', { class: 'sub' }, `Port ${dev.channel + 1}`) : null),
          kind === 'cameras' && state.get(dev.id) ? stateWord(state.get(dev.id)) : enabledWord(dev.enabled)];
        const page = kind === 'cameras' ? 'cam' : `dev:${kind === 'inputEvents' ? 'inputs' : kind}`;
        return cfg.recorder?.id ? h('button', { class: 'row', type: 'button', onclick: () => go(`status/recorder:${cfg.recorder.id}/hw:${id}/${page}:${dev.id}`) }, inner, arrow()) : h('div', { class: 'row' }, inner);
      }))];
    }).filter(Boolean);
    return groups.length ? groups : h('ak-empty', { heading: 'No devices' });
  }

  const side = pane({ tabs: HARDWARE_TABS, store: 'oxc.hardware.tab', base: `hardware/${encodeURIComponent(id)}`, own: 'hardware', parts: new Set(['hardwareDriverSettings', 'hardwarePtzSettings', 'hardwareDeviceEvents']),
    locked: !allowed('hardware'), read: async () => { const cfg = await get(`hardware/${encodeURIComponent(id)}`); title(cfg.hardware?.name); return cfg; }, draw, entries: hardwareEntries, changed: () => loop?.now(),
    switched: (on) => (on ? startingHardware(id) : notStarting(hardwareById(id)?.cameraIds || [])) });
  const title = (name) => { if (name && name !== named) { named = name; chrome({ title: name, icon: 'chip', actions: !allowed('hardware') ? [] : [h('button', { class: 'pill', type: 'button', 'aria-haspopup': 'menu', onclick: (e) => { const b = e.currentTarget; import('./devadmin.js').then((m) => m.hardwareMenu(id, b)); } }, 'Actions ⋯')] }); } };

  /** The tiles follow the cameras: one that stays keeps its picture and is only told its new state. */
  function showTiles(list) {
    liveTiles({ tiles, grid, rows: list, columns: list.length <= 1 ? 1 : list.length <= 4 ? 2 : list.length <= 9 ? 3 : 4, into: stage });
  }

  openPage = { main, side, covers: (hid) => sameId(hid, id) };
  fill(main, failed, split(h('div', { class: 'cam-stage' }, stage, summary), side.el));
  fill(stage, h('ak-empty', { kind: 'loading', heading: 'Reading the hardware' }));
  side.reload();
  const loop = poll(main, async () => {
    try {
      const r = await get(`status/devices?hardware=${encodeURIComponent(id)}&take=200&sort=name`);
      if (!main.isConnected) return EVERY;
      tell(failed, '');
      const first = rows === null;
      rows = [...r.rows].sort(byNameOf);
      const hw = side.cfg()?.hardware;
      if (rows.length) showTiles(rows);
      else { for (const v of tiles.values()) v.destroy(); tiles.clear(); fill(stage, h('ak-empty', { heading: 'No cameras' })); }
      fill(summary, hw ? enabledWord(hw.enabled) : null, h('span', { class: 'live-where' }, [hw?.model, hw?.address].filter(Boolean).join(' · ')));
      if (first && rows.length && !side.dirty()) side.redraw(); // the list of devices shows their state
    } catch (e) { tell(failed, e.message); }
    return EVERY;
  });
  return { update: () => true, dirty: side.dirty, save: side.save, stop: () => { loop.stop(); for (const v of tiles.values()) v.destroy(); } };
}
