//! Project blank fields onto a copy for Markdown. Only recorded substitutions
//! can be undone: a real title, document code or name can equal a hint.
use document_core::{Appendix, Revision, Section, Snapshot, Term, catalog, field_hint};
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) type Hints = BTreeMap<String, String>;

pub(super) fn project(data: &mut Snapshot, hints: &mut Hints, metadata: bool, body: bool) {
    // Keep markers only for the part of the original file copied verbatim.
    hints.retain(|key, _| {
        if key.starts_with("meta.") {
            !metadata
        } else {
            !body
        }
    });
    let mut pass = Pass::Project(hints);
    if metadata {
        pass.metadata(data);
    }
    if body {
        pass.body(data);
    }
}

pub(super) fn restore(data: &mut Snapshot, hints: &Hints) {
    if !hints.is_empty() {
        let mut pass = Pass::Restore(hints);
        pass.metadata(data);
        pass.body(data);
    }
}

enum Pass<'a> {
    Project(&'a mut Hints),
    Restore(&'a Hints),
}

impl Pass<'_> {
    fn field(&mut self, key: impl ToString, value: &mut String, spec: &str) {
        let hint = field_hint(spec);
        if hint.is_empty() {
            return;
        }
        match self {
            Self::Project(hints) if value.trim().is_empty() => {
                hints.insert(key.to_string(), std::mem::replace(value, hint.into()));
            }
            Self::Restore(hints) if value == hint => {
                if let Some(blank) = hints.get(&key.to_string()).filter(|s| s.trim().is_empty()) {
                    value.clone_from(blank);
                }
            }
            _ => {}
        }
    }

    fn metadata(&mut self, data: &mut Snapshot) {
        for spec in catalog() {
            if let Some(key) = spec.key.strip_prefix("meta.")
                && let Some(Value::String(value)) = data.metadata.get_mut(key)
            {
                self.field(spec.key, value, spec.key);
            }
        }
    }

    // An empty collection has one example row on paper. Restore each field
    // independently, so a partially completed example survives external edits.
    fn rows<T: Eq>(
        &mut self,
        key: &str,
        rows: &mut Vec<T>,
        blank: impl Fn() -> T,
        mut visit: impl FnMut(&mut Self, usize, &mut T, bool),
    ) {
        let example = match self {
            Self::Project(hints) if rows.is_empty() => {
                hints.insert(key.to_owned(), String::new());
                rows.push(blank());
                true
            }
            Self::Restore(hints) => hints.get(key).is_some_and(String::is_empty),
            _ => false,
        };
        for (i, row) in rows.iter_mut().enumerate() {
            visit(self, i + 1, row, example && i == 0);
        }
        if example && matches!(self, Self::Restore(_))
            && rows.first().is_some_and(|row| row == &blank())
            // Removing a root with other sections could orphan its children.
            && (rows.len() == 1 || key != "body.sections")
        {
            rows.remove(0);
        }
    }

    fn body(&mut self, d: &mut Snapshot) {
        for (key, value) in [
            ("body.purpose", &mut d.purpose),
            ("body.scope", &mut d.scope),
            ("body.primary_training", &mut d.primary_training),
            ("body.recurrent_training", &mut d.recurrent_training),
            ("body.parent_document", &mut d.parent_document),
        ] {
            self.field(key, value, key);
        }
        self.rows(
            "body.terms",
            &mut d.terms,
            Term::default,
            |pass, i, t, example| {
                pass.field(
                    format_args!("t{i}.term"),
                    &mut t.term,
                    if example { "body.terms" } else { "term" },
                );
                pass.field(
                    format_args!("t{i}.definition"),
                    &mut t.definition,
                    if example { "body.terms" } else { "definition" },
                );
            },
        );
        self.rows(
            "body.sections",
            &mut d.sections,
            || Section::numbered("4".into(), String::new(), String::new()),
            |pass, _, s, example| {
                pass.field(
                    format_args!("{}.title", s.id),
                    &mut s.title,
                    if example {
                        "body.sections"
                    } else {
                        "section.title"
                    },
                );
                pass.field(format_args!("{}.body", s.id), &mut s.body, "body.sections");
            },
        );
        self.rows(
            "body.related_documents",
            &mut d.related_documents,
            String::new,
            |pass, i, link, _| {
                pass.field(format_args!("l{i}.value"), link, "body.related_documents");
            },
        );
        self.rows(
            "body.change_log",
            &mut d.change_log,
            || Revision {
                revision: String::new(),
                date: String::new(),
                author: String::new(),
                reviewer: String::new(),
                description: String::new(),
            },
            |pass, i, row, example| {
                for (field, value) in [
                    ("date", &mut row.date),
                    ("number", &mut row.revision),
                    ("author", &mut row.author),
                    ("reviewer", &mut row.reviewer),
                    ("description", &mut row.description),
                ] {
                    let spec = if example && field == "description" {
                        "body.change_log"
                    } else {
                        field
                    };
                    pass.field(format_args!("r{i}.{field}"), value, spec);
                }
            },
        );
        self.rows(
            "body.appendices",
            &mut d.appendices,
            Appendix::default,
            |pass, i, a, example| {
                pass.field(format_args!("a{i}.title"), &mut a.title, "body.appendices");
                pass.field(
                    format_args!("a{i}.body"),
                    &mut a.body,
                    if example {
                        "body.appendices"
                    } else {
                        "appendix.body"
                    },
                );
                for (j, t) in a.tables.iter_mut().enumerate() {
                    let n = j + 1;
                    pass.field(format_args!("a{i}.t{n}.title"), &mut t.title, "table.title");
                    pass.field(format_args!("a{i}.t{n}.body"), &mut t.body, "table.body");
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use document_core::Content;

    #[test]
    fn blank_cells_roundtrip_without_erasing_literal_hints_or_trusting_injected_values() {
        let mut data = Snapshot::with_defaults();
        data.metadata.insert("title".into(), " \t".into());
        data.parent_document = field_hint("body.parent_document").into();
        data.appendices.push(Appendix {
            tables: vec![Content::default()],
            ..Default::default()
        });
        let original = data.clone();
        let mut hints = Hints::new();
        project(&mut data, &mut hints, true, true);
        assert_eq!(hints["meta.title"], " \t");
        assert!(!hints.contains_key("body.parent_document"));
        assert_eq!(data.appendices[0].tables[0].body, field_hint("table.body"));
        assert_eq!(data.change_log[0].author, "ФИО");
        assert_eq!(data.change_log[0].reviewer, "ФИО");
        hints.insert("body.parent_document".into(), "замена".into());
        restore(&mut data, &hints);
        assert_eq!(data, original);
    }

    #[test]
    fn partial_edits_to_example_rows_preserve_only_entered_values() {
        let mut data = Snapshot::default();
        let mut hints = Hints::new();
        project(&mut data, &mut hints, false, true);
        data.change_log[0].date = "уточнить".into();
        data.change_log[0].revision = "А".into();
        data.change_log[0].reviewer = "Петров П. П.".into();
        data.terms[0].term = "ЛРИ".into();
        data.sections[0].title = "Проверка".into();
        data.appendices[0].title = "Протокол".into();
        data.related_documents.push("СТ-001".into());
        restore(&mut data, &hints);
        let row = &data.change_log[0];
        assert_eq!(row.date, "уточнить");
        assert_eq!(row.revision, "А");
        assert_eq!(row.reviewer, "Петров П. П.");
        assert!(row.author.is_empty() && row.description.is_empty());
        assert_eq!(data.terms[0].term, "ЛРИ");
        assert!(data.terms[0].definition.is_empty());
        assert_eq!(data.sections[0].title, "Проверка");
        assert!(data.sections[0].body.is_empty());
        assert_eq!(data.appendices[0].title, "Протокол");
        assert!(data.appendices[0].body.is_empty() && data.appendices[0].tables.is_empty());
        assert_eq!(data.related_documents, ["СТ-001"]);
    }
}
