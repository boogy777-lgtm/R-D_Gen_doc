# Совместимость с MCP Apps

Совместимость хостов указана для ревизий, приведённых в таблице. Для воспроизведения см. [сценарий Desktop](https://github.com/boogy777-lgtm/R-D_Gen_doc/blob/main/.github/workflows/mcp-host.yml). Проверка в исходниках и наблюдения при запуске разделены ниже. Изолированная конфигурация не требует ключа к внешней модели.

## Что поддерживают хосты

| Поверхность | Что видит пользователь | Основание |
|---|---|---|
| OpenCode Desktop | Нативная оболочка Rune и встроенный браузер. Нужны экспериментальный флаг и установленный Browser Engine. Для Windows при первом запуске разрешите штатную загрузку движка. | [Адаптер Desktop](https://github.com/anomalyco/opencode/blob/a8fe768419b218adf18861efc1f11dd5c4de6dad/packages/desktop/apps/desktop/src/surfaces/mcp_apps/mod.rs), [обмен сообщениями](https://github.com/anomalyco/opencode/blob/a8fe768419b218adf18861efc1f11dd5c4de6dad/packages/desktop/features/mcp-apps/src/bridge.rs#L144-L206) |
| OpenCode Web | Текстовый MCP. В сборке wasm32 у этого адаптера заглушки. Объявление расширения сервером OpenCode не гарантирует показ карточки в браузере. | Тот же [адаптер](https://github.com/anomalyco/opencode/blob/a8fe768419b218adf18861efc1f11dd5c4de6dad/packages/desktop/apps/desktop/src/surfaces/mcp_apps/mod.rs#L1-L18) |
| OpenCode TUI | Текстовый результат. Рендерер HTML для этой поверхности в изученном коде не найден. | [Регистрация флага](https://github.com/anomalyco/opencode/blob/a8fe768419b218adf18861efc1f11dd5c4de6dad/packages/schema/src/config/flag.ts#L44-L45), [исходники TUI](https://github.com/anomalyco/opencode/tree/a8fe768419b218adf18861efc1f11dd5c4de6dad/packages/tui) |
| DeepSeek Harness Web | В штатном MCP-клиенте 0.4.0-rc.1 доступен текстовый режим. Подтверждён вызов через Cordis. Графический сеанс DSH не подтверждён. | [Подключение с пустыми capabilities](https://github.com/deepseek-ai/deepseek-harness/blob/a27af8b2726eccfcbdbffc1c79b5100248bb81bc/packages/mcp/mcp-client/src/connection.ts#L374-L376), [результат вызова](https://github.com/deepseek-ai/deepseek-harness/blob/a27af8b2726eccfcbdbffc1c79b5100248bb81bc/packages/mcp/mcp-client/src/tools.ts#L481-L514) |
| Терминал DSH | Текстовый MCP. Веб-плагин не рисует HTML в терминале. | [Ограничения OpenMA](https://github.com/openma-ai/dsh-mcp-apps/blob/320bfb575579e2feacf8d9274120cea6210e743f/README.md#other-clients) |

В тестовом профиле DSH ранее установленных плагинов не было. [OpenMA 0.1.1](https://github.com/openma-ai/dsh-mcp-apps/tree/320bfb575579e2feacf8d9274120cea6210e743f) предоставляет Host и Web. Его [обработчик](https://github.com/openma-ai/dsh-mcp-apps/blob/320bfb575579e2feacf8d9274120cea6210e743f/packages/web/src/client/payload.ts) ожидает `resultView.card = "mcp-app"`, ресурс и MCP-результат. Штатный клиент на проверенной ревизии не передаёт эту форму и не регистрирует соединение в `ctx.mcpApps`. Установка ещё одного рендерера эту несовместимость не исправляет. Состав профиля пользователя не менялся.

## Подключение OpenCode Desktop

Установите `rdgen-desktop.exe` и `rdgen-mcp.exe` одной версии. В комплекте пилота также есть `rdgen.exe` для командной строки. Для учебного проекта выполните в PowerShell

```powershell
C:/RDGen/rdgen-mcp.exe --demo C:/RDGen/Pilot
if ($LASTEXITCODE -ne 0) { throw 'Выберите новое имя проекта' }
C:/RDGen/rdgen-desktop.exe --workspace C:/RDGen/Pilot/Workspace
```

Команда `--demo` только создаёт учебные файлы и настройки. При первом открытии редактор подготавливает рабочую папку. Для проверки выполните `C:/RDGen/rdgen-mcp.exe --cli schema --workspace C:/RDGen/Pilot/Workspace --json`. После ответа с `"ok":true` откройте в OpenCode каталог `C:/RDGen/Pilot`. Оставьте редактор открытым до завершения работы хоста.

При коде выхода 6 проверьте сообщение клиента. `APP_NOT_RUNNING` означает, что клиенту недоступен редактор указанной папки. Проверьте путь, версию и учётную запись. При `APP_DISCONNECTED` соединение прервалось. Восстановите его, откройте документ заново и проверьте статус последнего задания через `rdgen_status` до повторной записи.

В учебном проекте `opencode.json` уже создан. Для существующего профиля добавьте параметры подключения в его конфигурацию. Клиенту и редактору укажите один и тот же абсолютный путь к рабочей папке. В примере файл `ST-001.md` лежит в `C:/RDGen/Pilot/Workspace/docs`.

```json
{
  "experimental": { "mcp_apps": true },
  "mcp": { "servers": {
    "demo": {
      "type": "local",
      "command": ["C:/RDGen/rdgen-mcp.exe", "--workspace", "C:/RDGen/Pilot/Workspace"],
      "protocol": "legacy",
      "codemode": false
    }
  } }
}
```

Перезапустите OpenCode и проверьте состояние соединения командой `opencode mcp list`. Попросите вызвать `demo_rdgen_open` для ST-001, раздел 4.1. Согласуйте чтение документа при запросе хоста. Для перехода к обычному MCP установите `experimental.mcp_apps` в `false`. Переменная окружения `OPENCODE_FLAGS` имеет приоритет. Для отключения сервера удалите только запись `mcp.servers.demo` и перезапустите хост. Сохраните исходные настройки остальных серверов.

Параметр `protocol: legacy` [выбирает](https://github.com/anomalyco/opencode/blob/a8fe768419b218adf18861efc1f11dd5c4de6dad/packages/schema/src/mcp.ts#L19-L42) соединение через initialize. Испытана ревизия 2025-11-25. Для этого сервера отключено обёртывание инструментов в Code Mode, что оставляет прямой вызов и отдельную карточку. Настройки существующего Code Mode не меняются.

## Где проходит контекст

- [Расширение MCP Apps](https://modelcontextprotocol.io/extensions/apps/overview) и [спецификация 2026-01-26](https://github.com/modelcontextprotocol/ext-apps/blob/28501ce9f6db6f3adf170915ebdbb2dac6915da3/specification/2026-01-26/apps.mdx#L1492-L1560) предусматривают две стадии. На stdio клиент передаёт `capabilities.extensions["io.modelcontextprotocol/ui"].mimeTypes`. В браузере SDK отправляет `ui/initialize`, получает возможности хоста и отвечает `ui/notifications/initialized`. Только после этого [Desktop доставляет входные данные и ответ](https://github.com/anomalyco/opencode/blob/a8fe768419b218adf18861efc1f11dd5c4de6dad/packages/desktop/features/mcp-apps/src/bridge.rs#L72-L99).
- Проверены [Rust SDK](https://github.com/modelcontextprotocol/rust-sdk/blob/19201edde5c1a58f12603d21d57491d3e904e4dd/crates/rmcp/src/model/capabilities.rs#L188-L197) с `rmcp 3.17.0` и [SDK приложения 2.2.0](https://github.com/modelcontextprotocol/ext-apps/tree/7ddbd2d16feb3ed9150b58e02dbc19bb36f069b0). Для протокола UI используется стабильная версия, без опоры на draft.
- [OpenCode Core](https://github.com/anomalyco/opencode/blob/a8fe768419b218adf18861efc1f11dd5c4de6dad/packages/core/src/tool/mcp.ts#L74-L172) может взять `structuredContent` как результат для модели. В истории OpenCode сохраняются входные данные и `metadata.mcpApp`, в том числе URI и метаданные ответа. Их нельзя использовать для хранения секретов. При повторном чтении карточки старый идентификатор сеанса может истечь. Откройте свежую версию и проверьте изменения. Журналы протокола в этом тесте не сохраняют текст документа и идентификаторы сеансов.
- [Вызов инструмента из карточки](https://github.com/anomalyco/opencode/blob/a8fe768419b218adf18861efc1f11dd5c4de6dad/packages/core/src/tool/mcp.ts#L222-L268) ограничен исходным сервером и разрешениями хоста. Видимость `app` не удостоверяет личность пользователя. Передача `ui/message` и `ui/update-model-context` не объявлена Desktop, оба метода возвращают ошибку −32000 по коду моста. Пользователь сам переносит подготовленную выдержку в чат. Изменение контекста не запускает следующий ход модели.

## Воспроизведение

[Версия Desktop 2.6.7](https://github.com/anomalyco/opencode/tree/e78283a2217c8c7501c5b45a4687ab1781f8e8c2) проверяется с Browser Engine 158.0.7.76. [Скрипт установки](https://github.com/boogy777-lgtm/R-D_Gen_doc/blob/main/Migration/mcp/host/install.sh) проверяет SHA-256 дистрибутива и обоих архивов движка. [Тест](https://github.com/boogy777-lgtm/R-D_Gen_doc/blob/main/Migration/mcp/host/run.sh) создаёт временный домашний каталог, открывает редактор, проверяет его готовность, затем запускает сервер OpenCode и OpenCode Desktop. На время просмотра он оставляет подключённым тот же процесс `rdgen-mcp`. Детерминированный локальный HTTP-провайдер выдаёт вызов инструмента и завершающее сообщение. Запросы формирует настоящий OpenCode. Расход платной модели и качество её предложений не оцениваются.

При запуске в ограниченной локальной среде зафиксированы вызов `rdgen_open`, чтение `ui://rdgen/editor` по MIME `text/html;profile=mcp-app` и отсутствие HTML, URI, содержимого раздела и `rdgen_view` в запросах к провайдеру. Доступность Browser Engine и действительные нажатия проверяет отдельное задание Ubuntu. Признак успешной отрисовки — ответ на `rdgen_view` из карточки и смена выбранного раздела на снимках. Следы `resources/read` сами по себе этого не доказывают.

### Проверка штатного клиента DSH

Для теста подготовьте новую учебную папку командой `rdgen-mcp --demo /absolute/path/pilot`. До запуска теста оставьте эту папку закрытой. Скопируйте в одноразовый каталог [dsh.mjs](https://github.com/boogy777-lgtm/R-D_Gen_doc/blob/main/Migration/mcp/host/dsh.mjs) и [editor.mjs](https://github.com/boogy777-lgtm/R-D_Gen_doc/blob/main/Migration/mcp/host/editor.mjs), установите `npm install --ignore-scripts @deepseek-ai/dsh-mcp-client@0.4.0-rc.1 @deepseek-ai/dsh-session-data-persisted@0.4.0-rc.1` и выполните `node dsh.mjs /absolute/path/rdgen-mcp --workspace /absolute/path/pilot/Workspace`. Сценарий запускает `rdgen-desktop` из каталога клиента, дожидается готовности редактора и подключает стандартный `McpClientHost`. По завершении он закрывает редактор. Сценарий проверяет регистрацию, чтение ST-001 и отключение при освобождении экземпляра. В рабочем профиле Cordis сначала откройте папку в редакторе и подключите плагин с такими параметрами

```yaml
- name: '@deepseek-ai/dsh-mcp-client'
  config:
    serverName: demo
    transport: stdio
    command: C:/RDGen/rdgen-mcp.exe
    args: ['--workspace', 'C:/RDGen/Pilot/Workspace']
```

Чтобы отключить клиент, удалите только эту строку с её настройками. Предложенная конфигурация проверяется через API клиента. Графическая оболочка DSH и редактор профилей в эту проверку не входят.

### Проверка от предложения до выпуска

В отдельном сеансе Xvfb [тест](https://github.com/boogy777-lgtm/R-D_Gen_doc/blob/main/Migration/mcp/host/publish.py) проверяет, что `rdgen_view` вернул карточке обе правки из `rdgen_propose` того же процесса. В панели Desktop тест принимает новую формулировку пункта 4.1 и отклоняет изменение заголовка. Затем тест запрашивает предпросмотр и отправляет черновик на подтверждение. До решения в Rune исходный файл должен остаться неизменным. Второе подтверждение требуется для выпуска Markdown и DOCX.

Автоматические нажатия разрешены только на учебной копии в выделенном задании Actions. Перед нажатием в Rune тест проверяет, что окно подтверждения запустил редактор с нужным PID и каталогом. Дополнительно сверяются путь к программе, аргумент запуска и состав запрошенных изменений. За пределами стенда обе операции подтверждает пользователь. Результат в `publication.json` содержит пути и SHA-256 файлов, проверенные по манифесту. Тест также читает `word/document.xml`, сверяет текст и контролирует число запросов к провайдеру. Артефакт `opencode-desktop-evidence` содержит снимки экрана, журнал протокола `stdio.jsonl` и сведения о запросах `provider.jsonl`.
