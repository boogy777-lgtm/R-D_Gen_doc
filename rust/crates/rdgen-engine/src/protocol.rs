use document_core::Command;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[schemars(range(min = 1, max = 1))]
    pub v: u8,
    #[schemars(length(min = 1, max = 128))]
    pub request_id: String,
    pub source: Source,
    #[schemars(length(max = 512))]
    pub ops: Vec<Command>,
    pub output: Output,
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum Source {
    New { new: NewDocument },
    File { file: String, if_match: String },
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewDocument {
    #[serde(rename = "type")]
    pub doc_type: String,
    pub doc_id: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub mode: Mode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    pub formats: Vec<Format>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Md,
    Docx,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Draft,
    Update,
    Release,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Problem {
    pub code: String,
    pub message: String,
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub op_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}
#[derive(Debug)]
pub struct Failure {
    pub exit: u8,
    pub problem: Box<Problem>,
    pub missing: Vec<&'static str>,
}
pub type Result<T> = std::result::Result<T, Failure>;

impl Failure {
    pub fn new(exit: u8, code: &str, message: impl ToString, action: &str) -> Self {
        Self {
            exit,
            problem: Box::new(Problem {
                code: code.into(),
                message: message.to_string(),
                action: action.into(),
                op_index: None,
                field: None,
            }),
            missing: vec![],
        }
    }
    pub fn invalid(message: impl ToString) -> Self {
        Self::new(
            2,
            "INVALID_REQUEST",
            message,
            "Проверьте rdgen schema --protocol и версию v=1",
        )
    }
    pub fn codec(message: impl ToString) -> Self {
        Self::new(
            3,
            "MARKDOWN_INVALID",
            message,
            "Проверьте YAML, заголовки и таблицы на копии исходника",
        )
    }
    pub fn domain(error: document_core::DomainError) -> Self {
        let action = match error {
            document_core::DomainError::RevisionDecision => {
                "Сверьте номер и дату с ЛРИ в копии файла, затем повторите inspect"
            }
            document_core::DomainError::MoveBoundary => {
                "Сверьте соседей через inspect. Для вложения нужен предыдущий раздел, для повышения уровня нужен родитель"
            }
            document_core::DomainError::ReadOnly(ref field) if field == "body.change_log" => {
                "Получите последнюю запись через inspect --select last_revision и проверьте её номер"
            }
            document_core::DomainError::Depth => "Выберите родителя выше пятого уровня",
            document_core::DomainError::NotFound => {
                "Перечитайте список узлов и используйте id из текущего снимка"
            }
            _ => "Сверьте поле и допустимые операции с rdgen schema --type",
        };
        Self::new(3, error.code(), error, action)
    }
}
impl From<storage::Error> for Failure {
    fn from(error: storage::Error) -> Self {
        use storage::Error::*;
        let (exit, code, action) = match error {
            Reference(_) => (
                3,
                "INVALID_REFERENCE",
                "Сверьте YAML и коды карточек. После исправления повторите rdgen index",
            ),
            Path | Limit => (
                2,
                "INVALID_INPUT",
                "Используйте относительные пути с / без ссылок. Вход — docs/ или out/, результат — out/",
            ),
            Busy => (
                5,
                "STORAGE_ERROR",
                "Дождитесь снятия блокировки, запросите status и повторите исходное задание",
            ),
            Conflict => (
                4,
                "CONFLICT",
                "Повторите inspect, обновите if_match или выберите свободный каталог",
            ),
            Reused => (
                4,
                "REQUEST_ID_CONFLICT",
                "Задайте новый request_id для нового задания",
            ),
            Damaged => (
                4,
                "INTEGRITY_ERROR",
                "Проверьте файлы результата и резервную копию. Не повторяйте запись вслепую",
            ),
            _ => (
                5,
                "STORAGE_ERROR",
                "Проверьте существование файла, права и свободное место, затем запросите status",
            ),
        };
        Self::new(exit, code, error, action)
    }
}

#[derive(Serialize, JsonSchema)]
pub struct FileInfo {
    path: String,
    sha256: String,
}
#[derive(Serialize, JsonSchema)]
pub struct Response {
    v: u8,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    etag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    doc_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    files: Option<BTreeMap<String, FileInfo>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    missing: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    errors: Option<Vec<Problem>>,
}
pub fn protocol() -> Value {
    json!({"request":schemars::schema_for!(Request),"response":schemars::schema_for!(Response)})
}

impl From<document_io::Error> for Failure {
    fn from(error: document_io::Error) -> Self {
        use document_io::Error::*;
        match error {
            Storage(error) => error.into(),
            Codec(message) => Self::codec(message),
            Word(message) => Self::new(
                5,
                "WORD_EXPORT",
                message,
                "Проверьте профиль и блоки документа, сохраните копию Markdown",
            ),
            Missing(missing) => {
                let mut err = Self::new(
                    3,
                    "MISSING_REQUIRED",
                    "Недостаточно данных для выпуска",
                    "Заполните missing. Для ЛРИ используйте revision.append",
                );
                err.missing = missing;
                err
            }
        }
    }
}
