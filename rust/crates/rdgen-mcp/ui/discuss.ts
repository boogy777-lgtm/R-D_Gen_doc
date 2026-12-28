import { app } from './bridge';
import { area, el, button } from './dom';
import type { View } from './model';

// Capture a selection at the user's request. Editing or changing section invalidates the packet.
export function resetDiscussion() {
  el('discussion').hidden = true;
  area('packet').value = '';
  area('question').value = '';
  el('delivery').textContent = '';
}

export function discuss(view: View) {
  const body = area('body');
  const fragment = body.value.slice(body.selectionStart, body.selectionEnd);
  resetDiscussion();
  if (!fragment.trim() || fragment.length > 2000) {
    body.focus();
    throw new Error('Выделите в тексте раздела от 1 до 2 000 знаков.');
  }
  const caps = app.getHostCapabilities();
  const question = area('question');
  const packet = area('packet');
  const delivery = el('delivery');
  const send = button('send');
  const context = button('context');
  send.hidden = !caps?.message?.text;
  context.hidden = !caps?.updateModelContext?.text;
  const refresh = () => {
    packet.value = JSON.stringify({ document: view.doc_id, revision: view.revision,
      etag: view.etag, fragment, question: question.value.trim() }, null, 2);
    send.disabled = context.disabled = !question.value.trim();
    delivery.textContent = send.hidden ? 'Скопируйте запрос и отправьте его в чате.' : '';
  };
  question.oninput = refresh;
  refresh();
  el('discussion').hidden = false;
  question.focus();
  async function deliver(mode: 'message' | 'context') {
    const content = [{ type: 'text' as const, text: packet.value }];
    send.disabled = context.disabled = question.disabled = true;
    try {
      const result = mode === 'message'
        ? await app.sendMessage({ role: 'user', content }, { timeout: 10_000 })
        : await app.updateModelContext({ content }, { timeout: 10_000 });
      if (result && 'isError' in result && result.isError) throw new Error('rejected');
      delivery.textContent = mode === 'message' ? 'Хост принял сообщение.' :
        'Хост принял контекст для следующего сообщения. Новый запрос к модели не запущен.';
    } catch {
      delivery.textContent = 'Хост не подтвердил приём. Проверьте чат и при необходимости скопируйте запрос.';
      packet.select();
    } finally { question.disabled = false; }
  }
  send.onclick = () => deliver('message');
  context.onclick = () => deliver('context');
  button('copy').onclick = () => {
    packet.select();
    delivery.textContent = 'Нажмите Ctrl+C или выберите «Копировать».';
  };
  button('cancel-question').onclick = resetDiscussion;
}
