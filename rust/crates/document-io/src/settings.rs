//! Workspace appsettings files are read-only inputs. Never open ConnectionStrings.DraftsDb.
//! Relative paths always resolve from the isolated workspace used by both clients.
use serde_json::{Value, json};

const LAYERS: [&str; 3] = [
    "appsettings.json",
    "appsettings.Development.json",
    ".rdgen-state/settings.json",
];

#[derive(Clone, Debug)]
pub struct Settings {
    pub factory: String,
    pub references: String,
    pub author: String,
    versions: [Option<String>; 3],
    overlay: Value,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            factory: "docs/_шаблоны".into(),
            references: "docs/_справочники".into(),
            author: String::new(),
            versions: Default::default(),
            overlay: json!({}),
        }
    }
}

fn inherit(
    field: &mut String,
    config: &Value,
    group: &str,
    name: &str,
    empty: bool,
) -> Result<(), String> {
    let Some(value) = config.get(group).and_then(|v| v.get(name)) else {
        return Ok(());
    };
    let text = value
        .as_str()
        .ok_or_else(|| format!("Проверьте строку {group}.{name} в настройках."))?
        .trim();
    if empty || !text.is_empty() {
        *field = text.to_owned();
    }
    Ok(())
}

impl Settings {
    fn apply(&mut self, index: usize, bytes: &[u8]) -> Result<(), String> {
        let layer: Value =
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
                .map_err(|e| format!("Проверьте JSON в {}. {e}", LAYERS[index]))?;
        if !layer.is_object()
            || ["FactoryPaths", "ReferenceData", "UserSettings"]
                .iter()
                .any(|key| layer.get(*key).is_some_and(|v| !v.is_object()))
        {
            return Err(format!("Проверьте разделы настроек в {}.", LAYERS[index]));
        }
        inherit(&mut self.factory, &layer, "FactoryPaths", "Root", false)?;
        inherit(&mut self.references, &layer, "ReferenceData", "Root", false)?;
        inherit(
            &mut self.author,
            &layer,
            "UserSettings",
            "DefaultAuthor",
            true,
        )?;
        self.versions[index] = Some(storage::digest(bytes));
        if index == 2 {
            self.overlay = layer;
        }
        Ok(())
    }

    pub fn save(mut self) -> Result<Self, String> {
        if self.factory.trim().is_empty()
            || self.references.trim().is_empty()
            || [&self.factory, &self.references, &self.author]
                .iter()
                .any(|s| s.chars().any(char::is_control))
        {
            return Err(
                "Укажите обе папки и проверьте, нет ли переноса строки в настройках.".into(),
            );
        }
        // Test a newly selected source before persisting its path. Keep the
        // working configuration usable when a share contains conflicting cards.
        let current = load()?;
        if self.factory.trim() != current.factory {
            crate::templates::validate_root(self.factory.trim())
                .map_err(|e| format!("Проверьте папку шаблонов. {e}"))?;
        }
        let root = self.references.trim();
        if root != current.references && root != "docs/_справочники" {
            storage::obsidian::inspect_read_only(std::path::Path::new(root))
                .map_err(|e| format!("Проверьте папку справочников. {e}"))?;
        }
        let writer = storage::Writer::acquire().map_err(|e| e.to_string())?;
        if load()?.versions != self.versions {
            return Err("Настройки изменились в другом окне. Перечитайте их и повторите.".into());
        }
        self.overlay["FactoryPaths"]["Root"] = self.factory.trim().into();
        self.overlay["ReferenceData"]["Root"] = self.references.trim().into();
        self.overlay["UserSettings"]["DefaultAuthor"] = self.author.trim().into();
        let data = serde_json::to_vec_pretty(&self.overlay).map_err(|e| e.to_string())?;
        writer
            .write_preferences(&data, self.versions[2].as_deref())
            .map_err(|e| e.to_string())?;
        self.apply(2, &data)?;
        Ok(self)
    }
}

pub fn load() -> Result<Settings, String> {
    let mut settings = Settings::default();
    for (index, path) in LAYERS.into_iter().enumerate() {
        if storage::checked(path)
            .map_err(|e| e.to_string())?
            .try_exists()
            .map_err(|e| e.to_string())?
        {
            settings.apply(
                index,
                &storage::read(path, 1024 * 1024).map_err(|e| e.to_string())?,
            )?;
        }
    }
    if storage::workspace_only() {
        // Check the settings actually used on every reload, including the
        // final comparison before publishing. The GUI may use external roots.
        for root in [&settings.factory, &settings.references] {
            storage::checked(root).map_err(|e| e.to_string())?;
        }
    }
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_only_layers_keep_unrelated_values_out_of_rust_settings() {
        let mut settings = Settings::default();
        settings.apply(0, br#"{"ConnectionStrings":{"DraftsDb":"DO_NOT_OPEN"},"FactoryPaths":{"Root":"A"},"UserSettings":{"DefaultAuthor":"Author"}}"#).unwrap();
        settings
            .apply(1, br#"{"ReferenceData":{"Root":"B"}}"#)
            .unwrap();
        settings
            .apply(2, br#"{"UserSettings":{"DefaultAuthor":""},"custom":true}"#)
            .unwrap();
        assert_eq!(settings.factory, "A");
        assert_eq!(settings.references, "B");
        assert_eq!(settings.author, "");
        assert_eq!(settings.overlay["custom"], true);
        assert!(settings.overlay.get("ConnectionStrings").is_none());
        assert!(settings.apply(0, b"wrong").is_err());
    }
}
