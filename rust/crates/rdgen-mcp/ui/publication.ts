import { call, ToolError } from './bridge';
import type { Work } from './catalog';
import { button, el, tag } from './dom';
import { label, type Change, type Job, type Mode, type Preview } from './model';

function paths(id: string, value: Job) {
  const box = el(id);
  box.replaceChildren();
  for (const [kind, file] of Object.entries(value.files ?? {})) {
    box.append(tag('pre', kind.toUpperCase() + '   ' + file.path));
  }
  if (value.manifest) box.append(tag('pre', 'Манифест   ' + value.manifest));
}

export function publication(work: Work, current: () => { session: string; document: string }, changes: () => Change[],
    saved: (job: Job) => Promise<void>, busy: () => boolean) {
  const progress = el('progress');
  const submit = button('submit');
  const next = button('next-part');
  let poll: number | undefined;
  let active: { mode: Mode; request_id: string; snapshot: string } | undefined;
  let deadline = 0;

  function reset() {
    clearTimeout(poll);
    active = undefined;
    el('files').replaceChildren();
    progress.textContent = 'Статус ещё не запрошен.';
    progress.className = '';
    el('preview').hidden = true;
  }
  function wait() {
    clearTimeout(poll);
    if (Date.now() > deadline) {
      progress.textContent = 'Проверка приостановлена. Нажмите «Уточнить статус».';
      return;
    }
    poll = window.setTimeout(() => {
      if (busy() || document.hidden) return wait();
      work('', status);
    }, 1800);
  }
  async function report(job: Job) {
    clearTimeout(poll);
    if (active && job.request_id && job.request_id !== active.request_id) {
      throw new Error('Получен статус другого задания. Повторите проверку.');
    }
    const names: Record<string,string> = {
      completed: 'Завершено', unknown: active ? 'Результат не подтверждён' : 'Задание не найдено',
      failed: 'Задание не выполнено', rejected: 'Запись отклонена', pending: job.phase === 'confirm' ? 'Ожидание подтверждения на компьютере с сервером' :
        job.phase === 'publish' ? 'Запись файлов' : 'Ожидание завершения',
      awaiting_confirmation: 'Ожидание подтверждения на компьютере с сервером', running: 'Выполняется',
    };
    const pending = ['pending', 'awaiting_confirmation', 'running'].includes(job.state);
    const jobId = job.request_id ?? active?.request_id;
    progress.textContent = [names[job.state] || job.state, job.message, jobId].filter(Boolean).join(' · ');
    progress.className = job.state === 'completed' ? 'ok' : pending || job.state === 'unknown' ? '' : 'error';
    paths('files', job);
    if (pending) {
      if (!active && deadline < Date.now()) deadline = Date.now() + 120000;
      wait();
      return;
    }
    if (job.state === 'unknown') { active = undefined; return; }
    const final = active;
    active = undefined;
    if (job.state === 'completed' && final?.mode === 'save' && job.request_id === final.request_id) {
      // A receipt for an earlier submission must never erase more recent typing.
      if (final.snapshot !== JSON.stringify(changes())) {
        throw new ToolError('CONFLICT', 'Во время сохранения появились новые изменения.', []);
      }
      await saved(job);
    }
  }
  async function status() {
    const job = await call<Job>('rdgen_status', { document: current().document, request_id: active?.request_id });
    await report(job);
  }
  button('status-refresh').onclick = () => {
    deadline = Date.now() + 120000;
    work('Проверка состояния…', status);
  };

  function preview(mode: Mode, showText = false) {
    work('Проверка документа без записи…', async () => {
      if (active) {
        await status();
        if (active) throw new Error('Проверьте статус предыдущего запроса перед повторной записью.');
        return;
      }
      const session = current().session;
      const snapshot = changes();
      const request = { session, changes: snapshot, mode };
      const box = el('preview');
      box.hidden = true;
      const page = await call<Preview>('rdgen_preview', request);
      if (page.state === 'completed') return report(page);
      if (page.state !== 'dry_run' || !page.request_id) throw new Error('Предпросмотр недоступен.');
      const release = mode === 'release';
      el('preview-title').textContent = release ? 'Выпуск Markdown и DOCX' : 'Черновик Markdown';
      el('validation').textContent = page.missing.length ? 'Заполните перед выпуском — ' +
        page.missing.map(label).join(', ') : 'Все обязательные поля заполнены.';
      el('validation').className = page.missing.length ? 'error' : 'ok';
      paths('targets', page);
      el<HTMLDetailsElement>('render').open = showText;
      const render = (part: Preview) => {
        el('source').textContent = part.markdown;
        el('source').scrollTop = 0;
        next.hidden = part.next_offset == null;
        next.onclick = () => work('Чтение Markdown…', async () => {
          render(await call<Preview>('rdgen_preview', { ...request, offset: part.next_offset }));
        });
      };
      render(page);
      submit.textContent = release ? 'Выпустить Markdown и DOCX' : 'Сохранить черновик';
      submit.disabled = release && !!page.missing.length;
      submit.onclick = () => work('Запрос подтверждения на компьютере с сервером…', async () => {
        if (session !== current().session || JSON.stringify(snapshot) !== JSON.stringify(changes())) {
          throw new Error('Состав правок изменился. Повторите проверку.');
        }
        box.hidden = true;
        active = { mode, request_id: page.request_id, snapshot: JSON.stringify(snapshot) };
        deadline = Date.now() + 120000;
        progress.textContent = 'Запрошено подтверждение · ' + page.request_id;
        el('files').replaceChildren();
        let result: Job;
        try {
          result = await call<Job>('rdgen_submit', { ...request, request_id: page.request_id });
        } catch (reason) {
          progress.textContent = 'Проверьте статус перед повторной записью · ' + page.request_id;
          if (reason instanceof ToolError) active = undefined;
          throw reason;
        }
        await report(result);
      });
      box.hidden = false;
    });
  }
  button('preview-save').onclick = () => preview('save');
  button('preview-release').onclick = () => preview('release');
  window.addEventListener('pagehide', () => clearTimeout(poll));
  return { preview, status, reset };
}
