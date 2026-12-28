//! Optional allocation and latency probe. Run a fresh test process per size in a disposable directory.
//! Includes real Rune layout and events. Excludes GPU present and OS startup.
use super::*;
use stats_alloc::{INSTRUMENTED_SYSTEM, Region, StatsAlloc};
#[global_allocator]
static ALLOC: &StatsAlloc<std::alloc::System> = &INSTRUMENTED_SYSTEM;

fn memory_kib(key: &str) -> Option<usize> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find(|line| line.starts_with(key))?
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
    // Build the fixture outside the measured path. Avoid O(n²) setup at 5000 rows.
    use std::fmt::Write;
    let mut extra = String::new();
    for i in 0..count {
        writeln!(
            &mut extra,
            "## 4.{} Канал {i}\n\nПроверка сигнала с датчика давления.\n",
            i + 2
        )
        .unwrap();
    }
    let file = ws.save().unwrap();
    let source = fs::read_to_string(&file).unwrap();
    let offset = source.find("## 5 ").unwrap();
    let mut seeded = source;
    seeded.insert_str(offset, &extra);
    let input_sha256 = storage::digest(seeded.as_bytes());
    fs::write(&file, seeded).unwrap();
    let sections = ws.document().sections().len() + count;
    drop(ws);
    let mut samples = Vec::new();
    let iterations: usize = std::env::var("RDGEN_SAMPLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20);
    for i in 0..=iterations {
        let reg = Region::new(ALLOC);
        let start = Instant::now();
        rt.update(|s, _| {
            s.workspace.open(&file).unwrap();
            s.bind();
        });
        settle(&mut rt);
        let open = us(start);
        let open_alloc = reg.change().allocations;
        assert_eq!(rt.state.workspace.document().sections().len(), sections);
        click(&mut rt, "field-meta.title");
        let start = Instant::now();
        let reg = Region::new(ALLOC);
        rt.key(KeyEvent {
            mods: Mods::default(),
            key: Key::Text("Я".into()),
        });
        let event = us(start);
        let event_alloc = reg.change().allocations;
        // Preserve the settle() sequence while profiling its phases separately.
        rt.frame(0.);
        let first_frame = us(start);
        let frame_alloc = reg.change().allocations - event_alloc;
        let cache = rt.frame_cache_counts();
        rt.settle_all();
        let settled = us(start);
        rt.frame(1. / 60.);
        let input = us(start);
        let input_stats = reg.change();
        assert!(rt.state.workspace.document().title().contains('Я'));
        // Normal continuous input doesn't call settle_all() between frames.
        let start = Instant::now();
        let reg = Region::new(ALLOC);
        for letter in ["у", "з", "е", "л"] {
            rt.key(KeyEvent {
                mods: Mods::default(),
                key: Key::Text(letter.into()),
            });
            rt.frame(1. / 60.);
        }
        let burst = us(start);
        let burst_alloc = reg.change().allocations;
        assert!(rt.state.workspace.document().title().contains("Яузел"));
        let start = Instant::now();
        let reg = Region::new(ALLOC);
        tab(&mut rt, 3);
        until(&mut rt, |s| !s.preview.text.is_empty());
        let preview = us(start);
        let preview_alloc = reg.change().allocations;
        assert!(rt.state.preview.text.contains('Я'));
        let start = Instant::now();
        let reg = Region::new(ALLOC);
        let md = rt.state.workspace.preview().unwrap();
        let markdown = us(start);
        let markdown_alloc = reg.change().allocations;
        let start = Instant::now();
        let reg = Region::new(ALLOC);
        let (docx, _) = rt.state.workspace.export_form().unwrap();
        let release = us(start);
        let release_alloc = reg.change().allocations;
        assert_eq!(
            fs::read_to_string(Path::new(&docx).with_extension("md")).unwrap(),
            md
        );
        if i > 0 {
            samples.push(json!({
                "open": open, "input": input, "event": event, "frame": first_frame - event,
                "burst4": burst, "burst4_alloc": burst_alloc,
                "settle": settled - first_frame, "next_frame": input - settled,
                "memo_hits": cache.memo_hits, "memo_misses": cache.memo_misses,
                "paint_hits": cache.paint_hits, "paint_misses": cache.paint_misses,
                "event_alloc": event_alloc, "frame_alloc": frame_alloc,
                "input_alloc": input_stats.allocations, "input_realloc": input_stats.reallocations,
                "input_bytes": input_stats.bytes_allocated, "open_alloc": open_alloc,
                "preview": preview, "preview_alloc": preview_alloc, "markdown": markdown,
                "markdown_alloc": markdown_alloc, "release": release, "release_alloc": release_alloc,
                "rss": memory_kib("VmRSS:"), "peak_kib": memory_kib("VmHWM:")
            }));
        }
    }
    println!(
        "RDGEN_TIMING {}",
        json!({"input_sha256":input_sha256,"extra_children":count,"first_frame_us":first,"sample_us":samples})
    );
}
