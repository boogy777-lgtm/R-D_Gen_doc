export type Revision = { date: string; author: string; reviewer: string; description: string };
export type Value = string | boolean | Revision;
export type Change = { id: string; value: Value };
export type Field = { key: string; kind: string; required: boolean; operations: string[]; placeholder: string };
export type Section = { id: string; title: string; number: string; parent_id?: string | null };
export type View = {
  doc_id: string; type: string; revision: string; etag: string; template: string;
  fields: Record<string, Value>; missing: string[]; schema: Field[];
  last_revision?: Revision | null; proposals?: Change[];
  sections: Section[]; next_cursor?: number; node?: Section & { body: string };
};
export type Catalog = {
  documents: { doc_id: string; type: string; title: string; revision: string; department: string;
    status: string; path: string; valid: boolean }[];
  next_cursor?: number; types: string[]; suggestions: Record<string, string>;
  templates: { doc_type: string; name: string }[];
  catalogs: Record<string, { code: string; label: string; parent?: string | null }[]>;
};
export type Mode = 'save' | 'release';
export type Job = {
  state: string; phase?: string; request_id: string; doc_id: string; etag: string; manifest?: string;
  files?: Record<string, { path: string }>; message?: string;
};
export type Preview = Job & { missing: string[]; markdown: string; next_offset?: number };

export const sectionLabel = (s: Section) => [s.number, s.title].filter(Boolean).join('  ');
export const changeKey = (c: Change) => JSON.stringify([c.id, c.value]);
export function text(value?: Value) {
  if (typeof value === 'boolean') return value ? 'Да' : 'Нет';
  if (typeof value === 'object' && value) return [value.date, value.author, value.reviewer, value.description].join(' · ');
  return value ?? '';
}

const labels: Record<string,string> = {
  'meta.doc_id': 'Шифр', 'meta.title': 'Название', 'meta.department': 'Подразделение',
  'meta.revision': 'Редакция', 'meta.status': 'Статус', 'meta.effective_date': 'Дата утверждения',
  'meta.author': 'Автор редакции', 'meta.owner': 'Владелец', 'meta.approver': 'Утверждающий',
  'meta.approver_role': 'Должность утверждающего', 'meta.protocol': 'Протокол',
  'meta.footer_text': 'Нижний колонтитул', 'meta.division_enabled': 'Указать отдел',
  'meta.division_code': 'Отдел', 'meta.discipline_enabled': 'Указать дисциплину',
  'meta.discipline_code': 'Дисциплина', 'meta.index_enabled': 'Указать индекс',
  'meta.index_code': 'Индекс', 'meta.language_enabled': 'Указать язык', 'meta.language_code': 'Язык',
  'body.purpose': 'Цель', 'body.scope': 'Область применения', 'body.sections': 'Текст раздела',
  'body.primary_training': 'Первичное обучение', 'body.recurrent_training': 'Повторное обучение',
  'body.parent_document': 'Родительский документ', 'body.change_log': 'Лист регистрации изменений',
  'revision.append': 'Новая редакция',
};
export function label(id: string) {
  return /^s\d/.test(id) ? 'Раздел ' + id.slice(1) : labels[id] ?? id;
}
