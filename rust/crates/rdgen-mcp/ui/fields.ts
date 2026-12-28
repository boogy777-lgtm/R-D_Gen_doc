import { el, tag } from './dom';
import { label, text, type View, type Catalog, type Revision, type Value } from './model';

const groups: Record<string,string> = {
  'meta.department': 'departments', 'meta.division_code': 'departments',
  'meta.approver_role': 'roles', 'meta.status': 'statuses', 'meta.discipline_code': 'disciplines'
};

export function renderFields(view: View, catalog: Catalog | undefined, changes: Map<string, Value>,
    edit: (id: string, value: Value) => void) {
  const fields = el('fields');
  fields.replaceChildren();
  function filterDivisions() {
    const list = document.getElementById('list-meta.division_code');
    if (!list) return;
    list.replaceChildren();
    const rows = catalog?.catalogs.departments ?? [];
    const key = text(changes.get('meta.department') ?? view.fields['meta.department']).trim().toUpperCase();
    const department = rows.find(row => !row.parent &&
      (row.code.toUpperCase() === key || row.label.toUpperCase() === key));
    if (!department) return;
    for (const row of rows) {
      if (row.parent?.toUpperCase() !== department.code.toUpperCase()) continue;
      const prefix = row.parent + '-';
      const code = row.code.startsWith(prefix) ? row.code.slice(prefix.length) : row.code;
      list.append(new Option(row.label, code));
    }
  }
  for (const spec of view.schema) {
    if (!spec.operations.includes('set')) continue;
    const id = spec.key;
    const value = changes.get(id) ?? view.fields[id];
    const field = tag('label', label(id) + (spec.required ? ' *' : ''));
    const control = id === 'body.purpose' || id === 'body.scope' ? tag('textarea') : tag('input');
    control.dataset.field = id;
    if (control instanceof HTMLInputElement && spec.kind === 'boolean') {
      control.type = 'checkbox';
      control.checked = value === true;
      control.oninput = () => edit(id, control.checked);
      field.className = 'check';
    } else {
      control.placeholder = spec.placeholder || '';
      control.maxLength = 16000;
      control.value = text(value);
      control.oninput = () => {
        edit(id, control.value);
        if (id === 'meta.department') filterDivisions();
      };
      const options = catalog?.catalogs?.[groups[id]] || [];
      if (options.length) {
        const list = tag('datalist');
        list.id = 'list-' + id;
        for (const row of options) {
          if (id === 'meta.department' && row.parent) continue;
          if (id === 'meta.division_code') continue;
          const val = id === 'meta.department' ? row.label : row.code;
          list.append(new Option(row.label, val));
        }
        control.setAttribute('list', list.id);
        fields.append(list);
      }
    }
    field.append(control);
    fields.append(field);
  }
  filterDivisions();
  const log = el('revision');
  log.replaceChildren(tag('h3', 'Лист регистрации изменений'));
  log.append(tag('p', view.last_revision ? text(view.last_revision) : 'Редакций пока нет.'));
  const revision = changes.get('revision.append') as Revision | undefined;
  const draft: Revision = { date: '', author: '', reviewer: '', description: '', ...revision };
  const names = { date: 'Дата (ДД.ММ.ГГГГ)', author: 'Автор', reviewer: 'Проверяющий', description: 'Описание изменений' };
  const row = tag('div', '', 'columns');
  for (const key of Object.keys(names) as (keyof Revision)[]) {
    const field = tag('label', names[key]);
    const control = tag('input');
    control.value = draft[key];
    control.dataset.revision = key;
    control.maxLength = 1000;
    control.oninput = () => {
      draft[key] = control.value;
      edit('revision.append', Object.values(draft).some(Boolean) ? { ...draft } : '');
    };
    field.append(control);
    row.append(field);
  }
  log.append(tag('p', 'Для новой редакции заполните все четыре поля. Номер присвоит генератор.'), row);
}
