//! Markers shared by both directions, aligned with MarkdownSyntaxDictionary.cs.
pub const PURPOSE: &str = "## 1 Цель";
pub const SCOPE: &str = "## 2 Область применения";
pub const TERMS: &str = "## 3 Термины и определения";
pub const TRAINING: &str = "## Обучение";
pub const PRIMARY: &str = "### Первичное обучение";
pub const RECURRENT: &str = "### Повторное обучение";
pub const REFERENCES: &str = "## Ссылки";
pub const PARENT: &str = "### Родительский документ";
pub const RELATED: &str = "### Связанные документы";
pub const LOG: &str = "## Лист регистрации изменений";
pub const LOG_HEADER: &str =
    "| Дата ред. | Номер ред. | Разработал | Проверил | Краткое описание изменений |";
pub const LOG_RULE: &str = "| :--- | :--- | :--- | :--- | :--- |";
pub const APPENDIX: &str = "## Приложение ";
pub const TABLE: &str = "### Таблица ";
pub const TERM: &str = "- **";
pub const DEFINITION: &str = "** — ";
pub const BULLET: &str = "- ";
pub const LINK_OPEN: &str = "[[";
pub const LINK_CLOSE: &str = "]]";
pub const SECTION: &str = "## ";
pub const SPECIAL: &str = "\\*_`|";

pub fn escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        if SPECIAL.contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

// Keep one physical row per revision. Only a single unescaped backslash
// starts a break token. Old writers doubled literal backslashes, and a
// bare <br> in a description has always been plain text.
const LF: &str = r"\<br>";
const CR: &str = r"\<cr>";

pub fn encode_revision_description(raw: &str) -> String {
    escape(raw).replace('\r', CR).replace('\n', LF)
}

/// Decode the plain-text fifth column before CommonMark interprets its HTML.
pub fn decode_revision_description(raw: &str) -> String {
    decode_text(raw, true)
}

pub fn unescape(raw: &str) -> String {
    decode_text(raw, false)
}

fn decode_text(raw: &str, description: bool) -> String {
    let mut chars = raw.chars();
    let mut out = String::with_capacity(raw.len());
    while !chars.as_str().is_empty() {
        let rest = chars.as_str();
        if description && let Some(tail) = rest.strip_prefix(LF) {
            out.push('\n');
            chars = tail.chars();
        } else if description && let Some(tail) = rest.strip_prefix(CR) {
            out.push('\r');
            chars = tail.chars();
        } else {
            let c = chars.next().unwrap();
            if c == '\\' && chars.as_str().starts_with(|next| SPECIAL.contains(next)) {
                out.push(chars.next().unwrap());
            } else {
                out.push(c);
            }
        }
    }
    out
}

pub const EMPTY_TERM: &str = "-  —";

pub const LEGACY_KEYS: &[(&str, &str)] = &[
    ("document_code", "doc_id"),
    ("document_name", "title"),
    ("approved_by", "approver"),
    ("date_approved", "effective_date"),
    ("domain", "department"),
];
