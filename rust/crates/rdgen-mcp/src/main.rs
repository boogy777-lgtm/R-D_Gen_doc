//! One stdio process owns exactly one workspace and one MCP connection.
mod approval;
mod demo;
mod editor;
mod registry;

use editor::Editor;
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    model::*,
    service::RequestContext,
    transport::{async_rw::AsyncRwTransport, stdio},
};
use serde_json::{Value, json};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

const URI: &str = "ui://rdgen/editor";
const MIME: &str = "text/html;profile=mcp-app";
const HTML: &str = include_str!("../ui/editor.html");

type Context = RequestContext<RoleServer>;
fn apps(ctx: &Context) -> bool {
    let Some(info) = ctx.peer.peer_info() else {
        return false;
    };
    info.capabilities
        .extensions
        .as_ref()
        .and_then(|ext| ext.get("io.modelcontextprotocol/ui"))
        .and_then(|ui| ui.get("mimeTypes"))
        .and_then(Value::as_array)
        .is_some_and(|types| types.iter().any(|t| t == MIME))
}

#[derive(Default)]
struct Server(Arc<Mutex<Editor>>);

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .build(),
        )
        .with_server_info(Implementation::new("rdgen-mcp", version()))
    }
    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        ctx: Context,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(registry::tools(apps(&ctx))))
    }
    async fn list_resources(
        &self,
        _: Option<PaginatedRequestParams>,
        ctx: Context,
    ) -> Result<ListResourcesResult, ErrorData> {
        let resources = if apps(&ctx) {
            vec![
                Resource::new(URI, "R-D Gen Doc")
                    .with_mime_type(MIME)
                    .with_size(HTML.len() as u64),
            ]
        } else {
            vec![]
        };
        Ok(ListResourcesResult::with_all_items(resources))
    }
    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        ctx: Context,
    ) -> Result<ReadResourceResponse, ErrorData> {
        if !apps(&ctx) || request.uri != URI {
            return Err(ErrorData::resource_not_found("Unknown resource", None));
        }
        let policy = json!({"ui":{"csp":{"connectDomains":[],"resourceDomains":[],"frameDomains":[],"baseUriDomains":[]}}});
        let body = ResourceContents::text(HTML, URI)
            .with_mime_type(MIME)
            .with_meta(MetaObject(policy.as_object().unwrap().clone()));
        Ok(ReadResourceResult::new(vec![body]).into())
    }
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        ctx: Context,
    ) -> Result<CallToolResponse, ErrorData> {
        let name = request.name;
        let ui = registry::app_only(&name);
        if (ui && !apps(&ctx)) || !registry::known(&name) {
            return Err(ErrorData::invalid_params("Unknown tool", None));
        }
        let args = Value::Object(request.arguments.unwrap_or_default());
        let state = self.0.clone();
        let reply=tokio::task::spawn_blocking(move || {
            state.try_lock().map_err(|_| json!({"code":"BUSY","message":"Повторите запрос после завершения операции"}))?
                .call(&name,args)
        }).await.map_err(|_| ErrorData::internal_error("Worker stopped",None))?;
        let text = |v: &Value| vec![ContentBlock::text(v.to_string())];
        let result = match reply {
            Ok(v) if v.to_string().len() > 256 * 1024 => CallToolResult::error(text(
                &json!({"code":"LIMIT","message":"Уменьшите размер страницы"}),
            )),
            Ok(v) if ui => {
                let mut result = CallToolResult::success(vec![]);
                result.structured_content = Some(v);
                result
            }
            Ok(v) => CallToolResult::success(text(&v)),
            Err(v) => CallToolResult::error(text(&v)),
        };
        Ok(result.into())
    }
}

fn version() -> &'static str {
    option_env!("RDGEN_PILOT_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

const USAGE: &str = "Usage: rdgen-mcp --workspace PATH
       rdgen-mcp --init --workspace PATH [--json]
       rdgen-mcp --cli COMMAND [OPTIONS]
       rdgen-mcp --demo NEW_PROJECT_FOLDER
       rdgen-mcp --version";

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    // Startup modes are selected by the local operator. They are never
    // registered as MCP tools, or inferred from MCP arguments or stdin.
    let mut args = std::env::args_os();
    let exe = args.next().unwrap_or_else(|| "rdgen-mcp".into());
    let mut args: Vec<_> = args.collect();
    match args.as_slice() {
        #[cfg(feature = "standalone")]
        [mode] if mode == "--confirm-mcp" => {
            rdgen_approval::run();
            return Ok(ExitCode::SUCCESS);
        }
        [mode] if mode == "--help" || mode == "-h" => {
            println!("{USAGE}");
            return Ok(ExitCode::SUCCESS);
        }
        [mode] if mode == "--version" || mode == "-V" => {
            println!("rdgen-mcp {}", version());
            return Ok(ExitCode::SUCCESS);
        }
        [mode, folder] if mode == "--demo" => {
            demo::prepare(std::path::Path::new(folder))?;
            return Ok(ExitCode::SUCCESS);
        }
        [flag, path] if flag == "--workspace" => {
            bootstrap::select(std::path::Path::new(path), false)?;
        }
        [mode, ..] if mode == "--cli" => {
            args[0] = exe;
            return Ok(rdgen::cli(args));
        }
        [mode, flag, _, rest @ ..]
            if mode == "--init"
                && flag == "--workspace"
                && (rest.is_empty() || (rest.len() == 1 && rest[0] == "--json")) =>
        {
            args[0] = "init".into();
            return Ok(rdgen::cli(std::iter::once(exe).chain(args)));
        }
        _ => return Err(USAGE.into()),
    }
    rdgen::restrict_workspace();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(6)
        .build()?
        .block_on(async {
            let (reader, writer) = stdio();
            let transport =
                AsyncRwTransport::new_server(reader, writer).with_max_line_length(1024 * 1024);
            Server::default().serve(transport).await?.waiting().await?;
            Ok(ExitCode::SUCCESS)
        })
}
