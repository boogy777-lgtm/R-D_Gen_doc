# rdgen

Из каталога rust/ выполните `cargo build --locked -p rdgen`. Запускайте исполняемый файл из отдельного рабочего каталога с копиями документов. Скопируйте туда `Migration/fixtures/draft.json`. Все пути в JSON относительные, с разделителем /.

```sh
rdgen schema --json
rdgen schema --type ST --json
rdgen schema --protocol --json
rdgen run --request draft.json --dry-run --json
rdgen run --request draft.json --json
rdgen inspect --input out/ST-002-draft-1/ST-002.md --select body.sections,missing --json
rdgen status --request draft.json --json
```

Запрос v1 можно передать в stdin через `--request -`. Лимиты составляют 1 МиБ на запрос, 512 операций, 5 уровней дерева и 256 КиБ на ответ. Для текста раздела укажите `--node s4`. Список поддерживает `--cursor` и `--limit`. Коды возврата 0, 2, 3, 4, 5 означают успех, формат запроса, данные, конфликт и ошибку хранения или экспорта соответственно. Нумерация op_index начинается с нуля.

Для изменения существующего файла скопируйте Markdown в docs/, получите свежий etag через inspect и задайте `"source":{"file":"docs/ST-002.md","if_match":"<etag>"}`. Режим `"output":{"mode":"update","formats":["md"]}` создаёт резервную копию и заменяет исходный Markdown. Повторяйте тот же request_id только с прежним заданием. Журнал и резервные копии хранятся в .rdgen-state/. Сохраните этот каталог вместе с файлами. Выданные каталоги out/ предназначены для чтения.

Новые разделы получают локальное имя через `"ref":"part"`. Следующие операции могут ссылаться на него как на id или parent_id. Идентификаторы вида s4.1 относятся к одному снимку. Для нового задания после правок получите актуальные идентификаторы через inspect.
