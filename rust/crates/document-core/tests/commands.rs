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
