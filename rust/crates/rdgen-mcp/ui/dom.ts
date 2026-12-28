export function el<T extends HTMLElement = HTMLElement>(id: string) {
  return document.getElementById(id) as T;
}
export const button = (id: string) => el<HTMLButtonElement>(id);
export const input = (id: string) => el<HTMLInputElement>(id);
export const area = (id: string) => el<HTMLTextAreaElement>(id);
export const select = (id: string) => el<HTMLSelectElement>(id);

export function tag<K extends keyof HTMLElementTagNameMap>(name: K, content = '', css = '') {
  const node = document.createElement(name);
  node.className = css;
  node.textContent = content;
  return node;
}
export function action(content: string, click: () => void, css = '') {
  const node = tag('button', content, css);
  node.onclick = click;
  return node;
}
export function compare(id: string, before: string, after: string, headings = ['Было', 'Станет']) {
  const block = tag('section', '', 'comparison');
  block.append(tag('strong', id));
  const pair = tag('div', '', 'columns');
  for (const [i, value] of [before, after].entries()) {
    const cell = tag('div');
    cell.append(tag('small', headings[i]), tag('pre', value || '—'));
    pair.append(cell);
  }
  block.append(pair);
  return block;
}
