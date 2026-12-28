mod index;
mod protocol;
mod run;

use clap::{Parser, Subcommand};
use document_core::{Document, NodeId, TYPES, catalog};
use document_io::{open, template};
use protocol::{Failure, Request, Result};
use serde_json::{Value, json};
use std::process::ExitCode;

const MAX_REQUEST: u64 = 1024 * 1024;
const MAX_RESPONSE: usize = 256 * 1024;

#[derive(Parser)]
#[command(
    version,
    about = "Редактор R-D Gen Doc. Работайте в изолированном каталоге."
)]
struct Cli {
    #[arg(long, global = true, help = "Вывод JSON v1 (по умолчанию)")]
    json: bool,
    /// Рабочая папка. Только init создаёт отсутствующий каталог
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

fn read_node(doc: &Document, id: &str) -> Option<Value> {
    let data = doc.snapshot();
    if id.starts_with('s') {
        return Some(json!(doc.sections().iter().find(|s| s.id == id)?));
    }
    Some(match id.parse::<NodeId>().ok()? {
        NodeId::Appendix(a) => {
            let item = data.appendices.get(a)?;
            json!({"id":id, "title":item.title, "body":item.body, "tables":item.tables.len()})
        }
        NodeId::Table(a, t) => {
            let row = data.appendices.get(a)?.tables.get(t)?;
            json!({"id":id,"parent_id":NodeId::Appendix(a).to_string(),"number":doc.table_number(a,t)?,"title":row.title,"body":row.body})
        }
        NodeId::Link(i) => json!({"id":id,"value":data.related_documents.get(i)?}),
        NodeId::Term(i) => {
            let row = data.terms.get(i)?;
            json!({"id":id,"term":row.term,"definition":row.definition})
        }
    })
}

// A page of addresses never materializes the full collection in JSON.
fn page(
    result: &mut Value,
    key: &str,
    nodes: impl Iterator<Item = Value>,
    limit: usize,
    cursor: usize,
) {
    let mut items: Vec<_> = nodes.skip(cursor).take(limit + 1).collect();
    if items.len() > limit {
        items.pop();
        result["next_cursor"] = json!(cursor + limit);
    }
    result[key] = Value::Array(items);
}

fn inspect(
    input: &str,
    select: Vec<String>,
    node: Option<String>,
    limit: usize,
    cursor: usize,
) -> Result<Value> {
    if !(1..=200).contains(&limit) || select.len() > 64 {
        return Err(Failure::invalid("Допустимы 1–200 узлов и до 64 полей"));
    }
    let (doc, tag, _) = open(input, &template()?)?;
    let mut result = json!({"ok":true,"etag":tag,"doc_id":doc.doc_id(),"type":doc.doc_type(),"revision":doc.revision()});
    for key in select {
        match key.as_str() {
            "body.sections" => {
                let entries = doc.sections().iter().map(|s| json!({"id":s.id,"parent_id":s.parent_id,"number":s.number,"title":s.title}));
                page(&mut result, "sections", entries, limit, cursor);
            }
            "appendices" => {
                let entries = doc.snapshot().appendices.iter().enumerate().map(|(i,a)|
                    json!({"id":NodeId::Appendix(i).to_string(),"title":a.title,"tables":a.tables.len()}));
                page(&mut result, "appendices", entries, limit, cursor);
            }
            "tables" => {
                let entries = doc.snapshot().appendices.iter().enumerate().flat_map(|(a,app)|
                    app.tables.iter().enumerate().map(move |(t,row)| (a,t,row))
                ).enumerate().map(|(number,(a,t,row))|
                    json!({"id":NodeId::Table(a,t).to_string(),"parent_id":NodeId::Appendix(a).to_string(),"number":number+1,"title":row.title}));
                page(&mut result, "tables", entries, limit, cursor);
            }
            "last_revision" => result["last_revision"] = json!(doc.change_log().last()),
            "missing" => result["missing"] = json!(doc.missing()),
            _ if catalog().iter().any(|f| f.key == key) => {
                result["fields"][&key] = doc.field(&key).unwrap_or(Value::Null)
            }
            _ => {
                return Err(Failure::domain(document_core::DomainError::UnknownField(
                    key,
                )));
            }
        }
    }
    if let Some(id) = node {
        result["node"] = read_node(&doc, &id)
            .ok_or_else(|| Failure::domain(document_core::DomainError::NotFound))?;
    }
    Ok(result)
}

fn job(path: &str, request_id: &mut Option<String>) -> Result<Request> {
    let bytes = if path == "-" {
        storage::read_limited(std::io::stdin().lock(), MAX_REQUEST)?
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

fn execute(cli: Cli, id: &mut Option<String>) -> Result<Value> {
    let startup_error = |error| {
        Failure::new(
            5,
            "STORAGE_ERROR",
            error,
            "Проверьте рабочую папку, права и сохранность данных. После исправления повторите команду",
        )
    };
    if let Some(root) = cli.workspace {
        bootstrap::select(&root, matches!(cli.command, Action::Init)).map_err(startup_error)?;
    }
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
                let fields: Vec<_> = catalog()
                    .iter()
                    .map(|spec| {
                        let mut field = json!(spec);
                        field["required"] = json!(doc.required(spec));
                        field
                    })
                    .collect();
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
        Action::Run { request, dry_run } => run::process(job(&request, id)?, false, dry_run),
        Action::Index { if_match, catalog } => {
            index::process(if_match.as_deref(), catalog.as_deref())
        }
        Action::Status { request } => run::process(job(&request, id)?, true, false),
    }
}
fn main() -> ExitCode {
    let mut id = None;
    let result = match Cli::try_parse() {
        Ok(cli) => execute(cli, &mut id),
        Err(error) if !error.use_stderr() => {
            print!("{error}");
            return ExitCode::SUCCESS;
        }
        Err(error) => Err(Failure::invalid(error)),
    };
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
        println!(
            "{}",
            json!({"v":1,"ok":false,"request_id":id,"errors":[{"code":"RESPONSE_LIMIT","message":"Слишком большой ответ","action":"Сократите --select или --limit"}]})
        );
        return ExitCode::from(2);
    }
    println!("{line}");
    ExitCode::from(exit)
}
