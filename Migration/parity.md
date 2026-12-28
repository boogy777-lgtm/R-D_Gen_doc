# Соответствие C# и Rust

База SWARM-013 — PR #18 на ed95d2d. Подробности прежних итераций сохраняют историю изменений. Более поздние строки уточняют состояние. Исходный C# остаётся рабочей поставкой. В колонке «Тесты» указан проверяемый сценарий. Само наличие теста не означает приёмки.

| Функция C# | Реализация Rust | GUI | CLI | Тесты | Расхождения | Решение |
| --- | --- | --- | --- | --- | --- | --- |
| FormsCatalog, FormViewModel, три FieldViewModelFactory | document-core, catalog, starter | 7 типов | schema, source.new | editor_creates_all_types, RustRoundTripTests | Новый документ создаётся со вкладки списка | Сверять семь типов на каждом выпуске |
| SectionsTreeViewModel и SectionNodeViewModel | apply, movement, ChangeSet::after | Добавить, удалить, выше, ниже, вложить и вынести | add, remove, move | movement.rs, moving_subtrees | C# даёт добавление и удаление. Перемещения добавлены в Rust. Предел 5 уровней | Сохранять команды через apply |
| CollectionFieldViewModel, ICollectionMutator | NodeId, список терминов и связей, приложения и таблицы | Редактирование и порядок | add, edit, move, remove | commands.rs, reordered_appendix | Ссылки по номеру в произвольном тексте не переписываются | Проверять свободные ссылки вручную |
| App.axaml, ChangeLogManager | revisions.rs | Новая строка и правки трёх полей последней | revision.append, revision.edit, revision.remove | only_last_revision, autosave_restores_moved_tables | Удаление возвращает реквизиты предыдущей строки. C# может оставить старую шапку. Дата и номер недоступны для прямого ввода | Не менять исторические записи |
| TextBox, защита закрытия | Rune TextEdit, сохранение буферов и выделения | История ввода в поле, подтверждение удаления | Пакет с проверками до публикации | moving_subtrees, pending_term | Общего стека undo/redo документа в C# не обнаружено. История ввода не сериализуется | Контролировать историю полей в Runtime |
| DocumentBodyParser, MarkdownService, DocumentBodyToMarkdown | markdown, editor, document-io | Сохранение и предпросмотр | inspect, run | RustRoundTripTests по всем типам | Неоднозначные документы могут быть отклонены. Пустые учебные поля не заполняются примером | Не вставлять текст подсказок в выпуск |
| DocumentRepository и DocumentSchema | draft-db, копия и проверка 8 таблиц | Импорт и экспорт копии | Отдельный стенд save_draft | probe/verify.py | Плоские записи всех 7 форм. Вложение, приложения и непредставимые ключи блокируют запись | Оставить отдельное полное восстановление |
| Восстановление после сбоя, конкурентные правки | recovery.db, Writer, контроль версии | Независимые версии черновика | if_match, status | sessions.rs, killed_writer_recovers_before_and_after_commit | Локальные файлы. Сторонние программы не обязаны брать блокировку | Проверять конфликты перед публикацией |
| ReferenceDataService и обновление Obsidian | storage::obsidian | 500 мс, сохранение ввода | План и добавление отсутствующих файлов | storage/probe, live_vault | Сетевая папка и параллельная синхронизация не испытаны | Испытать разрыв доступа |
| DatabaseTabViewModel | Workspace, список Markdown из docs | Поиск, сортировка, Enter, ПКМ, перенос в папку восстановления, выпуск | inspect, выпуск по пути | rune_releases_form_and_saved_file_separately | C# обращается к IMdFileStore, хотя вкладка называется «База данных». Двойной клик требует нативной проверки | Сохранять возможность восстановления |
| MainWindow, SettingsTab, NewDocumentDialog | desktop, apple-kit | Частично | catalog, поля | Сцены editor и editor-settings | Код предлагается до создания. Проводник требует проверки | Завершить в 014 |
| SuccessOverlay, AboutWindow | Окна «Выпуск» и «О программе» | Путь, папка, ссылки, Esc | Ответ JSON с путями | Экспорт двух источников | Нет подтверждения совпадения диалогов в основном окне | Проверить действия в 014 |
| DocxDocumentBuilder, HeaderFooter, Styles, Body | word, layout, package | Из формы и с диска | release | OpenXmlValidator, семь пар | Шаблон синтетический. Визуальная приёмка отдельно | Отдельная приёмка в Word |
| BlockConverterRegistry, DocxBlockDispatcher, девять конвертеров | word::blocks и grid | Через общий выпуск | release | Набор word, WM и PM | Ограничения по блокам приведены ниже | Проверить 56 пар |
| Клавиатура, масштаб, доступность | Rune, rune-kit-core, apple-kit | Частично | Не применяется | Rune Runtime и снимки | В обработчиках Avalonia не найдены специальные сценарии DragDrop. Нужен нативный стенд с IME и экранным диктором | Отдельная проверка с IME |

## Подробности SWARM-011

| Функция C# | Реализация Rust | GUI | CLI | Тесты | Расхождения | Решение |
| --- | --- | --- | --- | --- | --- | --- |
| TemplateLoader и DocxProfile | resolve_template и контроль зависимостей | Профиль из docs | То же | shield_changes_invalidate_an_inspected_profile | Только Shield и курсор. Нужна закрытая поставка | Расширено в 013 |
| HeadingBlockConverter, ParagraphBlockConverter | blocks, layout | Word | release | standard, семь пар | Различия определений стилей проверяются отдельно | Сохранять профиль C# |
| ListBlockConverter, QuoteBlockConverter | Списки, цитаты, предупреждения, задачи | Word | release | WM, standard | Сохранены флажки, глубокие вложения требуют проверки | Расширено в 013 |
| TableBlockConverter | pipe, gridSpan, vMerge, переносы, изображения в ячейках | Word | release | rich-release, standard | Неоднозначные сетки остаются текстом. C# может сохранить только первый абзац | Оставлять читаемый текст при неоднозначности |
| CodeBlockConverter, ThematicBreakBlockConverter | Моноширинный код, пустой абзац | Word | release | PM, standard | FencedCodeBlock сохраняется. Mermaid выводится как исходник | Графика в 013 |
| HtmlBlockConverter, FallbackBlockConverter | Видимый текст без исполнения | Word | release | standard | C# оставляет пустой абзац или пропускает блок | Не терять HTML |
| DocxInlinesProcessor | emphasis, strike, ссылки, PNG и JPEG | Word | release, draft | media.rs, ValidateImagesLinksAndMergedCellsAsync | Сетевые картинки не загружаются. В C# у картинки могла остаться только подпись | Сохранять локальные вложения |
| DocxBlockRecognizers, BodyBuilder | RACI, JSA, KPI, приложения, ЛРИ | Word | release | PM, WM, revision.rs | Нужен закрытый корпус таблиц и специализированных блоков | Нужна приёмка владельца шаблонов |

## Подробности SWARM-012

| Функция C# | Реализация Rust | GUI | CLI | Тесты | Расхождения | Решение |
| --- | --- | --- | --- | --- | --- | --- |
| Код и реквизиты | document-core, numbering | Предложение кода по реквизитам формы и списку | Явный doc_id | code_suggestion | Сохранённый код не меняется автоматически. Год Basis по UTC | Уточнить в 014 |
| Таблица документов | Files, Workspace::trash | Контекстное меню, копирование кода, подтверждение удаления, Delete | Только явный выбор для чтения и выпуска | table_context_menu, перенос с проверкой SHA | Вместо безвозвратного удаления доступно восстановление из локальной папки | Сохранить контроль SHA |
| Переключение форм и закрытие | State, Action, jobs | Подтверждение, защита последующих изменений | if_match | background_save, sessions | Команды открытия работают только с копиями в docs | Уточнить в 014 |
| Сохранить, проверить и выпустить | Workspace и фоновые задачи | Ctrl+S, Ctrl+E, F5 и статус | run, inspect | rune_releases, editor_ime_undo_redo | Открытие папки и ссылки требуют проверки политик Windows | Испытать проводник |
| Выбор темы, навигация, фокус | Rune и apple-kit | Две темы, Ctrl+1…4, Ctrl+O/F/N, Esc, F1 | Не применяется | editor_controls_visible, editor_ime_undo_redo | Тесты компоновки не заменяют экранный диктор, системный IME и физический монитор | Проверить на Windows |
| Окно запуска | rdgen-desktop.exe | Windows x64 на CPU | Независимый rdgen.exe | NativeRuneWindowStartsRespondsAndClosesAsync | Проверяются заголовок, отклик и закрытие. Вне Windows или без RDGEN_BIN тест пропущен | Запуск проверять при каждой сборке |

## SWARM-013

| Функция C# | Реализация Rust | GUI | CLI | Тесты | Расхождения | Решение |
| --- | --- | --- | --- | --- | --- | --- |
| TemplateLoader, FactoryPaths.Root и DocxProfile | Каталог по типу, уровни 0…5 и −1, Shield | При выпуске | templates и run | factory_profiles_hms_shield_and_settings_round_trip | C# читает один файл, Rust до 32 | Уникальный doc_type, проверка версии при записи |
| TemplateEngine.Render | Подстановка обоих видов, domain, защита от повторного исполнения | Для формы не вызывается | templates --input | placeholders_are_non_recursive | Сохраняет порядок тела, не синтезирует разделы стенда | Просмотр отдельно от выпуска |
| Placeholder, TemplateDefault и права | Каталог и обязательность полей, профили | Форма | schema, run | minimal и empty | C# заполняет шесть пустых полей примерами, возможны дополнительные абзацы | Не выдавать подсказки за данные пользователя |
| FencedCodeBlock, PM | Mermaid, PNG и текст | DOCX | release | mermaid_projects_russian_diagrams, PM | C# может пропустить код | Исходник в MD, видимый текст при ошибке |
| WM, списки и таблицы | Флажки, перезапуск, уровни, повторяемые строки | DOCX | release | list_numbers_restart, WM | Другие определения списков и стилей | Сохранить состояние, проверить разбиение в Word |
| Ссылки на заголовки | Закладки, включая кириллицу | DOCX | release | internal_links_resolve_forward | Не все произвольные якоря разрешимы | Текст не удалять |
| Повторное сохранение в C# | Повторный разбор через оба клиента | Через общую модель | inspect и run | CorpusRoundTripTests, 56 случаев | Выборка модели и страниц ограничена корпусом | Обязателен дополнительный прогон на рабочих копиях |

## SWARM-014

| Функция C# | Реализация Rust | GUI | CLI | Тесты | Расхождения | Решение |
| --- | --- | --- | --- | --- | --- | --- |
| NewDocumentDialog и HMS | Preferences, TemplateInfo | Выбор профиля и типа | templates, source.new | editor-templates, выбор BP | Собственный диалог Rune | Проверить рабочие шаблоны |
| SettingsTab и автор | settings, внешние карточки | Папки и автор | Общие настройки шаблонов | Смена слоёв настроек | Путь к БД C# не используется. ReferenceData.Root указывает папку | Записывать только слой Rust |
| DocumentOpenCoordinator | Workspace::from_picker | Системный выбор MD | inspect в docs | Ответы Rune Runtime | Открывается копия. Папка с картинками при внешнем импорте не привязывается автоматически | Для переносимого комплекта копировать MD с вложениями в docs |
| DocumentExportCoordinator и SuccessOverlay | export_copy, фоновые задания | Отдельный путь MD или DOCX, выпуск комплекта | release, draft | Проверка существующего файла и раздельных источников | Нет перезаписи под тем же именем | Для файлов с локальной графикой предпочитать комплект |
| RegenerateDocId и MetadataSyncCoordinator | numbering, document.code | Ручной и автоматический код | Команда ядра | automatically_proposed_draft_id | Сохранённые документы не переименовываются | Оставить ручное подтверждение |
| ChangeLogPromptService | revision.register | Ввод даты и старшего номера, подтверждение | revision.register | Защита истории | Исторические строки неизменяемы | Не исправлять журнал молча |
| Закрытие формы | Save and continue | Сохранение и возврат, подтверждение | Не применяется | Смена формы при фоновой записи | Ответы проводника проверяются в Runtime | Проверить нативные диалоги вручную |
| TextEdit, Tree, Preview | Ленивые буферы и части по 24 КиБ | Ввод, переходы, копирование | Весь Markdown | rune_session, preview_chunks, Tab и Shift+Tab | Нет внешнего эталона Apple и системного IME | Отдельно измерять обработку события и кадры |

## SWARM-015 · Проверки перехода

| Функция C# | Реализация Rust | GUI | CLI | Тесты | Расхождения | Решение |
|---|---|---|---|---|---|---|
| DocumentRepository и восемь таблиц | draft-db, резервная копия и проверка схемы | Черновики в отдельной БД | Проверка через тестовый инструмент | backup, verify.py, integrity_check | Схема C# не вмещает дерево и приложения | Исключить запись неполной проекции |
| Сохранение формы | recovery.db, поколение снимка | Выбор снимка | status проверяет задания | recovery, конфликт и повреждение | Снимки доступны в Rust | [Порядок возврата](recovery.md) |
| MdFileStore и YAML | Сохранение исходных фрагментов, отказ при NUL | Открытие и сохранение | inspect, update | roundtrip, CorpusRoundTripTests | Повторная сериализация в C# меняет часть оформления | Хранить исходник и проверять результат |
| Журнал изменений | Сопоставление даты ИСО с датой ЛРИ | Регистрация редакции | revision.register | resaved по семи видам | Разные написания одной даты | Сохранять историю без нормализации текста |
| Сохранение и экспорт | Блокировка, контроль вложений, публикация | Фоновая операция | run, status, if_match | publication, publication.py | Изменение извне после проверки возможно | Локальная копия, сверка манифеста и повтор с тем же идентификатором |
| Общая папка | Контроль записи, имитация паузы и отказа | Поток ввода отделён от записи | Повтор и сверка | ConnectionReset, SIGXFSZ, PermissionDenied | Нет испытаний на реальном SMB | Не выдавать допуск к сетевой эксплуатации |

## SWARM-016 · Поставка и автоматизация

| Функция C# | Реализация Rust | GUI | CLI | Тесты | Расхождения | Решение |
|---|---|---|---|---|---|---|
| Установка Avalonia | Inno Setup и переносимая версия | Собственный ярлык и рабочая папка | Отдельный ZIP | install_cycle, проверка SHA-256 | Испытание двух версий упаковки на одинаковых EXE | До развёртывания повторить с предыдущим реальным релизом |
| Запуск редактора Windows | Rune Desktop | Видимое окно нужного процесса, WM_NULL и WM_CLOSE | schema, run, status и inspect из пакета | native_window, exercise_cli | Конечное устройство и экранный диктор не проверены | Пробный запуск на целевой машине |
| Ручное заполнение и выпуск | Ядро команд v1 | Форма и выпуск | Пакет с etag и request_id | ST, WM, повтор, история, пагинация, потеря ответа | Адаптер stdin доступен в отдельном хосте | По умолчанию edit.js.txt через shell и write |
| Просмотр DOCX | Сравнение в LibreOffice | Проверка полей в Word вручную | 56 пар и PNG | corpus.py, OpenXmlValidator | Результат зависит от движка, полей и шрифтов | Сохранять визуальные карты, проводить приёмку в Word |
| Буфер обмена, длинное название и изображение при импорте | Rune TextEdit, preview и внешний файл | Выделение, вырезание, вставка, повторное открытие, копирование всех страниц | Не применяется | interaction.rs, кириллица и одинаковые имена PNG | Буфер в памяти | Проверить системный буфер отдельно |
| Профили ИСМ в дистрибутиве | Семь отдельных учебных файлов с общим Shield | Папка шаблонов в настройках | templates --input для каждого вида | prepare, проверка имён и уровней до упаковки | Шаблоны искусственные | Хранить отдельно от рабочих |

## SWARM-017 · Подготовка рабочей папки

| Функция C# | Реализация Rust | GUI | CLI | Тесты | Расхождения | Решение |
|---|---|---|---|---|---|---|
| SqliteConnectionFactory, DocumentSchema | draft-db, общая инициализация | Рабочий поток при запуске | init | bootstrap.rs, smoke, verify.py | Неизвестная схема блокирует запуск, автоматическая миграция только для footer_text | Сохранить БД и выяснить версию на копии |
| SeedIfEmptyAsync | Два независимых справочника в одной транзакции | Автоматически | init | 34 типа, 45 подразделений, сопоставление каждой строки с C# | Строки из дефисов исключены из подсчёта и сохранены | Приоритет пользовательских записей |
| DocumentsBaseGenerator | storage::obsidian, 113 файлов | При запуске и по команде | init, index | Повтор, удаление, одновременный запуск и SIGXFSZ | Зарезервированное имя CON исключено из файлов | Сохранить код в перечне |
| AppSettings | Общая рабочая папка, отдельная recovery.db | Workspace или --workspace | Текущая папка или --workspace | Нативное окно и процессы CLI | ConnectionStrings не выбирает рабочую БД Rust | Работать на копии |
