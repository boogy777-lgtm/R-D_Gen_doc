# R-D Gen Doc

Редактор технической документации на Rust. Поддерживает семь типов документов, разделы и приложения, таблицы и лист регистрации изменений. Хранит исходники в Markdown, выпускает DOCX и ведёт локальные черновики в SQLite.

## Быстрый запуск с OpenCode 2.x

1. Распакуйте [GenDoc-win-x64.zip](https://github.com/boogy777-lgtm/R-D_Gen_doc/releases/latest/download/GenDoc-win-x64.zip) в отдельную папку, доступную для записи. В ней должны лежать рядом [GenDoc.exe](https://github.com/boogy777-lgtm/R-D_Gen_doc/releases/latest/download/GenDoc.exe), [GenDoc_CLI.exe](https://github.com/boogy777-lgtm/R-D_Gen_doc/releases/latest/download/GenDoc_CLI.exe) и [opencode.json](https://github.com/boogy777-lgtm/R-D_Gen_doc/releases/latest/download/opencode.json).
2. Запустите `GenDoc.exe` из этой папки. При первом открытии он создаст базу справочников, хранилище восстановления и папку документов для Obsidian.
3. Откройте в OpenCode эту же папку как проект и оставьте редактор открытым. Настройки подключения уже включены в комплект. В терминале из папки проекта выполните `opencode mcp list`. Дождитесь статуса `gendoc connected`.
4. Сохраните документ в GenDoc. Для проверки попросите в чате открыть его по коду и показать незаполненные поля.

Для работы только в редакторе достаточно `GenDoc.exe`. При обновлении замените в настройках подключения имя `rdgen-mcp.exe` на `GenDoc_CLI.exe`. Не заменяйте существующий файл конфигурации целиком. [Порядок подключения и пример для отдельной папки](Migration/standalone/README.md).

## Отдельная рабочая папка

Пример для PowerShell

```powershell
$work = "D:\RDGen\Workspace"
.\GenDoc.exe --workspace $work
```

После открытия окна выполните в терминале

```powershell
.\GenDoc_CLI.exe --cli schema --workspace $work --json
```

Для подключения хоста MCP укажите исполняемый файл `GenDoc_CLI.exe` и аргументы `--workspace D:\RDGen\Workspace`. В расширенном комплекте также есть клиент `rdgen.exe`. Команды `rdgen schema` и `GenDoc_CLI --cli schema` обращаются к одному обработчику.

| Событие | Действие |
|---|---|
| `APP_NOT_RUNNING`, код 6 | Откройте нужную папку в редакторе и дождитесь завершения загрузки. Повторите подключение. |
| `APP_DISCONNECTED`, код 6 | Подключитесь заново. Перед повторной записью запросите статус по исходному идентификатору задания. |
| Конфликт версии | Сохраните обе версии и проверьте актуальные данные перед повтором. |

Служба работает в процессе редактора. На Windows используется локальный именованный канал, в Linux — сокет Unix. Клиенты не запускают редактор автоматически. Они работают с сохранёнными документами выбранной папки. Перед запросом из терминала сохраните изменения формы. Команды MCP на запись требуют подтверждения в отдельном окне Rune.

## Сборка из исходников

Для сборки нужны стабильный Rust и системный компоновщик. Выполните из корня репозитория

```sh
cd rust
cargo build --locked --release --workspace
```

Исполняемые файлы появятся в `rust/target/release/`. В Windows CI собирается вариант x64 с целевой платформой `x86_64-pc-windows-msvc`.

## Руководства

- [Команды CLI, формат заданий и коды возврата](rust/README.md)
- [Формы редактора и клавиатура](rust/crates/rdgen-desktop/README.md)
- [Поставка из двух файлов и демонстрационный проект](Migration/standalone/README.md)
- [Подключение MCP Apps](Migration/mcp/README.md)
- [Резервная копия и восстановление](Migration/recovery.md)
- [Проверки сборки и документов](Migration/README.md)
- [Изменения](CHANGELOG.md)
