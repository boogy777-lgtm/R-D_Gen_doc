use crate::{Failure, MAX_REQUEST, MAX_RESPONSE, Request, Result, index, inspect, protocol, run};
use clap::{Parser, Subcommand};
use document_core::{Document, TYPES};
use document_io::{open, template};
use serde_json::{Value, json};

#[derive(Parser)]
#[command(
    name = "rdgen",
    version,
    about = "Редактор R-D Gen Doc. Работайте в изолированном каталоге."
)]
struct Cli {
    #[arg(long, global = true, help = "Вывод JSON v1 (по умолчанию)")]
    json: bool,
    /// Рабочая папка открытого редактора
    #[arg(long, global = true)]
    workspace: Option<std::path::PathBuf>,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Подготовить SQLite и недостающие файлы Obsidian в рабочей папке
    Init,
    /// Типы, поля и контракт JSON
    Schema {
        #[arg(long = "type", conflicts_with = "protocol")]
        doc_type: Option<String>,
        #[arg(long)]
        protocol: bool,
    },
    /// Каталог шаблонов или предварительный просмотр заполненного шаблона
    Templates {
        #[arg(long)]
        input: Option<String>,
    },
    /// Выборочное чтение сохранённого Markdown
    Inspect {
        #[arg(long)]
        input: String,
        #[arg(long, value_delimiter = ',', default_value = "meta.title,missing")]
        select: Vec<String>,
        /// Один узел с текстом. Например s4.1, a1, a1.t1, l1 или t1
        #[arg(long)]
        node: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
        #[arg(long, default_value_t = 0)]
        cursor: usize,
    },
    /// Одно задание. Дефис означает stdin
    Run {
        #[arg(long)]
        request: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// Проверка представлений и справочников Obsidian в docs/
    Index {
        /// С этим etag создать только отсутствующие файлы
        #[arg(long)]
        if_match: Option<String>,
        /// Перечитать один справочник без записи
        #[arg(long, conflicts_with = "if_match", value_parser = ["types", "departments", "roles", "statuses", "disciplines"])]
        catalog: Option<String>,
    },
    /// Проверка результата по исходному заданию
    Status {
        #[arg(long)]
        request: String,
    },
}

fn job(
    path: &str,
    request_id: &mut Option<String>,
    input: &mut dyn std::io::Read,
) -> Result<Request> {
    let bytes = if path == "-" {
        storage::read_limited(input, MAX_REQUEST)?
    } else {
        storage::read(path, MAX_REQUEST)?
    };
    let value: Value = serde_json::from_slice(&bytes).map_err(Failure::invalid)?;
    *request_id = value
        .get("request_id")
        .and_then(Value::as_str)
        .filter(|s| s.len() <= 128)
        .map(String::from);
    let req: Request = serde_json::from_slice(&bytes).map_err(Failure::invalid)?;
    if req.v != 1
        || req.ops.len() > 512
        || req.request_id.trim().is_empty()
        || req.request_id.len() > 128
        || req.request_id.chars().any(char::is_control)
    {
        return Err(Failure::invalid(
            "Нужны v=1, уникальный request_id до 128 байт и не более 512 операций",
        ));
    }
    Ok(req)
}

fn execute(cli: Cli, id: &mut Option<String>, input: &mut dyn std::io::Read) -> Result<Value> {
    let startup_error = |error| {
        Failure::new(
            5,
            "STORAGE_ERROR",
            error,
            "Проверьте рабочую папку, права и сохранность данных. После исправления повторите команду",
        )
    };

    match cli.command {
        Action::Init => {
            let report = bootstrap::initialize().map_err(startup_error)?;
            Ok(json!({"ok":true,"state":"completed",
                "database":{"created":report.seed.created,"doc_types":report.seed.doc_types,
                "departments":report.seed.departments},
                "recovery_created": report.recovery_created, "obsidian": {
                  "created":report.vault.created, "pending":report.vault.pending,
                  "customized":report.vault.customized.len(), "counts":report.vault.counts,
                  "etag":report.vault.etag
                }
            }))
        }
        Action::Schema { doc_type, protocol } => {
            if protocol {
                return Ok(json!({"ok":true,"protocol":protocol::protocol()}));
            }
            if let Some(kind) = doc_type {
                let doc = Document::new(&kind, "schema").map_err(Failure::domain)?;
                let fields = crate::field_schema(&doc);
                let sections: Vec<_> = doc
                    .sections()
                    .iter()
                    .map(|s| json!({"id":s.id,"number":s.number,"title":s.title}))
                    .collect();
                return Ok(
                    json!({"ok":true,"type":kind,"fields":fields,"sections":sections,
                    "move":{"direction":["up","down"],"sections_only":["indent","outdent"]},
                    "last_revision":{"select":"last_revision","key":"revision","edit":["author","reviewer","description"]},
                    "rows":{
                        "t1":{"field":"body.terms","value":{"term":"…","definition":"…"}},
                        "l1":{"field":"body.related_documents","value":"…"},
                        "a1":{"field":"body.appendices","value":{"title":"…","body":"…"}},
                        "a1.t1":{"field":"body.appendices.tables","parent_id":"a1","value":{"title":"…","body":"…"}}
                    },
                    "limits":{"depth":5,"operations":512,"request_bytes":MAX_REQUEST,"response_bytes":MAX_RESPONSE}}),
                );
            }
            Ok(json!({"ok":true,"types":TYPES}))
        }
        Action::Templates { input } => {
            if let Some(path) = input {
                let profile = template()?;
                let (doc, etag, _) = open(&path, &profile)?;
                return Ok(json!({"ok":true,"etag":etag,"preview":profile.preview(&doc)?}));
            }
            Ok(json!({"ok":true,"templates":document_io::templates::list()?}))
        }
        Action::Inspect {
            input,
            select,
            node,
            limit,
            cursor,
        } => inspect(&input, select, node, limit, cursor),
        Action::Run { request, dry_run } => run::process(job(&request, id, input)?, false, dry_run),
        Action::Index { if_match, catalog } => {
            index::process(if_match.as_deref(), catalog.as_deref())
        }
        Action::Status { request } => run::process(job(&request, id, input)?, true, false),
    }
}
/// Execute only against the editor's current directory. Never change process
/// state based on an IPC argument. Only the isolated test runner selects a root.
pub fn dispatch(
    args: impl IntoIterator<Item = std::ffi::OsString>,
    input: &mut dyn std::io::Read,
) -> (u8, String) {
    let mut id = None;
    let result = match Cli::try_parse_from(args) {
        Ok(cli) if cli.workspace.is_some() => {
            Err(Failure::invalid("Рабочую папку выбирают при подключении"))
        }
        Ok(cli) => execute(cli, &mut id, input),
        Err(error) if !error.use_stderr() => return (0, error.to_string()),
        Err(error) => Err(Failure::invalid(error)),
    };
    response(result, id)
}

#[cfg(feature = "test-driver")]
pub fn probe(args: impl IntoIterator<Item = std::ffi::OsString>) -> (u8, String) {
    let mut id = None;
    let mut cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(error) if !error.use_stderr() => return (0, error.to_string()),
        Err(error) => return response(Err(Failure::invalid(error)), id),
    };
    if let Some(root) = cli.workspace.take()
        && let Err(error) = bootstrap::select(&root, matches!(cli.command, Action::Init))
    {
        return response(
            Err(Failure::new(
                5,
                "STORAGE_ERROR",
                error,
                "Проверьте рабочую папку и права записи",
            )),
            id,
        );
    }
    let result = execute(cli, &mut id, &mut std::io::stdin().lock());
    response(result, id)
}

fn response(result: Result<Value>, id: Option<String>) -> (u8, String) {
    let (exit, mut reply) = match result {
        Ok(value) => (0, value),
        Err(error) => (
            error.exit,
            json!({"ok":false,"state":"failed","errors":[error.problem],"missing":error.missing}),
        ),
    };
    reply["v"] = json!(1);
    if let Some(ref id) = id {
        reply["request_id"] = json!(id);
    }
    let line = reply.to_string();
    if line.len() > MAX_RESPONSE {
        return (2, json!({"v":1,"ok":false,"request_id":id,"errors":[{"code":"RESPONSE_LIMIT","message":"Слишком большой ответ","action":"Сократите --select или --limit"}]}).to_string());
    }
    (exit, line)
}
