import { call, start, type Open } from './bridge';

type Section = { id: string; title: string; number: string; parent_id?: string | null };
type View = {
  doc_id: string; revision: string; fields: Record<string, string>; missing: string[];
  sections: Section[]; next_cursor?: number; node?: Section & { body: string };
};
const el = (id: string) => document.getElementById(id)!;
const label = (section: Section) => [section.number, section.title].filter(Boolean).join('  ');
function error(reason: unknown) {
  el('status').className = 'error';
  el('status').textContent = reason instanceof Error ? reason.message : 'Операция не выполнена.';
}

async function open({ session, section }: Open) {
  const tree = el('tree');
  const more = el('more');
  let busy = false;
  async function load(number?: string, cursor?: number) {
    if (busy) return;
    busy = true;
    el('status').className = '';
    el('status').textContent = 'Чтение разделов…';
    try {
      const page = await call<View>('rdgen_view', { session, section: number, cursor, limit: 50 });
      el('meta').textContent = page.doc_id + '   ·   Редакция ' + page.revision;
      el('title').textContent = page.fields['meta.title'] || page.doc_id;
      el('missing').textContent = page.missing.length ? 'Заполните поля — ' + page.missing.join(', ') : '';
      if (cursor !== undefined) {
        for (const item of page.sections) {
          const button = document.createElement('button');
          button.textContent = label(item);
          button.dataset.section = item.number;
          if (item.parent_id) button.className = 'child';
          button.onclick = () => load(item.number);
          tree.append(button);
        }
        more.hidden = page.next_cursor == null;
        more.onclick = () => load(undefined, page.next_cursor);
      }
      if (page.node && (number || cursor === 0)) {
        el('heading').textContent = label(page.node);
        el('body').textContent = page.node.body;
        tree.querySelectorAll('button').forEach(button => {
          button.ariaCurrent = String(button.dataset.section === page.node?.number);
        });
      }
      el('status').textContent = '';
      el('open').hidden = true;
      el('viewer').hidden = false;
    } catch (e) { if (cursor === 0) throw e; error(e); }
    finally { busy = false; }
  }
  tree.replaceChildren();
  await load(section, 0);
}

start(open, error).catch(error);
