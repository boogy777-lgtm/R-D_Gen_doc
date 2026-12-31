use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    Boolean,
    Terms,
    Sections,
    Links,
    Revisions,
    Appendices,
    Tables,
    Strings,
}

#[derive(Debug, Serialize)]
pub struct FieldSpec {
    pub key: &'static str,
    pub kind: FieldKind,
    pub required: bool,
    pub operations: &'static [&'static str],
    pub placeholder: &'static str,
}

use FieldKind::*;

const fn field(
    key: &'static str,
    kind: FieldKind,
    required: bool,
    operations: &'static [&'static str],
    placeholder: &'static str,
) -> FieldSpec {
    FieldSpec {
        key,
        kind,
        required,
        operations,
        placeholder,
    }
}

const SET: &[&str] = &["set"];
const ROW: &[&str] = &["add", "edit", "move", "remove"];
const APPEND: &[&str] = &["revision.append", "revision.register"];
const EXTRA: &[&str] = &["extra.set"];
// Required means required for a release. Identity comes from source.new, revisions from the log.
const FIELDS: &[FieldSpec] = &[
    field("meta.doc_type", Text, true, &[], ""),
    field(
        "meta.doc_id",
        Text,
        true,
        &["document.code"],
        "например: ST-RUS-BUR-QHSE-001",
    ),
    field("meta.title", Text, true, SET, "Полное название документа"),
    field("meta.department", Text, false, SET, ""),
    field("meta.revision", Text, true, APPEND, ""),
    field("meta.status", Text, false, SET, ""),
    field("meta.effective_date", Text, true, APPEND, "ДД.ММ.ГГГГ"),
    field(
        "meta.author",
        Text,
        true,
        APPEND,
        "ФИО автора последней редакции",
    ),
    field("meta.owner", Text, false, SET, ""),
    field("meta.approver", Text, false, SET, "ФИО утверждающего"),
    field("meta.approver_role", Text, false, SET, ""),
    field("meta.protocol", Text, false, SET, "например: PR-2026-042"),
    field("meta.footer_text", Text, false, SET, ""),
    field("meta.division_enabled", Boolean, false, SET, ""),
    field("meta.division_code", Text, false, SET, "напр. SD-NNB"),
    field("meta.discipline_enabled", Boolean, false, SET, ""),
    field("meta.discipline_code", Text, false, SET, "напр. PRO"),
    field("meta.index_enabled", Boolean, false, SET, ""),
    field("meta.index_code", Text, false, SET, "напр. A или A-1"),
    field("meta.language_enabled", Boolean, false, SET, ""),
    field("meta.language_code", Text, false, SET, "напр. ENG"),
    field("body.purpose", Text, true, SET, "Опишите цель документа"),
    field("body.scope", Text, true, SET, "Где и к кому применяется"),
    field(
        "body.terms",
        Terms,
        false,
        ROW,
        "Термин — кратко; определение — полная формулировка",
    ),
    field(
        "body.sections",
        Sections,
        true,
        ROW,
        "Опишите содержание раздела",
    ),
    field(
        "body.primary_training",
        Text,
        false,
        SET,
        "Вид и срок первичного обучения",
    ),
    field(
        "body.recurrent_training",
        Text,
        false,
        SET,
        "Вид и периодичность повторного обучения",
    ),
    field(
        "body.parent_document",
        Text,
        false,
        SET,
        "BSD-RUS-BUR-QHSE-401",
    ),
    field(
        "body.related_documents",
        Links,
        false,
        ROW,
        "ST-RUS-BUR-QHSE-0601",
    ),
    field(
        "body.change_log",
        Revisions,
        true,
        &[
            "revision.append",
            "revision.register",
            "revision.edit",
            "revision.remove",
        ],
        "Добавьте запись в лист регистрации изменений",
    ),
    field(
        "body.appendices",
        Appendices,
        false,
        ROW,
        "Например: «Форма заявки на материалы»",
    ),
    field(
        "body.appendices.tables",
        Tables,
        false,
        ROW,
        "Таблица приложения",
    ),
    field("extra.tags", Strings, false, EXTRA, ""),
    field("extra.aliases", Strings, false, EXTRA, ""),
    field("extra.cssclasses", Strings, false, EXTRA, ""),
];

pub fn catalog() -> &'static [FieldSpec] {
    FIELDS
}

/// Display text for a vacant document field. Defaults apply only when the
/// form has no specific prompt. Never use these strings to populate an edit.
pub fn field_hint(key: &str) -> &'static str {
    match key {
        "section.title" => "Заголовок раздела",
        "appendix.body" => "Текст приложения",
        "table.title" => "Название таблицы",
        "table.body" => "Содержимое таблицы",
        "term" => "Термин",
        "definition" => "Определение",
        "author" | "reviewer" => "ФИО",
        "description" => "Раздел или пункт, что изменено, причина и основание",
        "date" => "ДД.ММ.ГГГГ",
        "number" => "Номер (авто)",
        _ => FIELDS.iter().find(|f| f.key == key).map_or("", |spec| {
            if spec.placeholder.is_empty() {
                key.strip_prefix("meta.").map_or("", default_text)
            } else {
                spec.placeholder
            }
        }),
    }
}

pub(crate) fn default_text(key: &str) -> &'static str {
    match key {
        "doc_type" => "ST",
        "department" | "owner" => "НИОКР",
        "status" => "проект",
        "revision" => "0",
        "effective_date" => "ДД.ММ.ГГГГ",
        "approver_role" => "Директор по качеству, ОТ, ПБ и ООС",
        "footer_text" => "Печатные версии этого документа считаются НЕКОНТРОЛИРУЕМЫМИ",
        _ => "",
    }
}
