//! Run against an isolated copy with cargo run -p draft-db --example check_drafts -- INPUT NEW_COPY
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let source = args.next().ok_or("missing source path")?;
    let destination = args.next().ok_or("missing snapshot path")?;
    if args.next().is_some() {
        return Err("expected exactly two paths".into());
    }
    let report = draft_db::snapshot(source.as_ref(), destination.as_ref())?;
    if report != draft_db::inspect(destination.as_ref())? {
        return Err("published database differs".into());
    }
    for (name, table) in report {
        println!("{name} {}", table.rows);
    }
    Ok(())
}
