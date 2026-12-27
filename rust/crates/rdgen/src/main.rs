mod protocol;
mod run;

use clap::{Parser, Subcommand};
use document_core::{Document, TYPES, catalog};
use editor::{Editor, MarkdownCodec};
use protocol::{Failure, Request, Result};
use serde_json::{Value, json};
use std::process::ExitCode;

const MAX_REQUEST: u64 = 1024 * 1024;
const MAX_RESPONSE: usize = 256 * 1024;
const TEMPLATE: &str = "docs/_шаблоны/T_Стандарт.md";
const TEST_TEMPLATE: &str = include_str!("../../../../Migration/fixtures/T_Стандарт.md");

#[derive(Parser)]
#[command(
    version,
    about = "Редактор R-D Gen Doc. Работайте в изолированном каталоге."
)]
struct Cli {
    #[arg(long, global = true, help = "Вывод JSON v1 (по умолчанию)")]
    json: bool,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Типы, поля и контракт JSON
    Schema {
        #[arg(long = "type", conflicts_with = "protocol")]
        doc_type: Option<String>,
        #[arg(long)]
        protocol: bool,
    },
    /// Выборочное чтение сохранённого Markdown
    Inspect {
        #[arg(long)]
        input: String,
        #[arg(long, value_delimiter = ',', default_value = "meta.title,missing")]
        select: Vec<String>,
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
    /// Проверка результата по исходному заданию
    Status {
        #[arg(long)]
        request: String,
    },
}

struct Codec;
impl MarkdownCodec for Codec {
    fn decode(&self, source: &str) -> std::result::Result<Document, String> {
        markdown::decode(source).map_err(|e| e.to_string())
    }
    fn encode(&self, doc: &Document) -> std::result::Result<String, String> {
        markdown::encode(doc).map_err(|e| e.to_string())
    }
}

fn template() -> Result<String> {
    if storage::checked(TEMPLATE)?
        .try_exists()
        .map_err(storage::Error::from)?
    {
        String::from_utf8(storage::read(TEMPLATE, MAX_REQUEST)?)
            .map_err(|_| Failure::codec("Требуется шаблон UTF-8"))
    } else {
        Ok(TEST_TEMPLATE.into())
    }
}

fn etag(data: &[u8], template: &str) -> String {
    let fields = serde_json::to_vec(catalog()).expect("field catalogue");
    let key = format!(
        "rdgen-md-v1:{}:{}:{}",
        storage::digest(&fields),
        storage::digest(template.as_bytes()),
        storage::digest(data)
    );
    storage::digest(key.as_bytes())
}

fn open(input: &str, template: &str) -> Result<(Document, String, storage::Artifact)> {
    let bytes = storage::source(input)?;
    let source = std::str::from_utf8(&bytes).map_err(|_| Failure::codec("Ожидается UTF-8"))?;
    let doc = Editor::new(Codec).open(source).map_err(Failure::codec)?;
    Ok((
        doc,
        etag(&bytes, template),
        storage::Artifact::new(input.into(), &bytes),
    ))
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
                let nodes = doc.sections();
                let page:Vec<_>=nodes.iter().skip(cursor).take(limit).map(|s| json!({"id":s.id,"parent_id":s.parent_id,"number":s.number,"title":s.title})).collect();
                if cursor.saturating_add(page.len()) < nodes.len() {
                    result["next_cursor"] = json!(cursor + page.len());
                }
                result["sections"] = json!(page);
            }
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
        let section = doc
            .sections()
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| Failure::domain(document_core::DomainError::NotFound))?;
        result["node"] = json!(section);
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
    match cli.command {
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
                    "limits":{"depth":5,"operations":512,"request_bytes":MAX_REQUEST,"response_bytes":MAX_RESPONSE}}),
                );
            }
            Ok(json!({"ok":true,"types":TYPES}))
        }
        Action::Inspect {
            input,
            select,
            node,
            limit,
            cursor,
        } => inspect(&input, select, node, limit, cursor),
        Action::Run { request, dry_run } => run::process(job(&request, id)?, false, dry_run),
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
