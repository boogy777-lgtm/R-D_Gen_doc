use document_core::{Command, Document, TYPES};
use markdown::{decode, encode};
use serde_json::{Value, json};

const REFERENCE: &str = include_str!("../../../../Migration/fixtures/reference/ST-001.md");
const CONTRACT: &str = include_str!("../../../../Migration/fixtures/reference/contract.json");
const RELEASE: &str = include_str!("../../../../Migration/fixtures/release.json");

fn command(value: Value) -> Command {
    serde_json::from_value(value).unwrap()
}

#[test]
fn seven_types_match_reference_starters_and_roundtrip() {
    let expected: Value = serde_json::from_str(CONTRACT).unwrap();
    assert_eq!(TYPES.len(), expected["Types"].as_object().unwrap().len());
    for kind in TYPES {
        let doc = Document::new(kind, "T-001").unwrap();
        let sections = expected["Types"][*kind].as_array().unwrap();
        assert_eq!(doc.sections().len(), sections.len());
        for (i, (s, reference)) in doc.sections().iter().zip(sections).enumerate() {
            assert_eq!(s.number, (i + 4).to_string());
            assert_eq!(reference["Title"], s.title);
            assert_eq!(reference["Body"], s.body);
        }
        let text = encode(&doc).unwrap();
        assert_eq!(decode(&text).unwrap(), doc);
        assert_eq!(encode(&doc).unwrap(), text);
    }
}

#[test]
fn reference_tree_and_st_release_have_same_edited_fields() {
    let source = decode(REFERENCE).unwrap();
    assert_eq!(source.sections()[1].number, "4.1");
    assert_eq!(source.sections()[1].parent_id.as_deref(), Some("s4"));
    assert_eq!(source.snapshot().appendices.len(), 1);
    assert_eq!(encode(&source).unwrap(), REFERENCE);
    let release: Value = serde_json::from_str(RELEASE).unwrap();
    let mut doc = Document::new("ST", "ST-001").unwrap();
    for op in release["ops"].as_array().unwrap() {
        doc.apply(command(op.clone())).unwrap();
    }
    assert_eq!(doc.missing(), Vec::<&str>::new());
    for key in [
        "meta.title",
        "meta.doc_id",
        "meta.revision",
        "meta.author",
        "body.purpose",
        "body.scope",
        "body.terms",
        "body.change_log",
        "body.sections",
    ] {
        assert_eq!(doc.field(key), source.field(key), "{key}");
    }
    let text = encode(&doc).unwrap();
    assert!(text.contains("\n## 4.1 Сверка\n"));
    assert_eq!(decode(&text).unwrap(), doc);
}

#[test]
fn yaml_preserves_extras_and_lexical_revision() {
    let raw = "\u{feff}---\r\ndocument_code: T-001\r\ndomain: отдел\r\ndoc_type: ST\r\nrevision: 3.10\r\nindex_code: 001\r\ntags: [тег, два]\r\ncustom: {ok: true, nested: [2,3]}\r\n---\r\n## 1 Цель\r\n\r\n[[Текст]]";
    let mut doc = decode(raw).unwrap();
    assert_eq!(encode(&doc).unwrap(), raw);
    assert_eq!(doc.meta("index_code"), "001");
    assert_eq!(doc.meta("department"), "Бывший домен: отдел");
    assert_eq!(doc.revision(), "3.10");
    doc.apply(command(
        json!({"op":"set","field":"meta.title","value":"Один\nДва"}),
    ))
    .unwrap();
    let read = decode(&encode(&doc).unwrap()).unwrap();
    assert_eq!(read.field("extra.tags"), Some(json!(["тег", "два"])));
    assert_eq!(
        read.field("extra.custom"),
        Some(json!({"ok":true,"nested":[2,3]}))
    );
    assert_eq!(read, doc);
}

#[test]
fn tables_are_numbered_across_appendices_and_fences_are_not_headings() {
    let mut doc = Document::new("ST", "T-001").unwrap();
    for i in [1, 2] {
        doc.apply(command(json!({"op":"add","field":"body.appendices","value":{"title":format!("Форма {i}"),"tables":[{"title":"Тест","body":"```\n## 1 Цель\n```"}]}}))).unwrap();
    }
    let text = encode(&doc).unwrap();
    assert!(text.contains("### Таблица 2: Тест"));
    assert_eq!(decode(&text).unwrap(), doc);
}

#[test]
fn malformed_or_ambiguous_documents_do_not_silently_change_model() {
    for raw in [
        "---\ndoc_id: [\n---\n## 1 Цель",
        "---\ndoc_id: A\ndoc_id: B\n---\n## 1 Цель",
        "---\ndoc_id: A\nversion: old\n---\n## 1 Цель",
        "---\ndoc_id: A\ndoc_type: ST\n---\n### 4.1 orphan",
        "---\ndoc_id: A\ndoc_type: ST\n---\n## 4 first\n\n## 4 duplicate",
    ] {
        assert!(decode(raw).is_err(), "{raw}");
    }
    let mut doc = Document::new("ST", "T-001").unwrap();
    doc.apply(command(
        json!({"op":"set","field":"body.purpose","value":"a\n## 2 Область применения\nextra"}),
    ))
    .unwrap();
    assert!(encode(&doc).is_err());
}

#[test]
fn empty_reference_starter_term_is_not_data_and_a_broken_log_cannot_be_truncated() {
    let source = REFERENCE.replace("- **ЛРИ** — Лист регистрации изменений", "-  — ");
    let doc = decode(&source).unwrap();
    assert!(doc.terms().is_empty());
    assert_eq!(encode(&doc).unwrap(), source);
    let broken = source.replace("Первый выпуск |", r"Первый выпуск | хвост\|");
    assert!(decode(&broken).is_err());
}

#[test]
fn body_only_change_keeps_unknown_yaml_lexemes_and_comments() {
    let head = "\u{feff}---\r\ndoc_id: ST-001\r\ncustom: 001 # код\r\nx: 3.10\r\n---\r\n";
    let mut doc = decode(&format!("{head}\r\n## 1 Цель\r\n\r\nБыло")).unwrap();
    doc.apply(command(
        json!({"op":"set","field":"body.purpose","value":"Стало"}),
    ))
    .unwrap();
    assert!(encode(&doc).unwrap().starts_with(head));
}

#[test]
fn metadata_and_log_edits_preserve_unedited_tokens_and_comments() {
    let extra = "# данные Obsidian\r\ncustom: 001 # код\r\nx: 3.10\r\ntags: [первый, второй]\r\n";
    let header = format!(
        "\u{feff}---\r\ndoc_id: ST-001\r\n{extra}title: 'Было' # заголовок\r\nrevision: 0 # номер\r\n"
    );
    let mut doc = decode(&format!("{header}---\r\n## 1 Цель\r\n\r\nТекст")).unwrap();
    doc.apply(command(
        json!({"op":"set","field":"meta.title","value":"Тест: # пример"}),
    ))
    .unwrap();
    doc.apply(command(json!({"op":"revision.append","value":{"date":"27.12.2026","author":"Автор","reviewer":"Проверил","description":"Текст"}}))).unwrap();
    let result = encode(&doc).unwrap();
    assert!(
        result.starts_with(
            &header
                .replace("'Было'", "\"Тест: # пример\"")
                .replace("0 # номер", "\"1\" # номер")
        )
    );
    assert!(!result.replace("\r\n", "").contains('\n'));
    assert_eq!(decode(&result).unwrap(), doc);
}

#[test]
fn ambiguous_yaml_alias_is_not_rewritten() {
    let mut doc =
        decode("---\ndoc_id: ST-001\ncustom: &label Test\ntitle: *label\n---\n## 1 Цель\n")
            .unwrap();
    doc.apply(command(
        json!({"op":"set","field":"meta.title","value":"Изменение"}),
    ))
    .unwrap();
    assert!(matches!(encode(&doc), Err(markdown::MarkdownError::Lossy)));
}

#[test]
fn repeated_obsidian_list_edits_preserve_unrelated_custom_fields() {
    for old in ["tags: [а, б]", "tags:\n- а\n- б"] {
        let mut doc = decode(&format!(
            "---\ndoc_id: ST-001\n{old}\ncustom: 001 # код\n---\n## 1 Цель\n"
        ))
        .unwrap();
        for next in [json!(["тест"]), json!([])] {
            doc.apply(command(
                json!({"op":"extra.set","field":"extra.tags","value":next}),
            ))
            .unwrap();
            let text = encode(&doc).unwrap();
            assert!(text.contains("custom: 001 # код"));
            doc = decode(&text).unwrap();
            assert_eq!(doc.field("extra.tags"), Some(next));
        }
    }
}

#[test]
fn editable_trailing_blocks_and_real_starter_content_roundtrip_in_every_form() {
    for kind in TYPES {
        let mut doc = Document::new(kind, "D-001").unwrap();
        for v in [
            json!({"op":"set","field":"body.primary_training","value":"Вводное\n\n1. Пример"}),
            json!({"op":"set","field":"body.recurrent_training","value":"Повторное"}),
            json!({"op":"set","field":"body.parent_document","value":"Code_007"}),
            json!({"op":"add","field":"body.related_documents","value":"ST_001"}),
            json!({"op":"add","field":"body.appendices","value":{"title":"Форма_А","body":"Текст перед таблицей"}}),
            json!({"op":"add","field":"body.appendices.tables","parent_id":"a1","value":{"title":"Исходное"}}),
            json!({"op":"edit","id":"a1.t1","value":{"title":"Контроль | 1","body":"| Номер | Дата |\n|---|---|\n| 1 | Пн |"}}),
            json!({"op":"add","field":"body.appendices","value":{"title":"Форма Б","tables":[{"title":"","body":"Подпись"}]}}),
        ] {
            doc.apply(command(v)).unwrap();
        }
        let text = encode(&doc).unwrap();
        assert!(text.contains("### Таблица 2: Название таблицы\n"));
        assert_eq!(decode(&text).unwrap(), doc);
        let mut reopened = decode(&text.replace("Таблица 1: ", "Таблица № 1:")).unwrap();
        assert_eq!(reopened, doc);
        reopened
            .apply(command(json!({"op":"remove","id":"a1"})))
            .unwrap();
        let saved = encode(&reopened).unwrap();
        assert!(!saved.contains("### Таблица 2"));
        assert!(saved.contains("### Таблица 1: Название таблицы\n\nПодпись"));
        assert_eq!(decode(&saved).unwrap(), reopened);
    }
}

#[test]
fn reference_empty_heading_and_captions_in_a_section_survive_edit() {
    let raw = "---\ndoc_id: PM-1\ndoc_type: PM\n---\n\n## 4\n\n### Таблица 1: Состав\n\nТекст\n\n### 4.1\n\n### Первичное обучение\n\nСодержание";
    let mut doc = decode(raw).unwrap();
    assert_eq!(doc.sections().len(), 2);
    assert_eq!(doc.sections()[0].title, "");
    assert!(doc.sections()[0].body.contains("Таблица 1"));
    assert!(doc.sections()[1].body.contains("Первичное обучение"));
    assert!(doc.snapshot().primary_training.is_empty());
    assert!(doc.snapshot().appendices.is_empty());
    doc.apply(command(
        json!({"op":"set","field":"body.scope","value":"Тест"}),
    ))
    .unwrap();
    assert_eq!(decode(&encode(&doc).unwrap()).unwrap(), doc);
}

#[test]
fn metadata_edits_preserve_body_bytes_after_recovery_and_migrate_only_touched_legacy_keys() {
    let body =
        "\r\n## 4 Раздел   \r\n\r\n\r\n### 4.1 Детали\r\n\r\n```mermaid\r\nA-->B\r\n```\r\n\r\n";
    let raw = format!(
        "\u{feff}---\r\ndocument_code: ST-10\r\ncustom: 007 # значение\r\ndocument_name: Было # заголовок\r\ndomain: отдел\r\napproved_by: Тест\r\n---\r\n{body}"
    );
    let baseline = decode(&raw).unwrap();
    let mut doc = baseline.clone();
    for (field, value) in [
        ("meta.title", "Стало"),
        ("meta.department", "Отдел"),
        ("meta.approver", "Утвердил"),
    ] {
        doc.apply(command(json!({"op":"set","field":field,"value":value})))
            .unwrap();
    }
    let text = encode(&doc).unwrap();
    assert!(text.contains("document_code: ST-10\r\ncustom: 007 # значение"));
    assert!(text.contains(
        "title: \"Стало\" # заголовок\r\ndepartment: \"Отдел\"\r\napprover: \"Утвердил\""
    ));
    assert!(text.ends_with(body));
    let recovered = Document::resume(doc.snapshot().clone(), Some(baseline)).unwrap();
    assert_eq!(encode(&recovered).unwrap(), text);
}

#[test]
fn imported_log_edits_rewrite_the_body_with_the_new_revision() {
    let mut doc = decode(REFERENCE).unwrap();
    doc.apply(command(json!({"op":"revision.append","value":{
        "date":"28.12.2026","author":"Автор","reviewer":"Проверил","description":"Новая запись"
    }})))
    .unwrap();
    let text = encode(&doc).unwrap();
    assert!(text.contains("Новая запись"));
    assert_eq!(decode(&text).unwrap(), doc);
}

#[test]
fn fresh_optional_fields_stay_empty_without_losing_imported_prompts() {
    let imported = decode(REFERENCE).unwrap();
    let data = imported.snapshot();
    assert!(!data.primary_training.is_empty());
    assert!(!data.recurrent_training.is_empty());
    assert_eq!(data.appendices.len(), 1);
    for kind in TYPES {
        let doc = Document::new(kind, "DOC-01").unwrap();
        let recovered = decode(&encode(&doc).unwrap()).unwrap();
        let data = recovered.snapshot();
        assert!(data.primary_training.is_empty() && data.recurrent_training.is_empty());
        assert!(data.parent_document.is_empty() && data.related_documents.is_empty());
        assert!(data.appendices.is_empty());
    }
}

#[test]
fn opaque_blocks_and_yaml_survive_combined_edit_but_zero_filled_pages_are_rejected() {
    let custom = "# Obsidian\nplugin: {order: [b, a], flag: true}\nserial: 0031 # номер";
    let block = "<!-- служебное -->\n\n:::custom\n[[Насос]]\n:::\n\n```vendor\n## 4.1 raw\n```";
    let raw = format!("---\ndoc_id: ST-015\n{custom}\n---\n\n## 4 Данные\n\n{block}\n");
    let mut doc = decode(&raw).unwrap();
    doc.apply(command(
        json!({"op":"set", "field":"meta.title", "value":"Правка"}),
    ))
    .unwrap();
    doc.apply(command(json!({"op":"add", "field":"body.sections", "parent_id":"s4", "value":{"title":"Сверка","body":"Новый узел"}}))).unwrap();
    let saved = encode(&doc).unwrap();
    assert!(saved.contains(custom));
    assert!(saved.contains(block));
    assert_eq!(decode(&saved).unwrap(), doc);
    assert!(decode(&raw.replace("Насос", "Нас\0ос")).is_err());
    assert!(decode(&raw.replace("## 4 Данные", "## 7.1 Пропуск")).is_err());
}

#[test]
fn iso_and_localized_log_dates_compare_without_touching_user_spelling() {
    let append = |date| {
        command(json!({"op":"revision.append","value":{
            "date":date,"author":"Новый автор","reviewer":"Эксперт","description":"Согласовано"
        }}))
    };
    for (header, row) in [
        ("2024-02-29", "29.02.2024"),
        ("2024-02-29", "2024-02-29"),
        ("29.02.2024", "2024-02-29"),
    ] {
        let raw = REFERENCE
            .replacen("27.12.2026", header, 1)
            .replace("| 27.12.2026 |", &format!("| {row} |"));
        let mut doc = decode(&raw).unwrap();
        assert_eq!(doc.meta("effective_date"), header);
        assert_eq!(doc.change_log()[0].date, row);
        assert!(!doc.missing().contains(&"body.change_log"));
        assert_eq!(encode(&doc).unwrap(), raw);
        assert!(doc.apply(append("2025-02-29")).is_err());
        assert_eq!(encode(&doc).unwrap(), raw);
        doc.apply(append("2026-03-01")).unwrap();
        let reread = decode(&encode(&doc).unwrap()).unwrap();
        assert_eq!(reread.change_log()[0].date, row);
        assert_eq!(reread.change_log()[1].date, "2026-03-01");
        assert_eq!(reread.meta("effective_date"), "2026-03-01");
    }
    let raw = REFERENCE.replacen("27.12.2026", "2026-12-28", 1);
    let mut doc = decode(&raw).unwrap();
    assert!(doc.missing().contains(&"body.change_log"));
    assert!(doc.apply(append("2026-12-29")).is_err());
    assert_eq!(encode(&doc).unwrap(), raw);
}

#[test]
fn revision_breaks_and_multiline_footer_survive_repeated_saves() {
    let mut doc = Document::new("ST", "ST-033").unwrap();
    let first = "Раздел 4 | 5\r\n\r\nПуть C:\\new\\dir, <br> и \\<br>";
    doc.apply(command(json!({"op":"revision.append","value":{
        "date":"29.12.2026","author":"Автор","reviewer":"Эксперт","description":first
    }})))
    .unwrap();
    let second = "Изменение\n\nОснование\\\nЛиния \\| 2\rКонец\n";
    for (i, footer) in ["Первая\n\nВторая", "Печать\nКопия", "Снова строка"]
        .into_iter()
        .enumerate()
    {
        doc.apply(command(
            json!({"op":"set","field":"meta.footer_text","value":footer}),
        ))
        .unwrap();
        if i == 1 {
            doc.apply(command(
                json!({"op":"revision.edit","revision":"1","value":{"description":second}}),
            ))
            .unwrap();
        }
        let text = encode(&doc).unwrap();
        let data = text
            .lines()
            .find(|line| line.starts_with("| 29.12.2026"))
            .unwrap();
        if i == 0 {
            assert!(
                data.ends_with(
                    r"Раздел 4 \| 5\<cr>\<br>\<cr>\<br>Путь C:\\new\\dir, <br> и \\<br> |"
                )
            );
        }
        let read = decode(&text).unwrap();
        assert_eq!(read, doc);
        assert_eq!(
            read.change_log()[0].description,
            if i == 0 { first } else { second }
        );
        assert_eq!(read.meta("footer_text"), footer);
        assert!(!read.missing().contains(&"body.change_log"));
        doc = read;
    }
}

#[test]
fn replacing_a_block_footer_keeps_comments_and_the_original_line_endings() {
    for eol in ["\n", "\r\n"] {
        let raw = "---\ndoc_id: ST-033\nfooter_text: |- # печать\n  До\n  правки\ncustom: 007 # данные\n---\n\n## 1 Цель\n".replace('\n', eol);
        let mut doc = decode(&raw).unwrap();
        assert_eq!(doc.meta("footer_text"), "До\nправки");
        doc.apply(command(
            json!({"op":"set","field":"meta.footer_text","value":"После\nправки"}),
        ))
        .unwrap();
        let new = encode(&doc).unwrap();
        assert_eq!(
            new,
            raw.replace(
                &format!("|- # печать{eol}  До{eol}  правки"),
                r#""После\nправки" # печать"#
            )
        );
    }
}
