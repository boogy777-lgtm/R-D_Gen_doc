//! Obsidian Bases are query definitions, not materialized lists of documents.
//! Provision missing defaults only. Disk content, including edited views, wins.
use crate::{Error, Result, Writer, atomic, checked, digest, read};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;

const SEED: &str = include_str!("obsidian-v1.json");
const GROUPS: [(&str, &str); 5] = [
    ("types", "типы_документов"),
    ("departments", "подразделения"),
    ("statuses", "статусы"),
    ("roles", "роли"),
    ("disciplines", "дисциплины"),
];
const RESERVED: &str = "_справочники/дисциплины/CON.md";
const MAX_FILE: u64 = 1024 * 1024;
const MAX_ENTRIES: usize = 2048;

#[derive(Debug, Serialize)]
pub struct Row {
    pub code: String,
    pub label: String,
    #[serde(skip)]
    pub parent: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub etag: String,
    pub pending: usize,
    pub created: usize,
    pub customized: Vec<String>,
    pub counts: BTreeMap<&'static str, usize>,
    pub skipped_windows_device: &'static str,
    #[serde(skip)]
    pub catalogs: BTreeMap<&'static str, Vec<Row>>,
}

#[derive(Default, Deserialize)]
struct Fields {
    doc_type: Option<String>,
    department: Option<String>,
    parent: Option<String>,
    label: Option<String>,
}

// C# reads roles and disciplines from filenames and type/department codes from
// front matter. Do not rewrite unknown YAML, comments, links or the note body.
fn row(group: &str, path: &str, bytes: &[u8]) -> Result<Row> {
    let invalid = || Error::Reference(path.to_string());
    let stem = path.rsplit('/').next().ok_or_else(invalid)?;
    let fallback = stem.get(..stem.len() - 3).ok_or_else(invalid)?;
    let fields = if matches!(group, "types" | "departments") {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| invalid())?
            .trim_start_matches('\u{feff}')
            .replace("\r\n", "\n");
        let body = text.strip_prefix("---\n").ok_or_else(invalid)?;
        let end = body
            .split_inclusive('\n')
            .take_while(|line| line.trim_end() != "---")
            .map(str::len)
            .sum::<usize>();
        if end == body.len() {
            return Err(invalid());
        }
        serde_saphyr::from_str::<Fields>(&body[..end]).map_err(|_| invalid())?
    } else {
        Fields::default()
    };
    let code = match group {
        "types" => fields.doc_type,
        "departments" => fields.department,
        _ => None,
    }
    .unwrap_or_else(|| fallback.to_owned());
    if code.trim().is_empty() || code.len() > 256 || code.chars().any(char::is_control) {
        return Err(invalid());
    }
    Ok(Row {
        parent: fields.parent.filter(|v| !v.is_empty()),
        label: fields.label.unwrap_or_else(|| code.clone()),
        code,
    })
}

fn render(path: &str, text: &str) -> String {
    // Match StringBuilder.AppendLine, UTF-8 BOM and C# TrimEnd() + "\n".
    let text = if cfg!(windows) {
        if path.ends_with(".md") {
            text.trim_end_matches('\n').replace('\n', "\r\n") + "\n"
        } else {
            text.replace('\n', "\r\n")
        }
    } else {
        text.to_owned()
    };
    format!("\u{feff}{text}")
}

type Hashes = BTreeMap<String, String>;

struct Snapshot {
    report: Report,
    missing: BTreeMap<String, String>,
    hashes: Hashes,
}

// Keep Windows-equivalent filenames unambiguous in vaults prepared on Unix.
fn collect_files(seed: &BTreeMap<String, String>) -> Result<BTreeSet<String>> {
    let mut files = BTreeSet::from_iter(seed.keys().cloned());
    let mut names = BTreeMap::new();
    for file in &files {
        for name in
            std::iter::once(file.as_str()).chain(file.match_indices('/').map(|(i, _)| &file[..i]))
        {
            names.insert(name.to_uppercase(), name.to_owned());
        }
    }
    let parents = GROUPS.map(|(_, folder)| format!("_справочники/{folder}/"));
    for prefix in ["", "_справочники/"]
        .into_iter()
        .chain(parents.iter().map(String::as_str))
    {
        let path = checked(format!("docs/{prefix}").trim_end_matches('/'))?;
        if !path.try_exists()? {
            continue;
        }
        for entry in fs::read_dir(path)? {
            let name = entry?.file_name().into_string().map_err(|_| Error::Path)?;
            let file = format!("{prefix}{name}");
            let key = file.to_uppercase();
            if let Some(expected) = names.get(&key) {
                if expected != &file {
                    return Err(Error::Reference(file));
                }
            } else if parents.iter().any(|p| p == prefix)
                && key.ends_with(".MD")
                && file != RESERVED
            {
                names.insert(key, file.clone());
                files.insert(file);
                if files.len() > MAX_ENTRIES {
                    return Err(Error::Limit);
                }
            }
        }
    }
    Ok(files)
}

fn scan() -> Result<Snapshot> {
    let seed: BTreeMap<String, String> = serde_json::from_str(SEED)?;
    let files = collect_files(&seed)?;
    let mut catalogs = BTreeMap::from(GROUPS.map(|(group, _)| (group, Vec::<Row>::new())));
    let mut codes = BTreeSet::new();
    let mut occupied = BTreeMap::new();
    let mut hashes = Hashes::new();
    let mut customized = vec![];
    let mut missing = BTreeMap::new();
    let mut total = 0;
    for file in files {
        let disk = format!("docs/{file}");
        let expected = seed.get(&file).map(|s| render(&file, s));
        let path = checked(&disk)?;
        if !path.try_exists()? {
            missing.insert(file, expected.ok_or(Error::Conflict)?);
            continue;
        }
        if !path.is_file() {
            return Err(Error::Path);
        }
        let bytes = read(&disk, MAX_FILE)?;
        total += bytes.len();
        if total > 16 * 1024 * 1024 {
            return Err(Error::Limit);
        }
        if let Some((group, folder)) = GROUPS
            .iter()
            .find(|(_, folder)| file.starts_with(&format!("_справочники/{folder}/")))
        {
            let item = row(group, &file, &bytes)?;
            if !codes.insert((*group, item.code.to_uppercase())) {
                return Err(Error::Reference(file));
            }
            occupied.insert(
                format!("_справочники/{folder}/{}.md", item.code).to_uppercase(),
                file.clone(),
            );
            catalogs.get_mut(group).expect("known group").push(item);
        }
        if expected.as_ref().is_some_and(|s| s.as_bytes() != bytes) {
            customized.push(file.clone());
        }
        hashes.insert(file, digest(&bytes));
    }

    // A renamed card can still supply a built-in code. Do not insert it twice.
    missing.retain(|name, _| {
        if let Some(actual) = occupied.get(&name.to_uppercase()) {
            customized.push(actual.clone());
            return false;
        }
        true
    });

    customized.sort_unstable();
    customized.dedup();

    // Match ReferenceDataService.GetDisciplineCodesAsync, including the reserved
    // Win32 device CON. Defaults come from the same C# snapshot as the files.
    add_disciplines(&seed, catalogs.get_mut("disciplines").expect("known group"));
    for entries in catalogs.values_mut() {
        entries.sort_by(|a, b| a.code.cmp(&b.code));
    }

    let seed_hash = digest(SEED.replace("\r\n", "\n").as_bytes());
    let etag = digest(&serde_json::to_vec(&(seed_hash, &hashes))?);
    let counts = catalogs.iter().map(|(&k, v)| (k, v.len())).collect();
    let report = Report {
        etag,
        pending: missing.len(),
        created: 0,
        customized,
        counts,
        skipped_windows_device: RESERVED,
        catalogs,
    };
    Ok(Snapshot {
        report,
        missing,
        hashes,
    })
}

/// Read-only defaults for an empty vault. Never provision files during a read.
pub fn defaults() -> Result<BTreeMap<&'static str, Vec<Row>>> {
    let seed: BTreeMap<String, String> = serde_json::from_str(SEED)?;
    let mut catalogs = BTreeMap::new();
    for (group, folder) in GROUPS {
        let prefix = format!("_справочники/{folder}/");
        let mut rows = seed
            .iter()
            .filter(|(name, _)| name.starts_with(&prefix))
            .map(|(name, body)| row(group, name, body.as_bytes()))
            .collect::<Result<Vec<_>>>()?;
        if group == "disciplines" {
            add_disciplines(&seed, &mut rows);
        }
        rows.sort_by(|a, b| a.code.cmp(&b.code));
        catalogs.insert(group, rows);
    }
    Ok(catalogs)
}

fn add_disciplines(seed: &BTreeMap<String, String>, rows: &mut Vec<Row>) {
    for code in seed["_справочники/дисциплины.md"]
        .lines()
        .filter_map(|line| line.strip_prefix("- "))
    {
        if !rows.iter().any(|r| r.code.eq_ignore_ascii_case(code)) {
            rows.push(Row {
                code: code.into(),
                label: code.into(),
                parent: None,
            });
        }
    }
}

/// A change notification hint only. The publication guard always uses a full content hash.
pub fn stamp() -> Result<String> {
    let mut entries = BTreeMap::new();
    for file in collect_files(&BTreeMap::new())? {
        let meta = fs::metadata(checked(&format!("docs/{file}"))?)?;
        entries.insert(file, (meta.len(), meta.modified()?));
    }
    Ok(digest(&serde_json::to_vec(&entries)?))
}

/// Use in-memory defaults only if a vault has not been initialized yet.
pub fn inspect_with_defaults() -> Result<Report> {
    let mut report = inspect()?;
    if !checked("docs/_справочники")?.try_exists()? {
        report.catalogs = defaults()?;
    }
    Ok(report)
}

pub fn department_code<'a>(
    rows: &'a BTreeMap<&'static str, Vec<Row>>,
    name: &str,
) -> Option<&'a str> {
    let name = name.trim().to_uppercase();
    rows.get("departments")?
        .iter()
        .find(|r| r.label.to_uppercase() == name || r.code.to_uppercase() == name)
        .map(|r| r.parent.as_deref().unwrap_or(&r.code))
}

pub fn inspect() -> Result<Report> {
    Ok(scan()?.report)
}

/// Synchronizing a new vault can create the same 113 files as bootstrap.
/// All clients wait for initialization, then check the caller's original
/// etag under the writer lock. Ordinary document writes keep their shorter wait.
pub fn sync(if_match: &str) -> Result<Report> {
    Writer::acquire_for_initialization()?.sync_index(if_match)
}

impl Writer {
    /// Each create is atomic and refuses to replace an unexpected file.
    /// On interruption, scan again and resume only the missing files.
    pub fn sync_index(&self, if_match: &str) -> Result<Report> {
        let snapshot = scan()?;
        if snapshot.report.etag != if_match {
            return Err(Error::Conflict);
        }
        self.publish_missing(snapshot)
    }

    /// Bootstrap already holds the workspace lock. Use one scan for the
    /// common no-op case, retaining create-only writes and verification.
    pub fn provision_index(&self) -> Result<Report> {
        self.publish_missing(scan()?)
    }

    fn publish_missing(&self, snapshot: Snapshot) -> Result<Report> {
        let Snapshot {
            report,
            missing,
            mut hashes,
        } = snapshot;
        let created = missing.len();
        if created == 0 {
            return Ok(report);
        }
        for (file, content) in missing {
            let disk = format!("docs/{file}");
            let path = checked(&disk)?;
            fs::create_dir_all(path.parent().ok_or(Error::Path)?)?;
            let result = atomic(&checked(&disk)?, content.as_bytes(), false);
            if matches!(&result, Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::AlreadyExists)
            {
                return Err(Error::Conflict);
            }
            result?;
            hashes.insert(file, digest(content.as_bytes()));
        }
        let mut after = scan()?;
        if after.hashes != hashes || after.report.pending != 0 {
            return Err(Error::Conflict);
        }
        after.report.created = created;
        Ok(after.report)
    }
}

/// Alternate read-only directory chosen by the desktop user. The built-in
/// sync writer intentionally has no way to address it. No change of process CWD.
fn external_cards(
    root: &std::path::Path,
) -> Result<BTreeMap<(&'static str, String), std::path::PathBuf>> {
    crate::external_checked(root)?;
    let mut files = BTreeMap::new();
    for (group, folder) in GROUPS {
        let path = root.join(folder);
        if !path.try_exists()? {
            continue;
        }
        crate::external_checked(&path)?;
        for entry in fs::read_dir(path)? {
            let item = entry?;
            let name = item.file_name().into_string().map_err(|_| Error::Path)?;
            if !crate::is_markdown(&name) || !crate::safe_name(&name) {
                continue;
            }
            crate::external_checked(&item.path())?;
            files.insert((group, name), item.path());
            if files.len() > MAX_ENTRIES {
                return Err(Error::Limit);
            }
        }
    }
    if files.is_empty() {
        return Err(Error::Reference(
            "Проверьте папку справочников и файлы Markdown.".into(),
        ));
    }
    Ok(files)
}

pub fn stamp_read_only(root: &std::path::Path) -> Result<String> {
    let mut stamp = Vec::new();
    for (name, path) in external_cards(root)? {
        let meta = fs::metadata(path)?;
        stamp.push((name, meta.len(), meta.modified()?));
    }
    Ok(digest(&serde_json::to_vec(&stamp)?))
}

pub fn inspect_read_only(root: &std::path::Path) -> Result<Report> {
    let mut catalogs = BTreeMap::from(GROUPS.map(|(group, _)| (group, Vec::<Row>::new())));
    let mut codes = BTreeSet::new();
    let mut hashes = Vec::new();
    let mut total = 0;
    for ((group, name), path) in external_cards(root)? {
        let bytes = crate::external_read(&path, MAX_FILE)?;
        total += bytes.len();
        if total > 16 * 1024 * 1024 {
            return Err(Error::Limit);
        }
        let item = row(group, &name, &bytes)?;
        if !codes.insert((group, item.code.to_uppercase())) {
            return Err(Error::Reference(name));
        }
        hashes.push((group, name, digest(&bytes)));
        catalogs.get_mut(group).expect("known group").push(item);
    }
    for rows in catalogs.values_mut() {
        rows.sort_by(|a, b| a.code.cmp(&b.code));
    }
    Ok(Report {
        etag: digest(&serde_json::to_vec(&hashes)?),
        pending: 0,
        created: 0,
        customized: vec![],
        counts: catalogs.iter().map(|(&k, v)| (k, v.len())).collect(),
        skipped_windows_device: RESERVED,
        catalogs,
    })
}

#[cfg(test)]
mod external_tests {
    use super::*;
    #[test]
    fn read_only_vault_is_bounded_and_never_provisioned() {
        let dir = tempfile::tempdir().unwrap();
        let statuses = dir.path().join("статусы");
        fs::create_dir(&statuses).unwrap();
        let file = statuses.join("Согласован.md");
        fs::write(&file, "Первый").unwrap();
        let before = inspect_read_only(dir.path()).unwrap();
        assert_eq!(before.pending, 0);
        assert_eq!(before.catalogs["statuses"][0].code, "Согласован");
        fs::write(&file, "Второй").unwrap();
        assert_ne!(before.etag, inspect_read_only(dir.path()).unwrap().etag);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
