//! DocumentNumberingService and MetadataSyncCoordinator propose a code. They
//! never reserve a filename or rename an imported file.
use crate::Document;

impl Document {
    /// Caller resolves the department against the current Obsidian snapshot.
    /// When no card matches, allow the legacy short code used by Avalonia.
    pub fn proposed_id(&self, kind: &str, department: Option<&str>, sequence: u32) -> String {
        if kind.eq_ignore_ascii_case("Basis") {
            // Avalonia uses DateTime.Now. Keep UTC as a fallback on systems
            // that cannot report their offset at the current instant.
            let year = time::OffsetDateTime::now_local()
                .unwrap_or_else(|_| time::OffsetDateTime::now_utc())
                .year();
            return format!("BC-{year}-{sequence:03}");
        }
        let department = department
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                let name = self.meta("department").trim();
                if !name.is_empty()
                    && name.chars().count() <= 10
                    && name
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
                {
                    name.split_once('-').map_or(name, |(parent, _)| parent)
                } else {
                    "QHSE"
                }
            })
            .to_uppercase();
        let enabled = |field: &str, code: &str| {
            if self
                .snapshot()
                .metadata
                .get(field)
                .and_then(serde_json::Value::as_bool)
                == Some(true)
            {
                self.meta(code).trim()
            } else {
                ""
            }
        };
        let mut result = format!("{}-RUS-BUR-{department}", kind.to_uppercase());
        let division = enabled("division_enabled", "division_code").to_uppercase();
        // Keep cards from older catalogues that carry an explicit parent prefix.
        let division = division
            .strip_prefix(&department)
            .and_then(|s| s.strip_prefix('-'))
            .unwrap_or(&division);
        let discipline = enabled("discipline_enabled", "discipline_code").to_uppercase();
        for code in [division, discipline.as_str()] {
            if !code.is_empty() {
                result.push('-');
                result.push_str(code);
            }
        }
        result.push_str(&format!("-{sequence:03}"));
        result.push_str(&enabled("index_enabled", "index_code").to_uppercase());
        let language = enabled("language_enabled", "language_code");
        if !language.is_empty() {
            result.push('-');
            result.push_str(language);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use crate::{Command, Document};
    #[test]
    fn code_suggestion_preserves_source_and_omits_disabled_options() {
        let mut doc = Document::new("ST", "Оригинал").unwrap();
        for (field, value) in [
            ("division", "SD-NNB"),
            ("discipline", "pro"),
            ("language", "Eng-Rus"),
            ("index", "a"),
        ] {
            doc.apply(Command::Set {
                field: format!("meta.{field}_code"),
                value: value.into(),
            })
            .unwrap();
            doc.apply(Command::Set {
                field: format!("meta.{field}_enabled"),
                value: true.into(),
            })
            .unwrap();
        }
        assert_eq!(
            doc.proposed_id("Policy", Some("sd"), 42),
            "POLICY-RUS-BUR-SD-NNB-PRO-042A-Eng-Rus"
        );
        doc.apply(Command::Set {
            field: "meta.index_enabled".into(),
            value: false.into(),
        })
        .unwrap();
        assert_eq!(
            doc.proposed_id("WM", Some("SD"), 1024),
            "WM-RUS-BUR-SD-NNB-PRO-1024-Eng-Rus"
        );
        let basis = doc.proposed_id("Basis", None, 2);
        assert!(basis.starts_with("BC-") && basis.ends_with("-002"));
        assert_eq!(doc.doc_id(), "Оригинал");
    }
}
