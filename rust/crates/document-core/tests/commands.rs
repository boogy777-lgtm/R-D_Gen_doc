use document_core::{Command, Document, DomainError};
use serde_json::{Value, json};

fn op(v: Value) -> Command {
    serde_json::from_value(v).unwrap()
}

#[test]
fn permissions_and_types_guard_state() {
    assert_eq!(Document::new("other", "A"), Err(DomainError::UnknownType));
    let mut doc = Document::new("ST", "A").unwrap();
    let before = doc.clone();
    for invalid in [
        json!({"op":"set","field":"meta.author","value":"forbidden"}),
        json!({"op":"set","field":"meta.doc_type","value":"BP"}),
        json!({"op":"set","field":"meta.division_enabled","value":"false"}),
        json!({"op":"set","field":"body.unknown","value":"x"}),
        json!({"op":"extra.set","field":"extra.title","value":["X"]}),
        json!({"op":"add","field":"body.terms","value":{"term":"A","definition":"B","other":1}}),
    ] {
        assert!(doc.apply(op(invalid)).is_err());
        assert_eq!(doc, before);
    }
    doc.apply(op(
        json!({"op":"extra.set","field":"extra.tags","value":["пример"]}),
    ))
    .unwrap();
    assert_eq!(doc.field("extra.tags"), Some(json!(["пример"])));
    doc.apply(op(
        json!({"op":"set","field":"body.purpose","value":"Опишите цель документа"}),
    ))
    .unwrap();
    assert!(doc.missing().contains(&"body.purpose"));
}

#[test]
fn preorder_sibling_and_five_levels() {
    let mut doc = Document::new("ST", "A").unwrap();
    let child = |id: &str| {
        op(json!({"op":"add","field":"body.sections","parent_id":id,"value":{"title":"Заголовок"}}))
    };
    let mut id = "s4".to_owned();
    for _ in 1..5 {
        id = doc.apply(child(&id)).unwrap().id.unwrap();
    }
    assert_eq!(id, "s4.1.1.1.1");
    assert_eq!(doc.apply(child(&id)), Err(DomainError::Depth));
    assert_eq!(doc.apply(child("s4")).unwrap().id.as_deref(), Some("s4.2"));
    doc.apply(op(json!({"op":"edit","id":"s5","value":{"body":"Текст"}})))
        .unwrap();
    assert_eq!(doc.sections()[6].body, "Текст");
    assert_eq!(doc.sections()[6].number, "5");
}

#[test]
fn revisions_preserve_history_and_reject_bad_dates_and_conflicts() {
    let mut doc = Document::new("ST", "A").unwrap();
    let append = |date: &str, author: &str| {
        op(
            json!({"op":"revision.append","value":{"author":author,"date":date,"reviewer":"Р","description":"Д"}}),
        )
    };
    assert!(doc.apply(append("31.02.2026", "А")).is_err());
    assert_eq!(doc.revision(), "0");
    doc.apply(append("02.03.2026", "А")).unwrap();
    doc.apply(append("03.03.2026", "Б")).unwrap();
    assert_eq!(doc.revision(), "2");
    assert_eq!(doc.meta("effective_date"), "03.03.2026");
    assert_eq!(doc.meta("author"), "Б");
    assert!(
        doc.apply(op(
            json!({"op":"edit","id":"revision.1","value":{"description":"changed"}})
        ))
        .is_err()
    );
    assert_eq!(doc.change_log()[0].author, "А");
    assert_eq!(doc.change_log()[0].description, "Д");

    let mut data = doc.snapshot().clone();
    data.metadata.insert("revision".into(), "9".into());
    let mut conflict = Document::restore(data, None).unwrap();
    assert_eq!(
        conflict.apply(append("05.03.2026", "В")),
        Err(DomainError::RevisionDecision)
    );
    assert!(conflict.missing().contains(&"body.change_log"));
}

#[test]
fn edit_remove_and_renumber_collections_without_touching_the_log() {
    use document_core::NodeId;
    let mut doc = Document::new("BP", "BP-42").unwrap();
    let mut apply = |v| doc.apply(op(v)).unwrap().id.unwrap();
    assert_eq!(
        apply(json!({"op":"add","field":"body.terms","value":{"term":"A","definition":"B"}})),
        "t1"
    );
    assert_eq!(
        apply(json!({"op":"add","field":"body.related_documents","value":"PM-1"})),
        "l1"
    );
    apply(json!({"op":"edit","id":"t1","value":{"definition":"Слово"}}));
    apply(json!({"op":"edit","id":"l1","value":"Code-1"}));
    for n in 1..=2 {
        let id = apply(
            json!({"op":"add","field":"body.appendices","value":{"title":format!("Форма {n}"),"tables":[{"title":"Первая"}]}}),
        );
        assert_eq!(id, format!("a{n}"));
        let table = apply(
            json!({"op":"add","field":"body.appendices.tables","parent_id":id,"value":{"title":"Вторая"}}),
        );
        assert_eq!(table, format!("a{n}.t2"));
        assert_eq!(table.parse::<NodeId>().unwrap(), NodeId::Table(n - 1, 1));
    }
    apply(json!({"op":"edit","id":"a2","value":{"title":"Реестр"}}));
    apply(json!({"op":"edit","id":"a2.t2","value":{"body":"Данные"}}));
    assert_eq!(doc.snapshot().related_documents, ["Code-1"]);
    assert_eq!(doc.terms()[0].term, "A");
    assert_eq!(doc.terms()[0].definition, "Слово");
    assert_eq!(doc.table_number(1, 1), Some(4));
    assert_eq!(doc.table_number(1, 2), None);
    assert_eq!(doc.table_number(2, 0), None);
    for id in ["t1", "l1", "a1", "a1.t1"] {
        doc.apply(op(json!({"op":"remove","id":id}))).unwrap();
    }
    assert!(doc.terms().is_empty());
    assert!(doc.snapshot().related_documents.is_empty());
    assert_eq!(doc.table_number(0, 0), Some(1));
    let app = &doc.snapshot().appendices[0];
    assert_eq!(app.title, "Реестр");
    assert_eq!(app.tables[0].title, "Вторая");
    assert_eq!(app.tables[0].body, "Данные");
    assert!(doc.change_log().is_empty());
}

#[test]
fn clearing_existing_rows_is_local_and_keeps_unfinished_fields_visible() {
    let mut doc = Document::new("ST", "ST-1").unwrap();
    doc.apply(op(json!({"op":"edit","id":"s4","value":{"body":"Текст"}})))
        .unwrap();
    let initial = doc.missing();
    for (field, value) in [
        ("body.terms", json!({"term":"ЛРИ","definition":"Лист"})),
        ("body.related_documents", json!("ST-2")),
        ("body.appendices", json!({"title":"Акт"})),
    ] {
        assert!(!initial.contains(&field));
        doc.apply(op(json!({"op":"add","field":field,"value":value})))
            .unwrap();
    }
    assert_eq!(doc.missing(), initial);
    for (id, field, key) in [
        ("s5", "body.sections", "title"),
        ("a1", "body.appendices", "title"),
        ("t1", "body.terms", "term"),
        ("t1", "body.terms", "definition"),
        ("l1", "body.related_documents", ""),
    ] {
        let mut edit = Document::restore(doc.snapshot().clone(), Some("source")).unwrap();
        let change = |text: &str| {
            let value = if key.is_empty() {
                json!(text)
            } else {
                json!({(key): text})
            };
            op(json!({"op":"edit","id":id,"value":value}))
        };
        assert!(edit.apply(change("")).is_err());
        assert!(edit.apply_form(change(" ")).is_err());
        assert!(edit.apply_form(change("A\nB")).is_err());
        assert_eq!(edit.original(), Some("source"));
        assert_eq!(edit.apply_form(change("")).unwrap().field, field);
        assert!(!edit.original_body_is_current());
        assert_eq!(edit.imported_source(), Some(("source", false)));
        assert!(edit.missing().contains(&field));
        edit.apply_form(change("Значение")).unwrap();
        assert_eq!(edit.missing(), initial);
    }
    assert!(
        doc.apply_form(op(
            json!({"op":"add","field":"body.related_documents","value":""})
        ))
        .is_err()
    );
}

#[test]
fn a_cleared_revision_must_be_completed_before_it_becomes_history() {
    let row =
        json!({"date":"03.02.2026","author":"Автор","reviewer":"Эксперт","description":"Данные"});
    let append = || op(json!({"op":"revision.append","value":row}));
    let mut doc = Document::new("ST", "ST-1").unwrap();
    doc.apply(append()).unwrap();
    doc.apply(append()).unwrap();
    let patch = |rev: &str, key: &str, text: &str| {
        op(json!({"op":"revision.edit","revision":rev,"value":{(key):text}}))
    };
    for key in ["author", "reviewer", "description"] {
        let mut edit = Document::restore(doc.snapshot().clone(), Some("source")).unwrap();
        assert!(edit.apply_form(patch("1", key, "")).is_err());
        assert!(edit.apply_form(patch("2", key, " ")).is_err());
        assert!(edit.apply(patch("2", key, "")).is_err());
        assert_eq!(edit.original(), Some("source"));
        edit.apply_form(patch("2", key, "")).unwrap();
        assert!(!edit.original_body_is_current());
        assert_eq!(edit.imported_source(), Some(("source", true)));
        assert_eq!(edit.meta("author").is_empty(), key == "author");
        assert!(edit.missing().contains(&"body.change_log"));
        assert!(edit.apply(append()).is_err());
        assert!(
            edit.apply_form(op(
                json!({"op":"revision.register","revision":"3","value":row})
            ))
            .is_err()
        );
        edit.apply_form(patch("2", key, row[key].as_str().unwrap()))
            .unwrap();
        assert_eq!(edit, doc);
        edit.apply_form(append()).unwrap();
        assert_eq!(edit.revision(), "3");
    }
}

#[test]
fn malformed_collection_operations_are_atomic() {
    let mut doc = Document::new("WM", "WM-3").unwrap();
    doc.apply(op(json!({"op":"add","field":"body.appendices","value":{"title":"Форма","tables":[{"title":"Таблица"}]}}))).unwrap();
    let before = doc.clone();
    for invalid in [
        json!({"op":"add","field":"body.appendices.tables","value":{"title":"Нет приложения"}}),
        json!({"op":"add","field":"body.appendices.tables","parent_id":"a1.t1","value":{"title":"Вложение"}}),
        json!({"op":"add","field":"body.appendices.tables","parent_id":"a2","value":{"title":"Нет родителя"}}),
        json!({"op":"set","field":"body.parent_document","value":"A\nB"}),
        json!({"op":"edit","id":"a1","value":{"title":"Другая","tables":[]}}),
        json!({"op":"edit","id":"a1.t1","value":{"title":"A\nB","body":"Часть правки"}}),
        json!({"op":"edit","id":"a1.t1","value":{}}),
        json!({"op":"edit","id":"a1.t1","value":{"title":null,"body":"Подмена"}}),
        json!({"op":"edit","id":"a1.t1","value":["Новый заголовок","Подмена"]}),
        json!({"op":"edit","id":"a01","value":{"title":"Другая"}}),
        json!({"op":"remove","id":"a0"}),
        json!({"op":"remove","id":"a+1"}),
        json!({"op":"remove","id":"a1.t0"}),
        json!({"op":"remove","id":"a1.t2"}),
        json!({"op":"remove","id":"a1.t1.t1"}),
        json!({"op":"remove","id":"a999999999999999999999999"}),
        json!({"op":"remove","id":"revision.1"}),
    ] {
        assert!(doc.apply(op(invalid.clone())).is_err(), "{invalid}");
        assert_eq!(doc, before);
    }
}

#[test]
fn only_last_revision_can_change_and_deleting_it_restores_header() {
    let mut doc = Document::new("ST", "A").unwrap();
    let append = |date: &str, author: &str| {
        op(
            json!({"op":"revision.append","value":{"date":date,"author":author,"description":"Описание","reviewer":"Р"}}),
        )
    };
    doc.apply(append("01.01.2026", "Первый")).unwrap();
    let first = doc.clone();
    doc.apply(append("03.02.2026", "Второй")).unwrap();
    let before = doc.clone();
    for bad in [
        json!({"op":"revision.edit","revision":"1","value":{"description":"Другое"}}),
        json!({"op":"revision.remove","revision":"1"}),
        json!({"op":"revision.edit","revision":"2","value":{}}),
        json!({"op":"revision.edit","revision":"2","value":{"author":"Третий","reviewer":" "}}),
        json!({"op":"revision.edit","revision":"2","value":{"description":" \n "}}),
        json!({"op":"revision.edit","revision":"2","value":{"author":"А\nБ"}}),
        json!({"op":"revision.edit","revision":"2","value":{"reviewer":"А\rБ"}}),
    ] {
        assert!(doc.apply(op(bad)).is_err());
        assert_eq!(doc, before);
    }
    for value in [
        json!({"date":"новая"}),
        json!({"revision":"9"}),
        json!({"author":null}),
        json!(["X", "Y", "Z"]),
    ] {
        assert!(
            serde_json::from_value::<Command>(
                json!({"op":"revision.edit","revision":"2","value":value})
            )
            .is_err()
        );
    }
    doc.apply(op(json!({"op":"revision.edit","revision":"2","value":{"author":"Третий","description":"A\nB"}}))).unwrap();
    assert_eq!(doc.meta("author"), "Третий");
    assert_eq!(doc.change_log()[1].description, "A\nB");
    assert_eq!(doc.change_log()[1].reviewer, "Р");
    assert_eq!(doc.change_log()[0], first.change_log()[0]);
    assert!(!doc.missing().contains(&"body.change_log"));
    doc.apply(op(json!({"op":"revision.remove","revision":"2"})))
        .unwrap();
    assert_eq!(doc, first);
    doc.apply(op(json!({"op":"revision.remove","revision":"1"})))
        .unwrap();
    assert_eq!(doc, Document::new("ST", "A").unwrap());
    assert!(doc.missing().contains(&"body.change_log"));
    doc.apply(append("05.02.2026", "Автор")).unwrap();
    assert_eq!(doc.revision(), "1");
}

#[test]
fn explicit_revision_and_draft_code_preserve_previous_versions() {
    let mut doc = Document::new("ST", "ST-001").unwrap();
    let code = json!({"op":"document.code","previous":"ST-001","value":"ST-123"});
    doc.apply(op(code.clone())).unwrap();
    assert!(doc.apply(op(code.clone())).is_err());
    let register = |rev: &str, date: &str| {
        op(
            json!({"op":"revision.register","revision":rev,"value":{"date":date,"author":"Автор","reviewer":"Эксперт","description":"Дополнение"}}),
        )
    };
    doc.apply(register("4", "16.12.2026")).unwrap();
    let before = doc.clone();
    for invalid in [
        register("3", "17.12.2026"),
        register("4", "18.12.2026"),
        register("7", "31.02.2026"),
    ] {
        assert!(doc.apply(invalid).is_err());
        assert_eq!(doc, before);
    }
    doc.apply(register("7", "19.12.2026")).unwrap();
    assert_eq!(doc.change_log()[0], before.change_log()[0]);
    assert_eq!(doc.meta("revision"), "7");
    assert_eq!(doc.meta("effective_date"), "19.12.2026");
    let mut saved = Document::restore(doc.snapshot().clone(), Some("original")).unwrap();
    assert!(
        saved
            .apply(op(
                json!({"op":"document.code","previous":"ST-123","value":"ST-345"})
            ))
            .is_err()
    );
    assert_eq!(saved, doc);
}
