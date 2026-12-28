import { call, type Open, type OpenArgs } from './bridge';
import { action, button, el, input, select, tag } from './dom';
import type { Catalog } from './model';

export type Work = (message: string, task: () => Promise<void>) => void;

export function catalog(work: Work, dirty: () => boolean, open: (value: Open, isNew: boolean) => Promise<void>) {
  const kind = select('kind');
  const template = select('template');
  const code = input('code');
  const list = el('documents-list');
  const more = button('more-documents');
  const question = el('discard');
  let data: Catalog;
  const choose = (args: OpenArgs) => {
    const run = () => {
      question.hidden = true;
      work('Открытие документа…', async () => open(await call<Open>('rdgen_open', args), !!args.type));
    };
    if (!dirty()) return run();
    question.hidden = false;
    el('discard-text').textContent = 'Открыть ' + args.document + ' и сбросить несохранённые изменения?';
    button('discard-yes').onclick = run;
    button('discard-no').onclick = () => { question.hidden = true; };
    button('discard-no').focus();
  };
  const suggest = () => {
    code.value = data.suggestions?.[kind.value] || '';
    const options = data.templates.filter(t => t.doc_type === kind.value);
    template.replaceChildren(...options.map(t => new Option(t.name, t.name)));
    if (!options.length) template.append(new Option('Базовый', ''));
    if (options.length) template.value = options[0].name;
  };
  kind.onchange = suggest;
  button('create').onclick = () => {
    if (code.reportValidity() && code.value.trim()) choose({
      document: code.value.trim(), type: kind.value, template: template.value || undefined
    });
  };
  function load(search: string, cursor = 0) {
    work('Чтение каталога…', async () => {
      const previous = data?.suggestions?.[kind.value];
      data = await call<Catalog>('rdgen_documents', { search, cursor, limit: 25 });
      if (!kind.options.length) {
        kind.replaceChildren(...data.types.map(t => new Option(t, t)));
        if (data.types.includes('ST')) kind.value = 'ST';
        suggest();
      } else if (code.value === previous) suggest();
      if (!cursor) list.replaceChildren();
      for (const doc of data.documents) {
        const file = doc.path.replace(/^docs[\\/]/, '').replace(/\.md$/i, '');
        const extension = doc.path.slice(-2);
        const row = action('', () => choose({ document: file, extension }), 'row');
        row.append(tag('strong', file === doc.doc_id && extension === 'md' ? file : doc.doc_id + ' · ' + doc.path), tag('span', doc.title || 'Без названия'),
          tag('small', [doc.type, 'Ред. ' + doc.revision, doc.department, doc.status].filter(Boolean).join(' · ')));
        row.disabled = doc.valid === false;
        list.append(row);
      }
      if (!list.childElementCount) list.append(tag('p', 'Документов по запросу нет.'));
      more.hidden = data.next_cursor == null;
      more.onclick = () => load(search, data.next_cursor);
    });
  }
  const search = input('find');
  const find = () => { question.hidden = true; load(search.value.trim()); };
  button('search').onclick = find;
  search.onkeydown = e => { if (e.key === 'Enter' && !e.isComposing) find(); };
  async function references() {
    return data ?? await call<Catalog>('rdgen_documents', { limit: 1 });
  }
  return { find, references };
}
