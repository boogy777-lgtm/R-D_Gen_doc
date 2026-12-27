use crate::protocol::{Failure, Result};
use serde_json::{Value, json};
use storage::{Error, Writer, obsidian};

fn failure(error: Error) -> Failure {
    if matches!(error, Error::Reference(_)) {
        return error.into();
    }
    let mut result = Failure::from(error);
    result.problem.action =
        "Проверьте копию docs/, повторите rdgen index и примените свежий etag. Повторно сохранять документ не требуется".into();
    result
}

pub fn process(if_match: Option<&str>, catalog: Option<&str>) -> Result<Value> {
    let report = if let Some(tag) = if_match {
        if tag.len() != 64 || !tag.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Failure::new(
                2,
                "INVALID_REQUEST",
                "Неверный формат версии индекса",
                "Передайте etag из rdgen index",
            ));
        }
        Writer::acquire().and_then(|w| w.sync_index(tag))
    } else {
        obsidian::inspect()
    }
    .map_err(failure)?;
    let mut reply = json!(report);
    reply["ok"] = json!(true);
    reply["state"] = json!(if if_match.is_some() {
        "completed"
    } else {
        "preview"
    });
    if let Some(key) = catalog {
        reply["catalog"] = json!(key);
        reply["rows"] = json!(report.catalogs[key]);
    }
    Ok(reply)
}
