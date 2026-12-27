use crate::{MarkdownError as Error, syntax::*};
use document_core::{
    Appendix, Content, Document, FieldKind, Revision, Section, Snapshot, Term, catalog,
};
use pulldown_cmark::{Event, Parser, Tag};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub fn decode(raw: &str) -> Result<Document, Error> {
    let normalized = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let (yaml, rest) = normalized
        .strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---\n"))
        .ok_or(Error::Yaml)?;
    let mut data = Snapshot::with_defaults();
    read_yaml(yaml, &mut data)?;
    parse_body(rest, &mut data)?;
    Ok(Document::restore(data, Some(raw))?)
}

// Ask the YAML deserializer for the declared scalar type. Deserializing
// metadata through Value alone would turn revision 3.10 into 3.1.
struct FrontMatter(BTreeMap<String, Value>);

impl<'de> serde::Deserialize<'de> for FrontMatter {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = FrontMatter;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a mapping of document metadata")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<FrontMatter, A::Error> {
                let mut fields = BTreeMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    let canonical = match key.as_str() {
                        "document_code" => "doc_id",
                        "document_name" => "title",
                        "approved_by" => "approver",
                        "date_approved" => "effective_date",
                        "domain" => "department",
                        k => k,
                    };
                    let kind = catalog()
                        .iter()
                        .find(|f| f.key.strip_prefix("meta.") == Some(canonical))
                        .map(|f| f.kind);
                    let value = match kind {
                        Some(FieldKind::Text) => {
                            let v = map.next_value::<Option<String>>()?.unwrap_or_default();
                            if key == "domain" && !v.is_empty() {
                                format!("Бывший домен: {v}").into()
                            } else {
                                v.into()
                            }
                        }
                        Some(FieldKind::Boolean) => map.next_value::<bool>()?.into(),
                        _ => map.next_value::<Value>()?,
                    };
                    if fields.insert(canonical.to_owned(), value).is_some() {
                        return Err(serde::de::Error::custom("duplicate field"));
                    }
                }
                Ok(FrontMatter(fields))
            }
        }
        deserializer.deserialize_map(Visitor)
    }
}

pub(crate) fn read_yaml(yaml: &str, data: &mut Snapshot) -> Result<(), Error> {
    let FrontMatter(fields) = serde_saphyr::from_str(yaml).map_err(|_| Error::Yaml)?;
    if fields.contains_key("basis_card") || fields.contains_key("version") {
        return Err(Error::Legacy);
    }
    data.metadata.extend(fields);
    Ok(())
}

fn numbered(header: &str) -> Option<(&str, &str)> {
    let trimmed = header.trim_start_matches('#');
    let level = header.len() - trimmed.len();
    let (number, title) = trimmed.strip_prefix(' ')?.split_once(' ')?;
    if !number
        .split('.')
        .all(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    if level != 2 && level != number.split('.').count() + 1 {
        return None;
    }
    Some((number, title))
}

fn boundary(line: &str) -> bool {
    matches!(
        line,
        PURPOSE
            | SCOPE
            | TERMS
            | TRAINING
            | PRIMARY
            | RECURRENT
            | REFERENCES
            | PARENT
            | RELATED
            | LOG
    ) || line.starts_with(APPENDIX)
        || line.starts_with(TABLE)
        || numbered(line).is_some()
}

fn parse_body(rest: &str, data: &mut Snapshot) -> Result<(), Error> {
    // Offsets keep source markdown intact, including fenced Mermaid and WM's
    // non-structural "### Шаг" headings. Do not treat headings in quotes as sections.
    let mut blocks = Vec::new();
    for (event, span) in Parser::new(rest).into_offset_iter() {
        if !matches!(event, Event::Start(Tag::Heading { .. }))
            || (span.start > 0 && rest.as_bytes()[span.start - 1] != b'\n')
        {
            continue;
        }
        let line = rest[span.start..].lines().next().unwrap_or_default();
        if boundary(line.trim_end()) {
            blocks.push((span.start, line));
        } else if line.starts_with(SECTION) || line.starts_with("# ") {
            return Err(Error::Structure("heading"));
        }
    }
    if blocks.is_empty() || !rest[..blocks[0].0].trim().is_empty() {
        return Err(Error::Structure("body"));
    }
    let mut unique = BTreeSet::new();
    let mut tables = 0;
    for (index, (start, line)) in blocks.iter().copied().enumerate() {
        let end = blocks.get(index + 1).map(|p| p.0).unwrap_or(rest.len());
        let body = rest[start + line.len()..end].trim_matches('\n');
        let header = line.trim_end();
        if !unique.insert(header) {
            return Err(Error::Structure("duplicate heading"));
        }
        match header {
            PURPOSE => data.purpose = body.into(),
            SCOPE => data.scope = body.into(),
            TERMS => {
                data.terms = body
                    .lines()
                    .filter(|l| !l.trim().is_empty() && l.trim_end() != EMPTY_TERM)
                    .map(|line| {
                        let (term, definition) = line
                            .strip_prefix(TERM)
                            .and_then(|s| s.split_once(DEFINITION))
                            .ok_or(Error::Structure("terms"))?;
                        Ok(Term {
                            term: unescape(term),
                            definition: unescape(definition),
                        })
                    })
                    .collect::<Result<_, Error>>()?
            }
            TRAINING | REFERENCES if body.trim().is_empty() => {}
            PRIMARY => data.primary_training = body.into(),
            RECURRENT => data.recurrent_training = body.into(),
            PARENT => data.parent_document = unlink(body),
            RELATED => {
                data.related_documents = body
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| {
                        l.strip_prefix(BULLET)
                            .map(unlink)
                            .ok_or(Error::Structure("related_documents"))
                    })
                    .collect::<Result<_, _>>()?
            }
            LOG => data.change_log = log(body)?,
            _ if header.starts_with(APPENDIX) => {
                if header[APPENDIX.len()..].parse::<usize>().ok() != Some(data.appendices.len() + 1)
                {
                    return Err(Error::Structure("appendix"));
                }
                let (title, body) = body.split_once('\n').unwrap_or((body, ""));
                data.appendices.push(Appendix {
                    title: unescape(title),
                    body: body.trim_start_matches('\n').into(),
                    tables: vec![],
                });
            }
            _ if header.starts_with(TABLE) => {
                let app = data
                    .appendices
                    .last_mut()
                    .ok_or(Error::Structure("table"))?;
                let label = header[TABLE.len()..].trim_start_matches("№ ");
                let (n, title) = label.split_once(": ").unwrap_or((label, ""));
                tables += 1;
                if n.parse::<usize>().ok() != Some(tables) {
                    return Err(Error::Structure("table number"));
                }
                app.tables.push(Content {
                    title: unescape(title),
                    body: body.into(),
                });
            }
            _ => {
                let (number, title) = numbered(header).ok_or(Error::Structure("sections"))?;
                data.sections.push(Section::numbered(
                    number.into(),
                    unescape(title),
                    body.into(),
                ));
            }
        }
    }
    Ok(())
}

fn unlink(raw: &str) -> String {
    unescape(
        raw.strip_prefix(LINK_OPEN)
            .and_then(|s| s.strip_suffix(LINK_CLOSE))
            .unwrap_or(raw),
    )
}

fn log(body: &str) -> Result<Vec<Revision>, Error> {
    let mut lines = body.lines().filter(|l| !l.trim().is_empty());
    let header = lines.next().ok_or(Error::Structure("change_log"))?;
    if !(header == LOG_HEADER || header.contains("Дата редакции"))
        || !lines.next().is_some_and(|l| l.contains(":---"))
    {
        return Err(Error::Structure("change_log"));
    }
    lines
        .map(|line| {
            let mut cells = Vec::new();
            let mut start = 1;
            let mut escaped = false;
            if !line.starts_with('|') || !line.ends_with('|') {
                return Err(Error::Structure("change_log"));
            }
            for (index, c) in line.char_indices().skip(1) {
                if !escaped && c == '|' {
                    cells.push(unescape(line[start..index].trim()));
                    start = index + 1;
                }
                escaped = c == '\\' && !escaped;
            }
            if start != line.len() {
                return Err(Error::Structure("change_log trailing data"));
            }
            let [date, revision, author, reviewer, description] = cells
                .try_into()
                .map_err(|_| Error::Structure("change_log columns"))?;
            Ok(Revision {
                date,
                revision,
                author,
                reviewer,
                description,
            })
        })
        .collect()
}
