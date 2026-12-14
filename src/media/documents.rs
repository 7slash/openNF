use super::{Details, photo, prefix};
use anyhow::{Result, ensure};
use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
};

type Package = zip::ZipArchive<BufReader<File>>;

/// zip::ZipArchive eagerly reserves storage for the declared entry count.
/// Preflight the end records (PKWARE APPNOTE §4.3.14–16) before opening it.
pub(crate) fn open_zip(path: &Path) -> Result<Package> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let tail_len = length.min(22 + u16::MAX as u64 + 20);
    file.seek(SeekFrom::Start(length - tail_len))?;
    let mut tail = vec![0; tail_len as usize];
    file.read_exact(&mut tail)?;
    let start = tail
        .windows(4)
        .rposition(|w| w == b"PK\x05\x06")
        .ok_or_else(|| anyhow::anyhow!("Missing ZIP directory"))?;
    let record = &tail[start..];
    ensure!(record.len() >= 22);
    let mut entries = u16::from_le_bytes(record[10..12].try_into()?) as u64;
    let mut size = u32::from_le_bytes(record[12..16].try_into()?) as u64;
    let mut offset = u32::from_le_bytes(record[16..20].try_into()?) as u64;
    let mut end = length - record.len() as u64;
    if start >= 20 && &tail[start - 20..start - 16] == b"PK\x06\x07" {
        end = u64::from_le_bytes(tail[start - 12..start - 4].try_into()?);
        ensure!(end <= length.saturating_sub(56));
        file.seek(SeekFrom::Start(end))?;
        let mut extended = [0; 56];
        file.read_exact(&mut extended)?;
        ensure!(&extended[..4] == b"PK\x06\x06");
        entries = u64::from_le_bytes(extended[32..40].try_into()?);
        size = u64::from_le_bytes(extended[40..48].try_into()?);
        offset = u64::from_le_bytes(extended[48..56].try_into()?);
    }
    ensure!(
        entries <= 100_000 && size <= 32 * 1024 * 1024,
        "ZIP directory too large"
    );
    ensure!(size >= entries * 46 && size <= end && offset <= end - size);
    Ok(zip::ZipArchive::new(BufReader::new(file))?)
}

pub(super) enum Format {
    Text,
    Pdf,
    Package,
}

pub(super) fn format(ext: &str) -> Option<Format> {
    match ext {
        "txt" | "text" | "md" | "markdown" | "srt" | "vtt" | "nfo" => Some(Format::Text),
        "pdf" | "ai" => Some(Format::Pdf),
        "docx" | "docm" | "xlsx" | "xlsm" | "pptx" | "pptm" | "odt" | "ott" | "ods" | "odp"
        | "pages" | "key" | "numbers" | "sketch" | "kra" | "ora" | "procreate" => {
            Some(Format::Package)
        }
        _ => None,
    }
}

pub(super) fn inspect(path: &Path, target: &Path, ext: &str, details: &mut Details) -> Result<()> {
    match format(ext) {
        Some(Format::Text) => {
            let data = prefix(path, 1024)?;
            if !data.contains(&0) {
                let text = String::from_utf8_lossy(&data);
                details.field("Excerpt", text.trim_start_matches('\u{feff}'));
            }
        }
        Some(Format::Pdf) => pdf(path, details)?,
        Some(Format::Package) => {
            let mut package = open_zip(path)?;
            for name in ["docProps/core.xml", "docProps/app.xml", "meta.xml"] {
                if let Ok(bytes) = part(&mut package, name, 256 * 1024) {
                    properties(&String::from_utf8_lossy(&bytes), details);
                }
            }
            for name in [
                "docProps/thumbnail.jpeg",
                "docProps/thumbnail.png",
                "Thumbnails/thumbnail.png",
                "QuickLook/Thumbnail.png",
                "preview.jpg",
                "previews/preview.png",
                "preview.png",
            ] {
                if let Ok(bytes) = part(&mut package, name, 4 * 1024 * 1024)
                    && photo::embedded(&bytes, target).is_ok()
                {
                    break;
                }
            }
        }
        None => {}
    }
    Ok(())
}

fn part(package: &mut Package, name: &str, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let entry = package.by_name(name)?;
    ensure!(entry.size() <= limit && entry.compressed_size() <= limit);
    entry.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit);
    Ok(bytes)
}

/// Read only simple text properties. Never expand user-defined XML entities.
fn properties(xml: &str, details: &mut Details) {
    for (tag, label) in [
        ("dc:title", "Title"),
        ("dc:creator", "Author"),
        ("dc:subject", "Subject"),
        ("cp:keywords", "Keywords"),
        ("Pages", "Pages"),
        ("Slides", "Slides"),
        ("Words", "Words"),
        ("Application", "Application"),
    ] {
        if let Some((_, rest)) = xml.split_once(&format!("<{tag}>"))
            && let Some((value, _)) = rest.split_once(&format!("</{tag}>"))
            && !value.contains('<')
        {
            details.field(
                label,
                &value
                    .replace("&quot;", "\"")
                    .replace("&apos;", "'")
                    .replace("&gt;", ">")
                    .replace("&lt;", "<")
                    .replace("&amp;", "&"),
            );
        }
    }
}

/// Best-effort extraction of simple, uncompressed PDF document information.
/// Restrict lookups to the object referenced by the trailer's Info entry.
fn pdf(path: &Path, details: &mut Details) -> Result<()> {
    let mut file = File::open(path)?;
    let mut header = [0; 8];
    file.read_exact(&mut header)?;
    ensure!(header.starts_with(b"%PDF-"));
    details.field("PDF version", std::str::from_utf8(&header[5..])?);
    let length = file.metadata()?.len();
    let mut data = vec![0; length.min(128 * 1024) as usize];
    file.seek(SeekFrom::End(-(data.len() as i64)))?;
    file.read_exact(&mut data)?;
    let text = String::from_utf8_lossy(&data);
    let Some((_, info)) = text.rsplit_once("/Info") else {
        return Ok(());
    };
    let mut fields = info.split_whitespace();
    let (Some(id), Some(generation), Some(reference)) =
        (fields.next(), fields.next(), fields.next())
    else {
        return Ok(());
    };
    ensure!(reference.starts_with('R'));
    let key = format!("{} {} obj", id.parse::<u32>()?, generation.parse::<u16>()?);
    let Some((_, object)) = text.rsplit_once(&key) else {
        return Ok(());
    };
    let Some((props, _)) = object.split_once("endobj") else {
        return Ok(());
    };
    for label in ["Title", "Author", "Subject", "Keywords", "Creator"] {
        if let Some((_, rest)) = props.split_once(&format!("/{label}"))
            && let Some(value) = rest.trim_start().strip_prefix('(')
            && let Some((value, _)) = value.split_once(')')
            && !value.contains(['\\', '(', '\0', '\u{fffd}'])
        {
            details.field(label, value);
        }
    }
    Ok(())
}
