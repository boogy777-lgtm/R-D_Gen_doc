//! Optional Release probe. Run a fresh test process per size in a disposable directory.
//! Includes real Rune layout and events. Excludes GPU present and OS startup.
use super::*;

fn rss_kib() -> Option<usize> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find(|line| line.starts_with("VmRSS:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

fn us(start: Instant) -> u128 {
    start.elapsed().as_micros()
}

#[test]
#[ignore = "explicit performance run on generated fixtures"]
fn rune_session() {
    let count: usize = std::env::var("RDGEN_BENCH_CHILDREN")
        .unwrap()
        .parse()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    let start = Instant::now();
    let mut rt = runtime();
    let first = us(start);
    let mut ws = Workspace::default();
    let job: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../Migration/fixtures/release.json"
    ))
    .unwrap();
    for cmd in serde_json::from_value::<Vec<Command>>(job["ops"].clone()).unwrap() {
        ws.apply(cmd).unwrap();
    }
    for i in 0..count {
        ws.apply(Command::Add {field:"body.sections".into(),parent_id:Some("s4".into()),reference:None,value:json!({"title":format!("Канал {i}"),"body":"Проверка сигнала с датчика давления."})}).unwrap();
    }
    let file = ws.save().unwrap();
    drop(ws);
    let mut samples = Vec::new();
    for i in 0..10 {
        let start = Instant::now();
        rt.update(|s, _| {
            s.workspace.open(&file).unwrap();
            s.bind();
        });
        settle(&mut rt);
        let open = us(start);
        click(&mut rt, "field-meta.title");
        let start = Instant::now();
        key(&mut rt, Key::Text("Я".into()));
        let input = us(start);
        assert!(rt.state.workspace.document().title().contains('Я'));
        let start = Instant::now();
        tab(&mut rt, 3);
        until(&mut rt, |s| !s.preview.text.is_empty());
        let preview = us(start);
        assert!(rt.state.preview.text.contains('Я'));
        let start = Instant::now();
        let md = rt.state.workspace.preview().unwrap();
        let markdown = us(start);
        let start = Instant::now();
        let (docx, _) = rt.state.workspace.export_form().unwrap();
        let release = us(start);
        assert_eq!(
            fs::read_to_string(Path::new(&docx).with_extension("md")).unwrap(),
            md
        );
        if i > 0 {
            samples.push(json!({"open":open,"input":input,"preview":preview,"markdown":markdown,"release":release,"rss":rss_kib()}));
        }
    }
    println!(
        "RDGEN_TIMING {}",
        json!({"extra_children":count,"first_frame_us":first,"sample_us":samples})
    );
}
