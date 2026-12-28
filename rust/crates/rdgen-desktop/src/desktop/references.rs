//! Only a new option list crosses the worker boundary. TextEdit, selection,
//! validation and document state remain on the UI thread.
use super::State;
use apple_kit::{Kit, Select, SelectOption};
use rune::{El, TextEdit, Tx, Waker};
use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use storage::{
    Writer,
    obsidian::{self, Report, Row},
};

const QUIET: Duration = Duration::from_millis(500);
const SAMPLE: Duration = Duration::from_millis(125);
type Update = Result<Report, String>;

#[derive(Default)]
struct Debounce {
    seen: Option<Result<String, String>>,
    since: Option<Instant>,
}

impl Debounce {
    fn ready(&mut self, now: Instant, stamp: Result<String, String>) -> bool {
        if self.seen.as_ref() != Some(&stamp) {
            self.seen = Some(stamp);
            self.since = Some(now);
        }
        if self.since.is_some_and(|t| now.duration_since(t) >= QUIET) {
            self.since = None;
            return true;
        }
        false
    }
}

struct Watch {
    sync: Sender<String>,
    updates: Receiver<Update>,
}

fn read() -> Update {
    let mut report = obsidian::inspect().map_err(|e| e.to_string())?;
    if !storage::checked("docs/_справочники")
        .map_err(|e| e.to_string())?
        .exists()
    {
        report.catalogs = obsidian::defaults().map_err(|e| e.to_string())?;
    }
    Ok(report)
}

fn worker(requests: Receiver<String>, updates: Sender<Update>, wake: Waker, root: String) {
    let external = (root != "docs/_справочники").then(|| std::path::Path::new(&root));
    let mut timer = Debounce::default();
    let mut last = None;
    let mut verified = Instant::now();
    loop {
        let now = Instant::now();
        let stamp = external.map_or_else(obsidian::stamp, obsidian::stamp_read_only);
        let change = timer.ready(now, stamp.map_err(|e| e.to_string()));
        // Full rescan catches editors that preserve modification time and length.
        if last.is_none()
            || change
            || (timer.since.is_none() && verified.elapsed() >= Duration::from_secs(5))
        {
            // The initial scan already reads this stamp. Don't scan 113 cards
            // again after 500 ms unless a later sample actually changes.
            timer.since = None;
            let update = external.map_or_else(read, |root| {
                obsidian::inspect_read_only(root).map_err(|e| e.to_string())
            });
            let id = update
                .as_ref()
                .map(|r| r.etag.clone())
                .map_err(Clone::clone);
            if last.as_ref() != Some(&id) {
                last = Some(id);
                if updates.send(update).is_err() {
                    break;
                }
                wake();
            }
            verified = Instant::now();
        }
        match requests.recv_timeout(SAMPLE) {
            Ok(_) if external.is_some() => continue,
            Ok(etag) => {
                let result = Writer::acquire()
                    .and_then(|w| w.sync_index(&etag))
                    .map_err(|e| e.to_string());
                last = result.as_ref().ok().map(|r| Ok(r.etag.clone()));
                if updates.send(result).is_err() {
                    break;
                }
                wake();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

#[derive(Default)]
pub(super) struct References {
    watch: Option<Watch>,
    pub(super) rows: BTreeMap<&'static str, Vec<Row>>,
    etag: String,
    pub(super) pending: usize,
    pub(super) error: Option<String>,
    pub(super) busy: bool,
    pub(super) open: Option<&'static str>,
}

impl References {
    pub(super) fn watching(&self) -> bool {
        self.watch.is_some()
    }

    pub(super) fn start(&mut self, wake: Waker, root: String) {
        self.pending = 0;
        self.busy = false;
        self.etag.clear();
        let (sync, requests) = mpsc::channel();
        let (sender, updates) = mpsc::channel();
        match std::thread::Builder::new()
            .name("rdgen-obsidian".into())
            .spawn(move || worker(requests, sender, wake, root))
        {
            Ok(_) => self.watch = Some(Watch { sync, updates }),
            Err(err) => self.error = Some(err.to_string()),
        }
    }

    /// Use the same parent code for the dependent picker and the document number.
    /// A saved department can be a Russian label or a legacy short code.
    pub(super) fn department_code(&self, name: &str) -> Option<&str> {
        let name = name.trim().to_uppercase();
        self.rows
            .get("departments")?
            .iter()
            .find(|r| r.label.to_uppercase() == name || r.code.to_uppercase() == name)
            .map(|r| r.parent.as_deref().unwrap_or(&r.code))
    }

    pub(super) fn sync(&mut self) {
        if let Some(watch) = &self.watch
            && !self.busy
            && !self.etag.is_empty()
        {
            self.busy = watch.sync.send(self.etag.clone()).is_ok();
        }
    }

    pub(super) fn poll(&mut self) -> bool {
        let Some(watch) = &self.watch else {
            return false;
        };
        let update = match watch.updates.try_recv() {
            Ok(update) => update,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => {
                self.watch = None;
                Err("Наблюдение остановлено. Перезапустите редактор.".into())
            }
        };
        self.busy = false;
        self.install(update);
        true
    }

    pub(super) fn install(&mut self, update: Update) {
        self.open = None;
        match update {
            Ok(report) => {
                self.etag = report.etag;
                self.pending = report.pending;
                self.rows = report.catalogs;
                self.error = None;
            }
            Err(msg) => self.error = Some(msg),
        }
    }
}

fn options<'a>(s: &'a State, field: &str) -> Vec<&'a Row> {
    let group = match field {
        "meta.department" | "meta.division_code" => "departments",
        "meta.discipline_code" => "disciplines",
        "meta.approver_role" => "roles",
        "meta.status" => "statuses",
        _ => return vec![],
    };
    let Some(rows) = s.references.rows.get(group) else {
        return vec![];
    };
    let parent = if field == "meta.division_code" {
        s.references
            .department_code(&s.inputs["meta.department"].text)
    } else {
        None
    };
    rows.iter()
        .filter(|r| match field {
            "meta.department" => r.parent.is_none(),
            "meta.division_code" => r
                .parent
                .as_deref()
                .zip(parent)
                .is_some_and(|(code, p)| code.eq_ignore_ascii_case(p)),
            _ => true,
        })
        .collect()
}

fn value<'a>(row: &'a Row, field: &str) -> &'a str {
    match field {
        "meta.department" => &row.label,
        // ObservableCollectionExtensions.GetChildId keeps the prefix on the
        // catalogue card only. C# uses the short segment in DivisionCode.
        "meta.division_code" => row
            .parent
            .as_deref()
            .and_then(|parent| row.code.strip_prefix(parent))
            .and_then(|suffix| suffix.strip_prefix('-'))
            .unwrap_or(&row.code),
        _ => &row.code,
    }
}

pub(super) fn choose(s: &mut State, field: &'static str, code: &str) {
    s.references.open = None;
    let Some(v) = options(s, field)
        .into_iter()
        .find(|r| r.code == code)
        .map(|r| value(r, field).to_owned())
    else {
        s.message = Err("Справочник изменён. Выберите значение заново.".into());
        return;
    };
    s.inputs.insert(field.into(), TextEdit::new(v));
    s.changed(field);
}

pub(super) fn picker(
    s: &State,
    k: &Kit,
    field: &'static str,
    label: &str,
    layer: &mut Vec<El>,
) -> El {
    let opts = options(s, field);
    let current = &s.inputs[field].text;
    let selected = opts
        .iter()
        .find(|r| value(r, field) == current || &r.code == current)
        .map(|r| r.code.as_str());
    let missing = !current.is_empty() && selected.is_none() && !s.references.rows.is_empty();
    let select = Select::options(
        format!("pick-{field}"),
        opts.iter().map(|r| {
            let item = SelectOption::new(&r.code, &r.label);
            if r.code != r.label {
                item.detail(&r.code)
            } else {
                item
            }
        }),
    )
    .label(format!("Выбор из справочника · {label}"))
    .current(selected)
    .current_label(selected.map(|_| "Из списка"))
    .placeholder(if missing {
        "Свой текст"
    } else {
        "Выбрать"
    })
    .disabled(opts.is_empty())
    .width(112.)
    .menu_width(354.)
    .open(s.references.open == Some(field))
    .on_toggle(move |s: &mut State| {
        s.references.open = (s.references.open != Some(field)).then_some(field)
    })
    .on_close(|s: &mut State| s.references.open = None)
    .on_choose(move |s: &mut State, id: &str, _: &mut Tx| choose(s, field, id))
    .build(k, layer);
    rune::row()
        .gap(6.)
        .w_full()
        .items_end()
        .child(
            super::form::input(s, k, field, label, 1)
                .grow(1.)
                .flex_basis(0.)
                .min_w(0.),
        )
        .child(select)
}

/// The Avalonia language options are not part of the Obsidian catalogues.
/// Keep custom values editable, including codes not listed in this menu.
pub(super) fn language(s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    const FIELD: &str = "meta.language_code";
    let items = [
        ("", "Русский без кода"),
        ("Eng", "Английский"),
        ("Rus", "Русский с кодом"),
        ("Eng-Rus", "Английский и русский"),
    ];
    let select = Select::options(
        "pick-language",
        items
            .into_iter()
            .map(|(code, name)| SelectOption::new(code, name)),
    )
    .label("Выбор языка")
    .width(152.)
    .menu_width(252.)
    .current(Some(&s.inputs[FIELD].text))
    .open(s.references.open == Some(FIELD))
    .on_toggle(|s: &mut State| {
        s.references.open = (s.references.open != Some(FIELD)).then_some(FIELD)
    })
    .on_close(|s: &mut State| s.references.open = None)
    .on_choose(|s: &mut State, id: &str, _: &mut Tx| {
        s.references.open = None;
        s.inputs.insert(FIELD.into(), TextEdit::new(id));
        s.changed(FIELD);
    })
    .build(k, layer);
    rune::row()
        .gap(6.)
        .w_full()
        .items_end()
        .child(
            super::form::input(s, k, FIELD, "Код языка", 1)
                .grow(1.)
                .min_w(0.)
                .flex_basis(0.),
        )
        .child(select)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_update_after_last_change() {
        let start = Instant::now();
        let mut d = Debounce::default();
        for (ms, stamp, ready) in [
            (0, "a", false),
            (497, "b", false),
            (996, "b", false),
            (997, "b", true),
            (1200, "b", false),
        ] {
            assert_eq!(
                d.ready(start + Duration::from_millis(ms), Ok(stamp.into())),
                ready
            );
        }
    }
}
