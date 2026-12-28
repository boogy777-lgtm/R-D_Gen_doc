import { App } from '@modelcontextprotocol/ext-apps/app-with-deps';

export const app = new App({ name: 'R-D Gen Doc', version: '0.1.0' }, {}, { webMcpBridge: false });
export type Open = { document: string; section?: string; session: string; etag: string };
type Result = Awaited<ReturnType<App['callServerTool']>>;

export function decode<T>(result: Result): T {
  const block = result.content?.find(item => item.type === 'text');
  let value = result.structuredContent as Record<string, unknown> | undefined;
  if (!value && block?.text) {
    try { value = JSON.parse(block.text); }
    catch { throw new Error('Хост вернул ответ без данных редактора.'); }
  }
  if (result.isError || !value || value.ok === false) {
    throw new Error(String(value?.message ?? value?.code ?? 'Нет данных от сервера'));
  }
  return value as T;
}

export async function call<T>(name: string, args: Record<string, unknown>): Promise<T> {
  if (!app.getHostCapabilities()?.serverTools) {
    throw new Error('Хост не поддерживает вызовы из карточки. Используйте rdgen_inspect в чате.');
  }
  return decode(await app.callServerTool({ name, arguments: args }, { timeout: 30_000 }));
}

export async function start(open: (value: Open) => Promise<void>, error: (e: unknown) => void) {
  const button = document.querySelector<HTMLButtonElement>('#open')!;
  const theme = (value?: string) => {
    document.documentElement.dataset.theme = value || (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light');
  };
  let input: { document: string; section?: string } | undefined;
  let received = false;
  let fallback: number | undefined;
  const retry = async () => {
    if (!input || button.disabled) return;
    button.disabled = true;
    try {
      const result = await call<Open>('rdgen_open', input);
      if (!received) {
        received = true;
        await open(result);
      }
    } catch (e) { received = false; error(e); }
    finally { button.disabled = false; }
  };
  button.onclick = retry;
  app.onhostcontextchanged = ctx => theme(ctx.theme);
  app.ontoolinput = ({ arguments: args }) => {
    if (received || typeof args?.document !== 'string') return;
    input = { document: args.document, section: typeof args.section === 'string' ? args.section : undefined };
    button.hidden = false;
    clearTimeout(fallback);
    fallback = window.setTimeout(retry, 1500);
  };
  app.ontoolresult = result => {
    if (received) return;
    clearTimeout(fallback);
    try {
      const value = decode<Open>(result);
      if (!value.session) throw new Error('Не удалось получить сеанс. Откройте документ ещё раз.');
      if (!input && value.document) input = { document: value.document, section: value.section };
      button.hidden = !input;
      received = true;
      open(value).catch(e => { received = false; error(e); });
    } catch (e) { error(e); }
  };
  app.ontoolcancelled = () => {
    clearTimeout(fallback);
    error(new Error('Открытие отменено.'));
  };
  await app.connect(undefined, { timeout: 15_000 });
  theme(app.getHostContext()?.theme);
  if (!received) document.querySelector('#status')!.textContent = 'Ожидание документа…';
}
