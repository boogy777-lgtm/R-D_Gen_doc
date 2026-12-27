use document_core::{ChangeSet, Command, Direction, Document, DomainError, Section};
use serde_json::{Value, json};

fn tree() -> Document {
    let mut snapshot = Document::new("ST", "ST-1").unwrap().snapshot().clone();
    snapshot.sections = ["4", "4.1", "4.1.1", "4.2", "4.2.1", "4.3", "5", "5.1", "6"]
        .into_iter()
        .map(|n| Section::numbered(n.into(), n.into(), format!("Body {n}")))
        .collect();
    Document::restore(snapshot, Some("raw")).unwrap()
}

fn run(doc: &mut Document, command: Value) -> Result<ChangeSet, DomainError> {
    doc.apply(serde_json::from_value(command).unwrap())
}

fn check(doc: &Document, titles: &[&str]) {
    assert_eq!(
        doc.sections()
            .iter()
            .map(|s| s.title.as_str())
            .collect::<Vec<_>>(),
        titles
    );
    for s in doc.sections() {
        assert_eq!(s.body, format!("Body {}", s.title));
    }
    Document::restore(doc.snapshot().clone(), None).unwrap();
    assert!(doc.original().is_none());
}

#[test]
fn cut_and_insert_subtrees_rebase_siblings_and_descendants() {
    let mut doc = tree();
    let moved = run(
        &mut doc,
        json!({"op":"move","id":"s4.2","direction":"outdent"}),
    )
    .unwrap();
    assert_eq!(moved.id.as_deref(), Some("s5"));
    assert_eq!(moved.after("s4.2.1").as_deref(), Some("s5.1"));
    assert_eq!(moved.after("s4.3").as_deref(), Some("s4.2"));
    assert_eq!(moved.after("s5.1").as_deref(), Some("s6.1"));
    check(
        &doc,
        &["4", "4.1", "4.1.1", "4.3", "4.2", "4.2.1", "5", "5.1", "6"],
    );
    let moved = run(
        &mut doc,
        json!({"op":"move","id":"s5","direction":"indent"}),
    )
    .unwrap();
    assert_eq!(moved.id.as_deref(), Some("s4.3"));
    assert_eq!(moved.after("s6.1").as_deref(), Some("s5.1"));
    let moved = run(&mut doc, json!({"op":"move","id":"s4.3","direction":"up"})).unwrap();
    assert_eq!(moved.after("s4.2").as_deref(), Some("s4.3"));
    assert_eq!(doc, tree());
    let moved = run(&mut doc, json!({"op":"move","id":"s4","direction":"down"})).unwrap();
    assert_eq!(moved.after("s4.2.1").as_deref(), Some("s5.2.1"));
    check(
        &doc,
        &["5", "5.1", "4", "4.1", "4.1.1", "4.2", "4.2.1", "4.3", "6"],
    );
    let removed = run(&mut doc, json!({"op":"remove","id":"s5.1"})).unwrap();
    assert_eq!(removed.after("s5.1.1"), None);
    assert_eq!(removed.after("s5.2.1").as_deref(), Some("s5.1.1"));
    assert_eq!(removed.after("s5.10").as_deref(), Some("s5.9"));
    check(&doc, &["5", "5.1", "4", "4.2", "4.2.1", "4.3", "6"]);
    run(&mut doc, json!({"op":"remove","id":"s4"})).unwrap();
    check(&doc, &["4", "4.2", "4.2.1", "4.3", "6"]);
}

#[test]
fn every_move_checks_availability_and_preserves_a_valid_preorder() {
    let mut doc = tree();
    let mut seed = 59u32;
    for _ in 0..400 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let id = doc.sections()[(seed >> 8) as usize % doc.sections().len()]
            .id
            .clone();
        let direction = [
            Direction::Up,
            Direction::Down,
            Direction::Indent,
            Direction::Outdent,
        ][(seed >> 30) as usize];
        let before = doc.clone();
        let available = doc.can_move(&id, direction);
        let result = doc.apply(Command::Move { id, direction });
        assert_eq!(result.is_ok(), available);
        if let Ok(change) = result {
            Document::restore(doc.snapshot().clone(), None).unwrap();
            for node in before.sections() {
                let current = doc
                    .sections()
                    .iter()
                    .find(|s| s.title == node.title)
                    .unwrap();
                assert_eq!(Some(current.id.clone()), change.after(&node.id));
            }
        } else {
            assert_eq!(doc, before);
        }
    }
}

#[test]
fn boundary_depth_and_bad_node_fail_without_touching_input() {
    let mut data = tree().snapshot().clone();
    data.sections = ["4", "5", "5.1", "5.1.1", "5.1.1.1", "5.1.1.1.1"]
        .into_iter()
        .map(|n| Section::numbered(n.into(), n.into(), n.into()))
        .collect();
    let mut doc = Document::restore(data, Some("base")).unwrap();
    let before = doc.clone();
    assert_eq!(
        run(
            &mut doc,
            json!({"op":"move","id":"s5","direction":"indent"})
        ),
        Err(DomainError::Depth)
    );
    for (id, dir) in [
        ("s4", "up"),
        ("s4", "outdent"),
        ("s5", "down"),
        ("s5.1", "indent"),
        ("s5.1", "up"),
        ("s5.01", "up"),
        ("l0", "down"),
    ] {
        assert!(run(&mut doc, json!({"op":"move","id":id,"direction":dir})).is_err());
    }
    assert!(run(&mut doc, json!({"op":"remove","id":"s5."})).is_err());
    assert_eq!(before, doc);
    assert_eq!(doc.original(), Some("base"));
}

#[test]
fn moving_an_appendix_keeps_tables_with_it_and_updates_global_numbers() {
    let mut doc = tree();
    for title in ["A", "B"] {
        run(&mut doc,json!({"op":"add","field":"body.appendices","value":{"title":title,"tables":[{"title":title},{"title":"next"}]}})).unwrap();
        run(
            &mut doc,
            json!({"op":"add","field":"body.related_documents","value":title}),
        )
        .unwrap();
        run(
            &mut doc,
            json!({"op":"add","field":"body.terms","value":{"term":title,"definition":"test"}}),
        )
        .unwrap();
    }
    for (from, to) in [("a1", "a2"), ("a2.t1", "a2.t2"), ("l1", "l2"), ("t1", "t2")] {
        let c = run(&mut doc, json!({"op":"move","id":from,"direction":"down"})).unwrap();
        assert_eq!(c.after(from).as_deref(), Some(to));
        assert_eq!(c.after(to).as_deref(), Some(from));
        assert!(!doc.can_move(to, Direction::Down));
        assert!(!doc.can_move(to, Direction::Indent));
        if from == "a1" {
            assert_eq!(c.after("a1.t1").as_deref(), Some("a2.t1"));
        }
    }
    assert_eq!(doc.snapshot().appendices[1].tables[1].title, "A");
    assert_eq!(doc.table_number(1, 1), Some(4));
    assert_eq!(doc.terms()[1].term, "A");
    assert_eq!(doc.snapshot().related_documents[1], "A");
}
