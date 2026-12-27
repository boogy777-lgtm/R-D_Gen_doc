# Соответствие C# и Rust

Сравнение с веткой `migration/m6-document-editor` на e41b54b. Исходный C# остаётся рабочей поставкой. В колонке «Тесты» указан проверяемый сценарий. Само наличие теста не означает приёмки.

| Функция C# | Реализация Rust | GUI | CLI | Тесты | Расхождения |
| --- | --- | --- | --- | --- | --- |
| FormsCatalog, FormViewModel, три FieldViewModelFactory | document-core, catalog, starter | 7 типов | schema, source.new | editor_creates_all_types, RustRoundTripTests | Новый документ создаётся со вкладки списка |
| SectionsTreeViewModel и SectionNodeViewModel | apply, movement, ChangeSet::after | Добавить, удалить, выше, ниже, вложить и вынести | add, remove, move | movement.rs, moving_subtrees | C# даёт добавление и удаление. Перемещения добавлены в Rust. Предел 5 уровней |
| CollectionFieldViewModel, ICollectionMutator | NodeId, список терминов и связей, приложения и таблицы | Редактирование и порядок | add, edit, move, remove | commands.rs, reordered_appendix | Ссылки по номеру в произвольном тексте не переписываются |
| App.axaml, ChangeLogManager | revisions.rs | Новая строка и правки трёх полей последней | revision.append, revision.edit, revision.remove | only_last_revision, autosave_restores_moved_tables | Удаление возвращает реквизиты предыдущей строки. C# может оставить старую шапку. Дата и номер недоступны для прямого ввода |
| TextBox, защита закрытия | Rune TextEdit, сохранение буферов и выделения | История ввода в поле, подтверждение удаления | Пакет с проверками до публикации | moving_subtrees, pending_term | Общего стека undo/redo документа в C# не обнаружено. История ввода не сериализуется |
| DocumentBodyParser, MarkdownService, DocumentBodyToMarkdown | markdown, editor, document-io | Сохранение и предпросмотр | inspect, run | RustRoundTripTests по всем типам | Неоднозначные документы могут быть отклонены. Пустые учебные поля не заполняются примером |
| DocumentRepository и DocumentSchema | draft-db, копия и проверка 8 таблиц | Импорт и экспорт копии | Отдельный стенд save_draft | probe/verify.py | Плоские записи всех 7 форм. Вложение, приложения и непредставимые ключи блокируют запись |
| Восстановление после сбоя, конкурентные правки | recovery.db, Writer, контроль версии | Независимые версии черновика | if_match, status | sessions.rs, killed_writer_recovers_before_and_after_commit | Локальные файлы. Сторонние программы не обязаны брать блокировку |
| ReferenceDataService и обновление Obsidian | storage::obsidian | 500 мс, сохранение ввода | План и добавление отсутствующих файлов | storage/probe, live_vault | Сетевая папка и параллельная синхронизация не испытаны |
| DatabaseTabViewModel | Workspace, список Markdown из docs | Поиск, сортировка, Enter, ПКМ, перенос в папку восстановления, выпуск | inspect, выпуск по пути | rune_releases_form_and_saved_file_separately | C# обращается к IMdFileStore, хотя вкладка называется «База данных». Двойной клик требует нативной проверки |
| MainWindow, SettingsTab, NewDocumentDialog | desktop, apple-kit | Частично | catalog, поля | Сцены editor и editor-settings | Код предлагается до создания. Проводник требует проверки |
| SuccessOverlay, AboutWindow | Окна «Выпуск» и «О программе» | Путь, папка, ссылки, Esc | Ответ JSON с путями | Экспорт двух источников | Нет подтверждения совпадения диалогов в основном окне |
| DocxDocumentBuilder, HeaderFooter, Styles, Body | word, layout, package | Из формы и с диска | release | OpenXmlValidator, семь пар | Шаблон синтетический. Визуальная приёмка отдельно |
| BlockConverterRegistry, DocxBlockDispatcher, девять конвертеров | word::blocks и grid | Через общий выпуск | release | Набор word, WM и PM | Ограничения по блокам приведены ниже |
| Клавиатура, масштаб, доступность | Rune, rune-kit-core, apple-kit | Частично | Не применяется | Rune Runtime и снимки | В обработчиках Avalonia не найдены специальные сценарии DragDrop. Нужен нативный стенд с IME и экранным диктором |

## Подробности SWARM-011

| Функция C# | Реализация Rust | GUI | CLI | Тесты | Расхождения |
| --- | --- | --- | --- | --- | --- |
| TemplateLoader и DocxProfile | resolve_template и контроль зависимостей | Профиль из docs | То же | shield_changes_invalidate_an_inspected_profile | Только Shield и курсор. Нужна закрытая поставка |
| HeadingBlockConverter, ParagraphBlockConverter | blocks, layout | Word | release | standard, семь пар | Различия определений стилей проверяются отдельно |
| ListBlockConverter, QuoteBlockConverter | Списки, цитаты, предупреждения, задачи | Word | release | WM, standard | Сохранены флажки, глубокие вложения требуют проверки |
| TableBlockConverter | pipe, gridSpan, vMerge, переносы, изображения в ячейках | Word | release | rich-release, standard | Неоднозначные сетки остаются текстом. C# может сохранить только первый абзац |
| CodeBlockConverter, ThematicBreakBlockConverter | Моноширинный код, пустой абзац | Word | release | PM, standard | FencedCodeBlock сохраняется. Mermaid выводится как исходник |
| HtmlBlockConverter, FallbackBlockConverter | Видимый текст без исполнения | Word | release | standard | C# оставляет пустой абзац или пропускает блок |
| DocxInlinesProcessor | emphasis, strike, ссылки, PNG и JPEG | Word | release, draft | media.rs, ValidateImagesLinksAndMergedCellsAsync | Сетевые картинки не загружаются. В C# у картинки могла остаться только подпись |
| DocxBlockRecognizers, BodyBuilder | RACI, JSA, KPI, приложения, ЛРИ | Word | release | PM, WM, revision.rs | Нужен закрытый корпус таблиц и специализированных блоков |

## Подробности SWARM-012

| Функция C# | Реализация Rust | GUI | CLI | Тесты | Расхождения |
| --- | --- | --- | --- | --- | --- |
| Код и реквизиты | document-core, numbering | Предложение кода по реквизитам формы и списку | Явный doc_id | code_suggestion | Сохранённый код не меняется автоматически. Год Basis по UTC |
| Таблица документов | Files, Workspace::trash | Контекстное меню, копирование кода, подтверждение удаления, Delete | Только явный выбор для чтения и выпуска | table_context_menu, перенос с проверкой SHA | Вместо безвозвратного удаления доступно восстановление из локальной папки |
| Переключение форм и закрытие | State, Action, jobs | Подтверждение, защита последующих изменений | if_match | background_save, sessions | Команды открытия работают только с копиями в docs |
| Сохранить, проверить и выпустить | Workspace и фоновые задачи | Ctrl+S, Ctrl+E, F5 и статус | run, inspect | rune_releases, editor_ime_undo_redo | Открытие папки и ссылки требуют проверки политик Windows |
| Выбор темы, навигация, фокус | Rune и apple-kit | Две темы, Ctrl+1…4, Ctrl+O/F/N, Esc, F1 | Не применяется | editor_controls_visible, editor_ime_undo_redo | Тесты компоновки не заменяют экранный диктор, системный IME и физический монитор |
| Окно запуска | rdgen-desktop.exe | Windows x64 на CPU | Независимый rdgen.exe | NativeRuneWindowStartsRespondsAndClosesAsync | Проверяются заголовок, отклик и закрытие. Вне Windows или без RDGEN_BIN тест пропущен |
