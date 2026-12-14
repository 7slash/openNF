//! cargo run --release --locked --example scan_bench -- [repetitions] [--backups]
mod fixtures;

use anyhow::{Result, ensure};
use fixtures::{DAYS, MEMBERS, NOTES, PHOTOS, PROJECTS};
use opennf::{
    engine::{Catalog, Library, ScanOptions},
    media::Kind,
};
use std::{
    collections::HashSet,
    env, fs,
    hash::{DefaultHasher, Hasher},
    path::PathBuf,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn validate(lib: &Library, catalog: &Catalog, backups: bool) -> Result<()> {
    let items = lib.items()?;
    let projects = PROJECTS * if backups { DAYS } else { 1 };
    let expected =
        1 + if backups { DAYS } else { 0 } + projects * (1 + PHOTOS + 4 + NOTES + 3 + 1 + MEMBERS);
    ensure!(
        catalog.count == expected && items.len() == expected && catalog.skipped == 0,
        "expected {expected} entries and no skips, got {} and {}",
        items.len(),
        catalog.skipped
    );
    let mut distinct = HashSet::new();
    let mut thumbnails = 0;
    let mut document_previews = 0;
    let mut metadata = 0;
    let mut archived = 0;
    for item in items {
        archived += usize::from(item.archived);
        metadata += usize::from(!item.details.is_empty());
        if item.kind == Kind::Image {
            ensure!(item.details.starts_with("Dimensions: "));
            let path = item.thumbnail.as_ref().expect("missing image preview");
            let thumb = image::open(path)?;
            ensure!(thumb.width() == 640 && (426..=480).contains(&thumb.height()));
            let mut hash = DefaultHasher::new();
            hash.write(thumb.as_bytes());
            distinct.insert(hash.finish());
            thumbnails += 1;
        } else if cfg!(target_os = "macos")
            && !item.archived
            && matches!(item.kind, Kind::Document | Kind::Code | Kind::Design)
            && item.path.extension().is_some_and(|ext| ext != "docx")
        {
            let thumb = image::open(
                item.thumbnail
                    .as_ref()
                    .expect("missing text or SVG preview"),
            )?;
            ensure!(thumb.width().max(thumb.height()) == 640);
            document_previews += 1;
        }
    }
    let unique = PROJECTS + if backups { DAYS - 1 } else { 0 };
    ensure!(
        distinct.len() == unique * (PHOTOS + 4),
        "unexpected preview reuse"
    );
    ensure!(thumbnails == projects * (PHOTOS + 4));
    if cfg!(target_os = "macos") {
        ensure!(document_previews == projects * (NOTES * 5 / 6));
    }
    // txt, md, csv and rs files have excerpts. SVG and binary data don't.
    ensure!(metadata == projects * (PHOTOS + 4 + NOTES * 4 / 6 + 2));
    ensure!(archived == projects * (MEMBERS + 1));
    Ok(())
}

fn main() -> Result<()> {
    let mut runs = None;
    let mut backups = false;
    for arg in env::args().skip(1) {
        if arg == "--backups" {
            backups = true;
        } else {
            ensure!(runs.is_none(), "expected one repetition count");
            runs = Some(arg.parse::<usize>()?);
        }
    }
    let runs = runs.unwrap_or(3);
    ensure!(runs > 0, "expected a positive repetition count");
    let path = env::temp_dir().join(format!("opennf-scan-bench-{}", std::process::id()));
    fs::create_dir(&path)?;
    let work = Scratch(path);
    let source = work.0.join("source");
    let projects = source.join("Projects");
    if backups {
        eprintln!("Generating {DAYS} daily backups of {PROJECTS} projects...");
        fixtures::backups(&projects)?;
    } else {
        eprintln!("Generating {PROJECTS} projects...");
        fixtures::generate(&projects)?;
    }
    let cancel = AtomicBool::new(false);
    let mut times = [vec![], vec![], vec![]];
    let labels = ["fresh", "unchanged", "renamed"];
    for run in 1..=runs {
        let lib = Library::open(&work.0.join(format!("library-{run}")))?;
        let start = Instant::now();
        let mut catalog = lib.scan(&source, ScanOptions::default(), &cancel, |_, _| {})?;
        let fresh = start.elapsed();
        println!(
            "run {run}   {} entries   {} bytes   {} skipped",
            catalog.count, catalog.bytes, catalog.skipped
        );
        for phase in 0..3 {
            if phase == 2 {
                fs::rename(&projects, source.join("Moved"))?;
            }
            let elapsed = if phase == 0 {
                fresh
            } else {
                let start = Instant::now();
                catalog = lib.refresh(&catalog, &cancel, |_, _| {})?;
                start.elapsed()
            };
            println!(
                "  {:10} {:9.3} ms",
                labels[phase],
                elapsed.as_secs_f64() * 1e3
            );
            times[phase].push(elapsed);
            validate(&lib, &catalog, backups)?;
            if backups {
                break;
            }
        }
        if !backups {
            fs::rename(source.join("Moved"), &projects)?;
        }
    }
    for (label, mut values) in labels.into_iter().zip(times) {
        if values.is_empty() {
            continue;
        }
        values.sort();
        let median: Duration = (values[(runs - 1) / 2] + values[runs / 2]) / 2;
        println!("median {label:10} {:9.3} ms", median.as_secs_f64() * 1e3);
    }
    Ok(())
}
