import { call, start, ToolError, type Open } from './bridge';
import { catalog } from './catalog';
import { discuss, resetDiscussion } from './discuss';
import { action, area, button, compare, el, input, tag } from './dom';
import { renderFields } from './fields';
import { changeKey, label, sectionLabel, text, type Section, type Value, type View, type Catalog } from './model';
import { publication } from './publication';

let current: Open;
let view: View;
let node: View['node'];
let isNew = false;
let busy = false;
let references: Catalog | undefined;
const changes = new Map<string, Value>();
const originals = new Map<string, Value>();
const seen = new Set<string>();
const folded = new Set<string>();
const index: Section[] = [];
const status = el('status');
const body = area('body');
const filter = input('filter');
const pages = { documents: 'tab-documents', viewer: 'tab-viewer', checks: 'tab-checks' };
const panels = { editing: 'outline', metadata: 'properties', review: 'suggestions' };

function error(reason: unknown) {
  status.className = 'error';
  status.textContent = reason instanceof Error ? reason.message : 'Операция не выполнена.';
  if (!(reason instanceof ToolError)) return;
  if (reason.missing.length) status.textContent += ' ' + reason.missing.map(label).join(', ');
  if (['CONFLICT', 'EXPIRED'].includes(reason.code) && current) {
    el('conflict').hidden = false;
    el('preview').hidden = true;
    button('preview-save').disabled = button('preview-release').disabled = true;
  }
}
async function work(message: string, task: () => Promise<void>, destination?: () => HTMLElement | null) {
  if (busy) return;
  const origin = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  busy = true;
  el('workspace').inert = true;
  status.className = '';
  status.textContent = message;
  try { await task(); status.textContent = ''; }
  catch (e) { error(e); }
  finally {
    busy = false;
    el('workspace').inert = false;
    // inert releases focus. The user may already have left the iframe during the RPC.
    if (document.hasFocus() && (document.activeElement === document.body || document.activeElement === origin)) {
      (destination?.() ?? origin)?.focus();
    }
  }
}

const dirty = () => isNew || changes.size > 0;
const edits = () => [...changes].map(([id, value]) => ({ id, value }));
const docs = catalog(work, dirty, open);
const publicationUI = publication(work, () => ({ session: current.session, document: view.doc_id }), edits, async () => {
  const fresh = await call<Open>('rdgen_open', { document: current.document, extension: current.extension, section: node?.number });
  await open(fresh);
  show('checks');
  await publicationUI.status();
}, () => busy);
function switchTo(group: Record<string, string>, target: string) {
  for (const [id, control] of Object.entries(group)) {
    const active = id === target;
    el(id).hidden = !active;
    const trigger = button(control);
    if (group === pages) {
      trigger.ariaSelected = String(active);
      trigger.tabIndex = active ? 0 : -1;
    } else trigger.ariaPressed = String(active);
  }
}
function show(id: keyof typeof pages) {
  switchTo(pages, id);
  status.textContent = '';
  if (id === 'documents') docs.find();
  if (id === 'checks') {
    const diff = el('diff');
    diff.replaceChildren();
    for (const [id, value] of changes) diff.append(compare(label(id), text(originals.get(id)), text(value)));
    if (!changes.size) diff.append(tag('p', isNew ? 'Новая форма.' : 'Локальных правок нет.'));
    const conflict = !el('conflict').hidden;
    button('preview-save').disabled = conflict;
    button('preview-release').disabled = conflict || dirty();
    el('release-help').textContent = dirty()
      ? 'Перед выпуском сохраните черновик и подтвердите запись на компьютере с сервером.'
      : 'Выпуск использует сохранённый файл. Проверьте комплект перед подтверждением.';
  }
}
function panel(id: keyof typeof panels) {
  switchTo(panels, id);
  if (id === 'metadata') renderFields(view, references, changes, edit);
  if (id === 'review') proposals();
}
const pageNames = Object.keys(pages) as (keyof typeof pages)[];
for (const [i, name] of pageNames.entries()) {
  const tab = button(pages[name]);
  tab.onkeydown = event => {
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    const last = pageNames.length - 1;
    const index = { ArrowLeft: i ? i - 1 : last, ArrowRight: i === last ? 0 : i + 1,
      Home: 0, End: last }[event.key];
    if (index === undefined) return;
    event.preventDefault();
    const next = button(pages[pageNames[index]]);
    next.focus();
    next.click();
  };
  tab.onclick = () => {
    show(name);
    if (name === 'checks') work('Чтение состояния…', publicationUI.status);
  };
}
for (const name of Object.keys(panels) as (keyof typeof panels)[]) {
  button(panels[name]).onclick = () => {
    if (name === 'metadata') return properties();
    panel(name);
  };
}

function properties(focus?: string) {
  work('Чтение справочников…', async () => {
    try { references ??= await docs.references(); }
    finally { panel('metadata'); }
  }, focus ? () => el('fields').querySelector<HTMLElement>(`[data-field="${CSS.escape(focus)}"]`)
    ?? el('revision').querySelector('input') : undefined);
}
function title() {
  const name = text(changes.get('meta.title') ?? view.fields['meta.title']);
  el('title').textContent = name || view.doc_id;
  el('meta').textContent = [view.doc_id, 'Ред. ' + view.revision, view.type,
    text(changes.get('meta.status') ?? view.fields['meta.status'])].filter(Boolean).join('  ·  ');
  el('dirty').textContent = changes.size ? 'Без сохранения · ' + changes.size : isNew ? 'Новая форма' : '';
  button('undo').hidden = !node || !changes.has(node.id);
}
function edit(id: string, value: Value) {
  if ((originals.get(id) ?? '') === value) changes.delete(id);
  else changes.set(id, value);
  el('preview').hidden = true;
  if (id === node?.id) {
    resetDiscussion();
    const active = el('tree').querySelector('[aria-current=true]');
    active?.classList.toggle('marked', changes.has(id));
  }
  title();
}
function selectNode(item: View['node']) {
  resetDiscussion();
  node = item;
  el('heading').textContent = item ? sectionLabel(item) : 'Выберите раздел';
  body.disabled = button('ask').disabled = !item;
  body.value = item ? text(changes.get(item.id) ?? item.body) : '';
  if (item) originals.set(item.id, item.body);
  title();
}
body.oninput = () => { if (node) edit(node.id, body.value); };
button('undo').onclick = () => { if (node) { body.value = node.body; edit(node.id, node.body); } };
button('ask').onclick = () => {
  status.textContent = '';
  try { discuss(view); } catch (e) { error(e); }
};
button('markdown').onclick = () => { show('checks'); publicationUI.preview('save', true); };

function read(session: string, section?: string, cursor = 0) {
  return call<View>('rdgen_view', { session, section, cursor, limit: 50 });
}
function tree() {
  const list = el('tree');
  const query = filter.value.trim().toLowerCase();
  const parents = new Set(index.map(item => item.parent_id));
  const hidden = new Set<string>();
  const fragment = document.createDocumentFragment();
  for (const item of index) {
    if (!query && item.parent_id && (hidden.has(item.parent_id) || folded.has(item.parent_id))) {
      hidden.add(item.id);
      continue;
    }
    if (!sectionLabel(item).toLowerCase().includes(query)) continue;
    const row = tag('div');
    if (!query && parents.has(item.id)) {
      const closed = folded.has(item.id);
      const toggle = action(closed ? '›' : '⌄', () => {
        if (closed) folded.delete(item.id); else folded.add(item.id);
        tree();
      }, 'fold');
      toggle.setAttribute('aria-expanded', String(!closed));
      toggle.setAttribute('aria-label', (closed ? 'Раскрыть ' : 'Свернуть ') + item.number);
      row.append(toggle);
    }
    const jump = action(sectionLabel(item), () => work('Чтение раздела…', async () => {
      const page = await read(current.session, item.number);
      selectNode(page.node);
      if (page.proposals) { view.proposals = page.proposals; proposals(); }
      // Selecting a section does not change the outline. Keep its focused button.
      const active = list.querySelector('[aria-current=true]');
      if (active) active.ariaCurrent = 'false';
      jump.ariaCurrent = String(node?.id === item.id);
    }));
    jump.dataset.section = item.number;
    jump.classList.toggle('child', !!item.parent_id);
    jump.classList.toggle('deep', item.number.split('.').length > 2);
    jump.classList.toggle('marked', changes.has(item.id));
    jump.ariaCurrent = String(node?.id === item.id);
    row.append(jump);
    fragment.append(row);
  }
  list.replaceChildren(fragment);
  if (!list.childElementCount) list.append(tag('p', 'Нет совпадений на загруженных страницах.'));
}
filter.oninput = tree;
function append(page: View) {
  index.push(...page.sections);
  tree();
  button('more').hidden = page.next_cursor == null;
  button('more').onclick = () => work('Чтение разделов…', async () => {
    append(await read(current.session, undefined, page.next_cursor));
  });
}

function proposals() {
  const list = el('proposals');
  list.replaceChildren();
  const offered = (view.proposals || []).filter(p => !seen.has(changeKey(p)));
  button('suggestions').textContent = offered.length ? 'Предложения · ' + offered.length : 'Предложения';
  const inline = el('suggested');
  inline.replaceChildren();
  inline.hidden = true;
  if (!offered.length) list.append(tag('p', 'Нет новых предложений.'));
  for (const change of offered) {
    const { id, value } = change;
    const before = changes.get(id) ?? originals.get(id);
    const row = compare(label(id), before === undefined ? 'Откройте раздел для сравнения' : text(before), text(value));
    const actions = tag('div', '', 'line');
    const reject = () => { seen.add(changeKey(change)); proposals(); };
    if (before === undefined && /^s\d/.test(id)) {
      actions.append(action('Сравнить', () => work('Чтение раздела…', async () => {
        const { node: item } = await read(current.session, id.slice(1));
        if (item?.id === id) originals.set(id, item.body);
        proposals();
      })));
    } else {
      actions.append(action('Принять', () => {
        edit(id, value);
        if (node?.id === id) selectNode(node);
        tree();
        reject();
      }, 'primary'));
    }
    actions.append(action('Отклонить', reject));
    row.append(actions);
    if (id === node?.id) {
      inline.hidden = false;
      inline.append(tag('h3', 'Предложенная правка'), tag('pre', text(value)),
        action('Рассмотреть', () => panel('review')));
    }
    list.append(row);
  }
}
button('refresh').onclick = () => work('Загрузка предложений…', async () => {
  view.proposals = (await read(current.session)).proposals;
  proposals();
});

function required() {
  const missing = el('missing');
  missing.hidden = view.missing.length === 0;
  missing.replaceChildren('В исходной версии не заполнены ');
  for (const id of view.missing) {
    missing.append(action(label(id), () => {
      if (id === 'body.sections') { panel('editing'); body.focus(); return; }
      properties(id);
    }));
  }
}

async function open(data: Open, draft = data.is_new ?? false) {
  let page: View;
  try { page = await read(data.session, data.section); }
  catch (reason) {
    if (!data.section || !(reason instanceof ToolError) || reason.code !== 'NOT_FOUND') throw reason;
    page = await read(data.session);
  }
  const item = page.node ?? (page.sections.length ? (await read(data.session, page.sections[0].number)).node : undefined);
  current = data;
  view = page;
  isNew = draft;
  references = undefined;
  changes.clear(); originals.clear(); seen.clear(); folded.clear();
  for (const [key, value] of Object.entries(page.fields)) originals.set(key, value);
  index.length = 0;
  filter.value = '';
  el('open').hidden = true;
  el('conflict').hidden = true;
  el('versions').replaceChildren();
  button('discard-version').hidden = true;
  el('tabs').hidden = false;
  publicationUI.reset();
  selectNode(item);
  append(page);
  required();
  proposals();
  show('viewer');
  panel('editing');
}

button('compare').onclick = () => work('Чтение версии с диска…', async () => {
  const fresh = await call<Open>('rdgen_open', { document: current.document, extension: current.extension });
  const latest = await read(fresh.session);
  const local = new Map(changes);
  if (node && !local.has(node.id)) local.set(node.id, node.body);
  const rows = el('versions');
  rows.replaceChildren(tag('p', 'Редакция ' + latest.revision + ' · ' + latest.etag.slice(0, 12)));
  for (const [id, value] of local) {
    let disk = latest.fields[id];
    if (/^s\d/.test(id)) {
      try { disk = (await read(fresh.session, id.slice(1))).node?.body || ''; }
      catch (reason) {
        if (!(reason instanceof ToolError) || reason.code !== 'NOT_FOUND') throw reason;
        disk = 'Раздел удалён';
      }
    }
    rows.append(compare(label(id), text(value), text(disk), ['В карточке', 'На диске']));
  }
  button('discard-version').hidden = false;
  button('discard-version').onclick = () => work('Открытие версии с диска…', () => open({ ...fresh, section: node?.number }));
});

start(open, error).catch(error);
