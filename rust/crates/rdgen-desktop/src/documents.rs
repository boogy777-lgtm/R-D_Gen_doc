use std::borrow::Cow;

use apple_kit::{self as ui, Cell, Kit, MenuItem, SortDir, Table, TableColumn, TableState};
use rune::{El, PointerPress, TextEdit, Tx, text};

use super::Gallery;

// Synthetic rows only. Production rows come from the Markdown store in M4.
type Row = [&'static str; 5];
const COLUMNS: Row = [
    "Код документа",
    "Название",
    "Ревизия",
    "Дата введения",
    "Обновлён",
];
const SAMPLES: [Row; 3] = [
    [
        "ST-001",
        "Проверка комплекта документации",
        "01",
        "2026-03-16",
        "2026-03-12",
    ],
    [
        "ST-002",
        "Входной контроль",
        "02",
        "2026-03-01",
        "2026-02-26",
    ],
    [
        "PM-001",
        "Порядок испытаний",
        "03",
        "2026-02-10",
        "2026-02-09",
    ],
];

pub struct Documents {
    table: TableState,
    search: TextEdit,
    visible: Vec<Row>,
    pub menu: Option<(&'static str, PointerPress)>,
    opened: Option<Row>,
}

impl Default for Documents {
    fn default() -> Self {
        Self {
            table: TableState::new(),
            search: TextEdit::default(),
            visible: SAMPLES.to_vec(),
            menu: None,
            opened: None,
        }
    }
}

impl Documents {
    fn filter(&mut self) {
        let q = self.search.text.trim().to_lowercase();
        self.visible.clear();
        self.visible.extend(
            SAMPLES
                .into_iter()
                .filter(|r| r[..2].iter().any(|field| field.to_lowercase().contains(&q))),
        );
        self.table.reset_selection();
        if let Some((name, dir)) = self.table.sort() {
            sort(&mut self.visible, name, dir);
        }
    }

    fn open(&mut self, id: &str) {
        self.opened = self.visible.iter().find(|r| r[0] == id).copied();
        self.menu = None;
    }
}

fn column_id(key: &str) -> usize {
    COLUMNS
        .iter()
        .position(|v| *v == key)
        .expect("known column")
}

fn sort(rows: &mut [Row], key: &str, dir: SortDir) {
    let i = column_id(key);
    rows.sort_by(|a, b| dir.apply(a[i].cmp(b[i])));
}

pub fn view(s: &Gallery, k: &Kit, layer: &mut Vec<El>) -> El {
    let d = &s.documents;
    let search = ui::search_field(k, &d.search, "Поиск по коду или названию")
        .on_edit(|s: &mut Gallery| &mut s.documents.search)
        .on_change(|s: &mut Gallery, _| s.documents.filter())
        .build(k);
    let search = ui::input_frame(k, search, true).key("search");
    let mut table = Table::new(
        |s: &Gallery| &s.documents.table,
        |s: &mut Gallery| &mut s.documents.table,
        |s: &Gallery| s.documents.visible.len(),
        |s: &Gallery, i| Cow::Borrowed(s.documents.visible[i][0]),
    )
    .key("documents")
    .name("Документы");
    for (i, key) in COLUMNS.into_iter().enumerate() {
        let col = TableColumn::new(key, key).sortable();
        table = table.column(if i == 1 {
            col.flex(1.0).min(125.0)
        } else {
            col.width([145.0, 0.0, 105.0, 155.0, 130.0][i]).min(80.0)
        });
    }
    let table = table
        .cell(|s, i, key| Cell::text(s.documents.visible[i][column_id(key)]))
        .row(|s, i, row| {
            let code = s.documents.visible[i][0];
            row.on_secondary_press(move |s: &mut Gallery, p, _| {
                s.documents.table.select(code);
                s.documents.menu = Some((code, p));
            })
        })
        .on_sort(|s, key, dir, _| sort(&mut s.documents.visible, key, dir))
        .on_open(|s, id, _| s.documents.open(id))
        .scroll_bar(true)
        .zebra(true)
        .build(s, k)
        .grow(1.0)
        .min_h(0.0);
    if let Some([id, title, rev, date, modified]) = d.opened {
        ui::Dialog::new("sample-card", format!("{id} · {title}"))
            .open(true)
            .fit()
            .width(460.0)
            .close_label("Закрыть")
            .description(format!(
                "Ревизия {rev}  ·  Дата введения {date}  ·  Обновлён {modified}"
            ))
            .on_close_tx(|s: &mut Gallery, tx| {
                s.documents.opened = None;
                tx.focus("documents", true);
            })
            .build(k, layer);
    }
    let code = d.menu.map(|m| m.0).unwrap_or_default();
    let panel = ui::panel(k)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(search)
        .child(table)
        .child(
            text(match d.opened {
                Some(row) => format!("Открыт образец «{}»", row[1]),
                None => format!(
                    "Найдено документов — {}. Enter или двойной щелчок открывает образец.",
                    d.visible.len()
                ),
            })
            .color(k.c.text_muted)
            .font(k.ty.text_small),
        );
    ui::context_menu("actions", panel, d.menu.map(|m| m.1))
        .item(
            MenuItem::new("Открыть образец")
                .on_select(move |s: &mut Gallery| s.documents.open(code)),
        )
        .item(
            MenuItem::new("Копировать код").on_select_tx(move |s: &mut Gallery, tx: &mut Tx| {
                tx.copy(code);
                s.documents.menu = None;
            }),
        )
        .on_close(|s: &mut Gallery| s.documents.menu = None)
        .build(k, layer)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keyboard_opens_the_selected_row_and_escape_closes_it() {
        use rune::{Env, Key, KeyEvent, Mods, Runtime};
        let mut rt = Runtime::new(
            Gallery::default(),
            crate::view,
            (900.0, 600.0),
            Env::new(false, 1.0),
        );
        rt.update(|s, _| s.set_tab(2));
        rt.frame(0.0);
        rt.update(|_, tx| tx.focus("documents", true));
        rt.frame(0.0);
        for key in [Key::Home, Key::Down, Key::Enter] {
            rt.key(KeyEvent {
                key,
                mods: Mods::default(),
            });
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.state.documents.opened, Some(SAMPLES[1]));
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.documents.opened.is_none());
    }

    #[test]
    fn search_keeps_sort_and_drops_stale_selection() {
        let mut d = Documents::default();
        d.table.select("PM-001");
        d.table.set_sort(COLUMNS[0], SortDir::Descending);
        d.search = TextEdit::new(" st- ");
        d.filter();
        assert_eq!(d.visible, vec![SAMPLES[1], SAMPLES[0]]);
        assert_eq!(d.table.selected_len(), 0);
        d.search = TextEdit::new("КОНТРОЛЬ");
        d.filter();
        assert_eq!(d.visible, vec![SAMPLES[1]]);
        d.open("PM-001");
        assert_eq!(d.opened, None);
        d.open("ST-002");
        assert_eq!(d.opened, Some(SAMPLES[1]));
    }
}
