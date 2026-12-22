//! Read-only developer preview. No selectors prints the validated catalog.
use anyhow::{Context, Result, ensure};
use larp_launcher::mod_plan::{
    MAX_MANIFEST_BYTES, MAX_PACKAGE_BYTES, index, inspect, plan, publisher::MAX_SIGNATURE_BYTES,
};
use std::{env, fs::File, io::Read};

fn read(path: &str, limit: usize) -> Result<Vec<u8>> {
    let file = File::open(path)?;
    ensure!(file.metadata()?.is_file(), "Select a regular file");
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "File exceeds preview limit");
    Ok(bytes)
}

fn main() -> Result<()> {
    let mut args = env::args().skip(1).peekable();
    let path = args
        .next()
        .context("Usage: mod_plan MANIFEST [--package ZIP] [SELECTION ...] or mod_plan --index INDEX SIGNATURE VERSION [ID ...]")?;
    if path == "--index" {
        let path = args.next().context("Missing index path")?;
        let signature = args.next().context("Missing signature path")?;
        let version = args.next().context("Missing expected Six Mods version")?;
        let catalog = index::inspect(
            &String::from_utf8(read(&path, MAX_MANIFEST_BYTES)?)?,
            &String::from_utf8(read(&signature, MAX_SIGNATURE_BYTES)?)?,
            &version,
        )?;
        let selections: Vec<_> = args.collect();
        if selections.is_empty() {
            println!("{}", serde_json::to_string_pretty(&catalog)?);
        } else {
            println!(
                "{}",
                serde_json::to_string_pretty(&catalog.plan(&selections)?)?
            );
        }
        return Ok(());
    }
    let text = String::from_utf8(read(&path, MAX_MANIFEST_BYTES)?)?;
    let manifest = inspect(&text)?;
    if args.peek().is_some_and(|a| a == "--package") {
        args.next();
        let package = args.next().context("Missing ZIP path")?;
        manifest.verify_package(&read(&package, MAX_PACKAGE_BYTES)?)?;
        eprintln!(
            "Package digest, declared members and tool digests checked. Publisher unverified."
        );
    }
    let selections: Vec<_> = args.collect();
    if selections.is_empty() {
        println!("{}", serde_json::to_string_pretty(&manifest)?);
    } else {
        println!(
            "{}",
            serde_json::to_string_pretty(&plan(&text, &selections)?)?
        );
    }
    Ok(())
}
