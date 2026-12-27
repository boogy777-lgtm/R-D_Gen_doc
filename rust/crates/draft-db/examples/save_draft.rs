//! Insert with INPUT NEW_COPY NEW.md. Update adds the expected old document as OLD.md.
use draft_db::{load, save_copy};
use std::fs;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !(3..=4).contains(&args.len()) {
        return Err("expected INPUT NEW_COPY NEW.md [OLD.md]".into());
    }
    let input = args[0].as_ref();
    let destination = args[1].as_ref();
    let document = markdown::decode(&fs::read_to_string(&args[2])?)?;
    let old = if let Some(path) = args.get(3) {
        let expected = markdown::decode(&fs::read_to_string(path)?)?;
        let current = load(input, document.doc_id())?.ok_or("missing draft")?;
        if current.document() != &expected {
            return Err("current draft differs from expected version".into());
        }
        Some(current)
    } else {
        None
    };
    save_copy(input, destination, &document, old.as_ref())?;
    if load(destination, document.doc_id())?
        .ok_or("missing output")?
        .document()
        != &document
    {
        return Err("published document differs".into());
    }
    println!("Rust verified draft in the new copy");
    Ok(())
}
