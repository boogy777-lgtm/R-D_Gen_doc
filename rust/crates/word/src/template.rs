//! Only the declarative subset of Obsidian Templater used by TemplateLoader.cs.
//! Never evaluate template code or interpret an include name as a path.
const UNSUPPORTED: &str = "Проверьте включение. Поддерживается tp.file.include(\"[[Shield_XX]]\").";
pub(crate) const SHIELD: &str = "<!-- rdgen:shield ";

/// Resolve the template once, so its dependencies participate in the same
/// version check and publication recheck as the main document template.
pub fn resolve_template(
    source: &str,
    mut load: impl FnMut(&str) -> Result<String, String>,
) -> Result<String, String> {
    let mut result = String::new();
    let mut rest = source;
    let mut seen = 0;
    while let Some((before, after)) = rest.split_once("<%") {
        result.push_str(before);
        let Some((raw, tail)) = after.split_once("%>") else {
            result.push_str("<%");
            result.push_str(after);
            rest = "";
            break;
        };
        let code = raw.trim();
        if code.starts_with("tp.file.include") {
            let name = code
                .strip_prefix("tp.file.include(\"[[Shield_")
                .and_then(|s| s.strip_suffix("]]\")"))
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 100
                        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                })
                .ok_or(UNSUPPORTED)?;
            seen += 1;
            if seen > 16 {
                return Err("Уменьшите число включений в шаблоне до 16.".into());
            }
            let shield = load(name)?;
            if shield.trim().is_empty() || shield.contains("tp.file.include") {
                return Err(
                    "Проверьте текст Shield. Пустые и вложенные включения недопустимы.".into(),
                );
            }
            result.push_str(SHIELD);
            result.push_str(name);
            result.push_str(" -->\n");
            result.push_str(&shield);
            result.push('\n');
        } else if !code
            .strip_prefix("tp.file.cursor(")
            .and_then(|s| s.strip_suffix(')'))
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        {
            result.push_str("<%");
            result.push_str(raw);
            result.push_str("%>");
        }
        rest = tail;
    }
    result.push_str(rest);
    Ok(result)
}

/// Read the same header as DocxExporter, including the legacy doc_type spelling.
pub fn template_metadata(source: &str) -> Result<(String, String), String> {
    let (yaml, _) = super::split_frontmatter(source)?;
    let t: super::Template =
        serde_saphyr::from_str(yaml).map_err(|_| "Проверьте YAML в шаблоне.")?;
    Ok((t.doc_type, t.approver_role))
}

/// Interpolate the body in a single pass so user values cannot introduce new
/// directives, alter the YAML or trigger includes. Never drop an unknown property.
pub fn expand_template(source: &str, doc: &document_core::Document) -> Result<String, String> {
    let (_, body) = super::split_frontmatter(source)?;
    let mut out = String::from(&source[..source.len() - body.len()]);
    let mut rest = body;
    while let Some(start) = rest.find(['{', '<']) {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let (prefix, end) = if rest.starts_with("{{") {
            ("{{", "}}")
        } else if rest.starts_with("<%") {
            ("<%", "%>")
        } else {
            out.push(rest.as_bytes()[0] as char);
            rest = &rest[1..];
            continue;
        };
        let Some((field, tail)) = rest[prefix.len()..].split_once(end) else {
            if prefix == "<%" {
                return Err("Проверьте закрытие директивы шаблона.".into());
            }
            break;
        };
        let key = if prefix == "<%" {
            field
                .trim()
                .strip_prefix("tp.frontmatter.")
                .ok_or("Проверьте Shield. Поддерживаются только декларативные директивы шаблона.")?
        } else {
            field.trim()
        };
        let normalized = key.replace('_', "").to_ascii_lowercase();
        let wanted = match normalized.as_str() {
            "domain" | "departmentname" => "department",
            _ => normalized.as_str(),
        };
        if let Some((_, v)) = doc
            .snapshot()
            .metadata
            .iter()
            .find(|(k, _)| k.replace('_', "").eq_ignore_ascii_case(wanted))
        {
            let value = |v: &serde_json::Value| match v {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Null => String::new(),
                _ => v.to_string(),
            };
            let text = match v {
                serde_json::Value::Array(items) => {
                    items.iter().map(value).collect::<Vec<_>>().join(", ")
                }
                _ => value(v),
            };
            if out.len() + text.len() > 4 * 1024 * 1024 {
                return Err("Развёрнутый шаблон превышает 4 МиБ.".into());
            }
            out.push_str(&text);
        } else {
            out.push_str(&rest[..rest.len() - tail.len()]);
        }
        rest = tail;
    }
    out.push_str(rest);
    Ok(out)
}

#[test]
fn placeholders_are_non_recursive_and_never_rewrite_yaml() {
    let mut data = document_core::Document::new("ST", "A-1")
        .unwrap()
        .snapshot()
        .clone();
    data.metadata
        .insert("department".into(), "Отдел {{DocId}}".into());
    let doc = document_core::Document::restore(data, None).unwrap();
    let raw = "---\ndoc_type: ST\nnote: '{{DocId}}'\n---\n{{DocId}} · <% tp.frontmatter.domain %> · {{DepartmentName}} · {{X}}";
    assert_eq!(
        expand_template(raw, &doc).unwrap(),
        "---\ndoc_type: ST\nnote: '{{DocId}}'\n---\nA-1 · Отдел {{DocId}} · Отдел {{DocId}} · {{X}}"
    );
    assert!(expand_template(&format!("{raw}<% exec() %>"), &doc).is_err());
}
