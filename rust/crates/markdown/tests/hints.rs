use document_core::{Command, Document, TYPES, field_hint};
use markdown::{decode, encode, encode_for_word};
use serde_json::{Value, json};

fn edit(doc: &mut Document, command: Value) {
    doc.apply_form(serde_json::from_value(command).unwrap())
        .unwrap();
}

fn set(doc: &mut Document, field: &str, value: &str) {
    doc.apply(Command::Set {
        field: field.into(),
        value: value.into(),
    })
    .unwrap();
}

#[test]
fn cleared_fields_are_visible_in_print_and_still_blank_when_reopened() {
    for kind in TYPES {
        let mut doc = Document::new(kind, "DOC-01").unwrap();
        for field in [
            "meta.title",
            "meta.approver",
            "meta.department",
            "body.purpose",
            "body.scope",
            "body.primary_training",
            "body.recurrent_training",
            "body.parent_document",
        ] {
            set(&mut doc, field, "Значение");
        }
        let mut doc = decode(&encode(&doc).unwrap()).unwrap();
        for field in [
            "meta.title",
            "meta.approver",
            "meta.department",
            "body.purpose",
            "body.scope",
            "body.primary_training",
            "body.recurrent_training",
            "body.parent_document",
        ] {
            set(&mut doc, field, "");
        }
        edit(
            &mut doc,
            json!({"op":"edit","id":"s4","value":{"title":"","body":""}}),
        );
        let missing = doc.missing();
        let text = encode(&doc).unwrap();
        for field in [
            "meta.title",
            "meta.approver",
            "meta.department",
            "meta.author",
            "body.purpose",
            "body.scope",
            "body.primary_training",
            "body.recurrent_training",
            "term",
            "definition",
            "appendix.body",
            "body.related_documents",
            "body.appendices",
            "body.change_log",
            "section.title",
            "body.sections",
        ] {
            assert!(text.contains(field_hint(field)), "{kind} {field}");
        }
        assert!(text.contains("- **Термин** — Определение"));
        assert_eq!(text.matches(field_hint("body.appendices")).count(), 1);
        assert!(text.contains("[[BSD-RUS-BUR-QHSE-401]]"));
        assert!(!text.contains("Значение"));
        assert!(doc.title().is_empty() && doc.purpose().is_empty());
        let again = decode(&text).unwrap();
        assert_eq!(doc, again);
        assert!(again.change_log().is_empty());
        assert_eq!(again.missing(), missing);
        assert_eq!(encode_for_word(&again).unwrap(), text);
        assert_eq!(encode(&again).unwrap(), text);
    }
}

#[test]
fn a_real_code_or_prompt_is_not_erased_and_external_edits_win() {
    let mut doc = Document::new("ST", "ST-007").unwrap();
    let code = field_hint("body.parent_document");
    let title = field_hint("meta.title");
    let original = encode(&doc).unwrap();
    doc = decode(&original).unwrap();
    set(&mut doc, "body.parent_document", code);
    set(&mut doc, "meta.title", title);
    let literal = decode(&encode(&doc).unwrap()).unwrap();
    assert_eq!(literal.snapshot().parent_document, code);
    assert_eq!(literal.title(), title);
    let edited = original
        .replace("ФИО утверждающего", "Иванов И. И.")
        .replace("Опишите цель документа", "Проверка насоса")
        .replacen("Например: «Форма заявки на материалы»", "Карта сигналов", 1);
    let external = decode(&edited).unwrap();
    assert_eq!(external.meta("approver"), "Иванов И. И.");
    assert_eq!(external.purpose(), "Проверка насоса");
    assert_eq!(external.snapshot().appendices[0].title, "Карта сигналов");
    assert!(external.snapshot().appendices[0].body.is_empty());
    assert_eq!(
        decode(&encode_for_word(&external).unwrap()).unwrap(),
        external
    );
}

#[test]
fn clearing_existing_rows_does_not_restore_stale_people_or_lose_the_row() {
    let mut doc = Document::new("ST", "ST-009").unwrap();
    for op in [
        json!({"op":"revision.append","value":{"date":"27.12.2026","author":"Автор А","reviewer":"Эксперт Б","description":"Выпуск"}}),
        json!({"op":"add","field":"body.terms","value":{"term":"Пример","definition":"Значение"}}),
        json!({"op":"add","field":"body.related_documents","value":"В-001"}),
        json!({"op":"add","field":"body.appendices","value":{"title":"Форма","tables":[{"title":"Строки"}]}}),
    ] {
        edit(&mut doc, op);
    }
    let mut doc = decode(&encode(&doc).unwrap()).unwrap();
    for op in [
        json!({"op":"revision.edit", "revision":"1","value":{"author":"","reviewer":"","description":""}}),
        json!({"op":"edit","id":"t1","value":{"term":"","definition":""}}),
        json!({"op":"edit","id":"l1","value":""}),
        json!({"op":"edit","id":"a1","value":{"title":""}}),
        json!({"op":"edit","id":"a1.t1","value":{"title":"","body":""}}),
    ] {
        edit(&mut doc, op);
    }
    let text = encode(&doc).unwrap();
    assert!(!text.contains("Автор А") && !text.contains("Эксперт Б"));
    assert!(text.contains("| 27.12.2026 | 1 | ФИО | ФИО |"));
    assert!(text.contains("### Таблица 1: Название таблицы"));
    assert!(text.contains("Содержимое таблицы"));
    assert_eq!(decode(&text).unwrap(), doc);
    let mut again = decode(&text).unwrap();
    assert_eq!(again.change_log().len(), 1);
    assert!(again.missing().contains(&"body.change_log"));
    edit(
        &mut again,
        json!({"op":"revision.edit","revision":"1","value":{"author":"А","reviewer":"Б","description":"Выпуск"}}),
    );
    assert!(!again.missing().contains(&"body.change_log"));
    assert_eq!(decode(&encode(&again).unwrap()).unwrap(), again);
}

#[test]
fn old_markdown_is_preserved_and_word_receives_a_filled_copy() {
    let raw = "\u{feff}---\r\ndoc_id: ST-01\r\ntitle: '' # заголовок\r\nunknown: 0001\r\n---\r\n\r\n## 1 Цель\r\n\r\n## 4 Раздел\r\n";
    let doc = decode(raw).unwrap();
    let filled = encode_for_word(&doc).unwrap();
    assert!(
        filled.contains("Опишите цель документа") && filled.contains("Полное название документа")
    );
    assert!(filled.contains("# заголовок") && filled.contains("unknown: 0001"));
    assert!(!filled.replace("\r\n", "").contains('\n'));
    assert_eq!(decode(&filled).unwrap(), doc);
    assert_eq!(encode(&doc).unwrap(), raw);
}

#[test]
fn old_yaml_without_a_value_keeps_comments_and_neighbouring_fields() {
    let raw = "---\r\ndoc_id: ST-01\r\ntitle: # заголовок\r\nowner: Отдел\r\napprover:\r\n---\r\n\r\n## 1 Цель\r\n";
    let doc = decode(raw).unwrap();
    let filled = encode_for_word(&doc).unwrap();
    assert!(filled.contains("ФИО утверждающего") && filled.contains("Полное название документа"));
    assert!(filled.contains("# заголовок") && filled.contains("owner: Отдел"));
    assert_eq!(decode(&filled).unwrap(), doc);
    assert_eq!(encode(&doc).unwrap(), raw);
}
