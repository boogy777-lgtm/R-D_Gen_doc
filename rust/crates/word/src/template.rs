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
