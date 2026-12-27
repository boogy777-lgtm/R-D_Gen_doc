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

pub fn unescape(raw: &str) -> String {
    let mut chars = raw.chars().peekable();
    let mut out = String::with_capacity(raw.len());
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek().is_some_and(|c| SPECIAL.contains(*c)) {
            continue;
        }
        out.push(c);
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
