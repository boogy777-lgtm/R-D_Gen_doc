//! Resolve internal Markdown fragments to stable Word bookmark names. Titles
//! may contain Cyrillic and punctuation, which must not leak into XML IDs.
use crate::blocks::options;
use docx_rs::{Hyperlink, HyperlinkType};
use percent_encoding::percent_decode_str;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct Anchors {
    headings: BTreeMap<String, usize>,
    referenced: BTreeSet<usize>,
}

fn slug(text: &str) -> String {
    text.trim()
        .chars()
        .filter(|&ch| ch.is_alphanumeric() || matches!(ch, '-' | '_') || ch.is_whitespace())
        .flat_map(|ch| if ch.is_whitespace() { '-' } else { ch }.to_lowercase())
        .collect()
}

fn fragment(destination: &str) -> Option<String> {
    let fragment = percent_decode_str(destination.strip_prefix('#')?)
        .decode_utf8()
        .ok()?;
    let key = slug(&fragment);
    (!key.is_empty()).then_some(key)
}

impl Anchors {
    pub fn new(body: &str) -> Self {
        let mut result = Self::default();
        if !body.contains("](") && !body.contains("[[#") && !body.contains("]:") {
            return result;
        }
        let mut wanted = BTreeSet::new();
        let mut heading = None;
        let mut title = String::new();
        let mut aliases = BTreeMap::new();
        let mut occurrences = BTreeMap::new();
        for (event, span) in Parser::new_ext(body, options()).into_offset_iter() {
            match event {
                Event::Start(Tag::Link { dest_url, .. }) => {
                    if let Some(key) = fragment(&dest_url) {
                        wanted.insert(key);
                    }
                }
                Event::Start(Tag::Heading { .. }) => {
                    heading = Some(span.start);
                    title.clear();
                }
                Event::Text(text) | Event::Code(text) if heading.is_some() => title.push_str(&text),
                Event::End(TagEnd::Heading(_)) => {
                    let Some(offset) = heading.take() else {
                        continue;
                    };
                    let key = slug(&title);
                    let count = occurrences.entry(key.clone()).or_insert(0);
                    let unique = if *count == 0 {
                        key
                    } else {
                        format!("{key}-{count}")
                    };
                    *count += 1;
                    result.headings.entry(unique).or_insert(offset);
                    if let Some((number, name)) = title.split_once(' ')
                        && number.split('.').all(|part| part.parse::<u32>().is_ok())
                    {
                        aliases.entry(slug(name)).or_insert(offset);
                    }
                }
                _ => {}
            }
        }
        for (alias, offset) in aliases {
            result.headings.entry(alias).or_insert(offset);
        }
        result.headings.retain(|title, id| {
            if wanted.contains(title) {
                result.referenced.insert(*id);
                true
            } else {
                false
            }
        });
        result
    }

    pub fn bookmark(&self, offset: usize) -> Option<String> {
        self.referenced
            .contains(&offset)
            .then(|| format!("rdgenH{offset}"))
    }

    pub fn hyperlink(&self, target: &str) -> Option<Hyperlink> {
        let id = self.headings.get(&fragment(target)?)?;
        Some(Hyperlink::new(format!("rdgenH{id}"), HyperlinkType::Anchor))
    }
}
