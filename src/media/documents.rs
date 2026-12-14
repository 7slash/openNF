use super::{Details, Kind, PreviewMode, Target, photo, prefix};
use anyhow::{Result, ensure};
use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
};

#[cfg(test)]
mod tests;

type Package = zip::ZipArchive<BufReader<File>>;
const PREVIEW_BYTES: u64 = 4 * 1024 * 1024;
const XML_BYTES: u64 = 256 * 1024;
pub(super) const TEXT_BYTES: u64 = 1024;
#[cfg(target_os = "macos")]
pub(super) const SVG_BYTES: u64 = 4 * 1024 * 1024;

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
        "txt" | "text" | "md" | "markdown" | "srt" | "vtt" | "nfo" | "csv" | "tsv" | "log"
        | "tex" => Some(Format::Text),
        "pdf" | "ai" => Some(Format::Pdf),
        "docx" | "docm" | "dotx" | "dotm" | "xlsx" | "xlsm" | "xltx" | "xltm" | "xlsb" | "pptx"
        | "pptm" | "potx" | "potm" | "ppsx" | "ppsm" | "vsdx" | "vsdm" | "odt" | "ott" | "ods"
        | "odp" | "odg" | "otg" | "ots" | "otp" | "odm" | "odf" | "odc" | "odb" | "pages"
        | "key" | "numbers" | "sketch" | "kra" | "krz" | "ora" | "procreate" | "fig" | "jam"
        | "deck" | "xd" | "fcstd" | "3mf" | "epub" | "cbz" => Some(Format::Package),
        _ if Kind::from_extension(ext) == Kind::Code => Some(Format::Text),
        _ => None,
    }
}

pub(super) fn text(data: &[u8], target: Target<'_>, details: &mut Details) -> Result<()> {
    let decoded;
    let text = if data.starts_with(&[0xff, 0xfe]) || data.starts_with(&[0xfe, 0xff]) {
        let unit = if data[0] == 0xff {
            u16::from_le_bytes
        } else {
            u16::from_be_bytes
        };
        let (units, _) = data[2..].as_chunks::<2>();
        decoded = char::decode_utf16(units.iter().copied().map(unit))
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect::<String>();
        decoded.as_str()
    } else {
        let bytes = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
        // A bounded read can cut a UTF-8 character in half.
        match std::str::from_utf8(bytes) {
            Ok(text) => text,
            Err(e) if e.error_len().is_none() => std::str::from_utf8(&bytes[..e.valid_up_to()])?,
            Err(_) => {
                decoded = String::from_utf8_lossy(bytes).into_owned();
                &decoded
            }
        }
    };
    if !text.contains('\0') && !text.trim().is_empty() {
        details.field("Excerpt", text);
        #[cfg(target_os = "macos")]
        if let Some(image) = crate::platform::text_thumbnail(
            text,
            target.mode.edge(),
            target.path.extension().is_some_and(|ext| ext == "png"),
        ) {
            target.save(&image)?;
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = target;
    Ok(())
}

#[cfg(target_os = "macos")]
pub(super) fn svg(bytes: &[u8], target: Target<'_>) -> Result<()> {
    if bytes.len() <= SVG_BYTES as usize
        && let Some(jpeg) = crate::platform::svg_thumbnail(bytes, target.mode.edge())
    {
        target.save(&jpeg)?;
    }
    Ok(())
}

pub(super) fn inspect(
    path: &Path,
    target: Target<'_>,
    ext: &str,
    details: &mut Details,
) -> Result<()> {
    #[cfg(target_os = "macos")]
    if ext == "svg" {
        return svg(&prefix(path, SVG_BYTES + 1)?, target);
    }
    match format(ext) {
        Some(Format::Text) => text(&prefix(path, TEXT_BYTES)?, target, details)?,
        Some(Format::Pdf) => pdf(path, details)?,
        Some(Format::Package) => package_preview(path, target, ext, details)?,
        None => {}
    }
    Ok(())
}

fn package_preview(
    path: &Path,
    target: Target<'_>,
    ext: &str,
    details: &mut Details,
) -> Result<()> {
    let mut package = match open_zip(path) {
        Ok(package) => package,
        Err(error) => {
            // Older versions of some design formats are standalone files.
            // Don't pass a rejected ZIP through a second archive reader.
            #[cfg(target_os = "macos")]
            if ext != "cbz" && !prefix(path, 2)?.starts_with(b"PK") {
                target.quick_look(path);
            }
            return Err(error);
        }
    };
    if matches!(ext, "epub" | "cbz") {
        let cover = if ext == "epub" {
            epub_cover(&mut package, details).or_else(|| book_image(&package, false))
        } else {
            book_image(&package, true)
        };
        if let Some(index) = cover
            && let Ok(bytes) = part_at(&mut package, index, PREVIEW_BYTES)
            && photo::embedded(&bytes, target).is_ok()
        {
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        if ext == "epub" {
            target.quick_look(path);
        }
        return Ok(());
    }
    for name in ["docProps/core.xml", "docProps/app.xml", "meta.xml"] {
        if let Ok(bytes) = part(&mut package, name, XML_BYTES) {
            properties(&String::from_utf8_lossy(&bytes), details);
        }
    }
    // Ask for a rendered page in generated modes. Keep the bundled
    // thumbnail as a fallback when this Mac lacks a provider.
    #[cfg(target_os = "macos")]
    let render_first = target.mode != PreviewMode::Embedded
        && Kind::from_extension(ext) == Kind::Document
        && [
            "[Content_Types].xml",
            "content.xml",
            "Index/Document.iwa",
            "index.xml",
        ]
        .iter()
        .any(|name| package.index_for_name_raw(name.as_bytes()).is_some());
    #[cfg(target_os = "macos")]
    if render_first && target.quick_look(path) {
        return Ok(());
    }
    let names: &[&str] = match ext {
        "fcstd" => &["thumbnails/Thumbnail.png", "Thumbnails/thumbnail.png"],
        "3mf" => &[
            "Metadata/thumbnail.png",
            "Metadata/thumbnail.jpg",
            "Metadata/thumbnail.jpeg",
        ],
        "fig" | "jam" | "deck" => &["thumbnail.png"],
        "xd" => &["preview.png", "thumbnail.png"],
        "sketch" => &["previews/preview.png"],
        "procreate" => &["QuickLook/Thumbnail.png"],
        "pages" | "numbers" | "key" => &[
            "preview.jpg",
            "QuickLook/Thumbnail.jpg",
            "QuickLook/Thumbnail.png",
            "preview-web.jpg",
            "preview-micro.jpg",
        ],
        // Krita and OpenRaster may also contain the flattened artwork.
        "kra" | "krz" | "ora" if target.mode != PreviewMode::Embedded => {
            &["mergedimage.png", "preview.png", "Thumbnails/thumbnail.png"]
        }
        "kra" | "krz" | "ora" => &["preview.png", "Thumbnails/thumbnail.png", "mergedimage.png"],
        _ => &[],
    };
    let common = [
        "docProps/thumbnail.jpeg",
        "docProps/thumbnail.png",
        "docProps/thumbnail.jpg",
        "Thumbnails/thumbnail.png",
        "QuickLook/Thumbnail.png",
        "preview.jpg",
        "previews/preview.png",
        "preview.png",
    ];
    for name in names
        .iter()
        .copied()
        .chain(common.into_iter().filter(|n| !names.contains(n)))
    {
        if let Ok(bytes) = part(&mut package, name, PREVIEW_BYTES)
            && photo::embedded(&bytes, target).is_ok()
        {
            return Ok(());
        }
    }
    // Office and 3MF can refer to a custom preview name via OPC.
    if let Ok(rels) = part(&mut package, "_rels/.rels", XML_BYTES)
        && let Some(name) = relationship_thumbnail(&String::from_utf8_lossy(&rels))
        && let Ok(bytes) = part(&mut package, &name, PREVIEW_BYTES)
        && photo::embedded(&bytes, target).is_ok()
    {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    if !render_first {
        target.quick_look(path);
    }
    Ok(())
}

fn part(package: &mut Package, name: &str, limit: u64) -> Result<Vec<u8>> {
    // All fixed names are ASCII and EPUB uses UTF-8. Avoid by_name's full
    // CP437 directory search on every miss in a large package.
    let index = package
        .index_for_name_raw(name.as_bytes())
        .ok_or(zip::result::ZipError::FileNotFound)?;
    part_at(package, index, limit)
}

fn part_at(package: &mut Package, index: usize, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let entry = package.by_index(index)?;
    let size = entry.size();
    ensure!(entry.is_file() && size <= limit && entry.compressed_size() <= limit);
    entry.take(size + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == size);
    Ok(bytes)
}

// Inspect directory names only, then decompress a single image. CBZ convention
// uses sorted page names. An EPUB without a declared cover needs a named one.
fn book_image(package: &Package, comic: bool) -> Option<usize> {
    package
        .file_names()
        .enumerate()
        .filter_map(|(index, name)| {
            let name = name.ok()?;
            if name.len() > 4096
                || name.contains(['\\', ':', '\0'])
                || name
                    .split('/')
                    .any(|s| s.is_empty() || s.starts_with('.') || s == "__MACOSX")
            {
                return None;
            }
            let (stem, extension) = name.rsplit('/').next()?.rsplit_once('.')?;
            let cover = stem.eq_ignore_ascii_case("cover");
            if (!comic && !cover)
                || !matches!(
                    extension.to_ascii_lowercase().as_str(),
                    "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "tiff" | "tif"
                )
            {
                return None;
            }
            Some((!cover, name.to_ascii_lowercase(), index))
        })
        .min()
        .map(|(_, _, index)| index)
}

// EPUB 3.3 §§4.2.6.3.1 and 5.6.2.1. The older EPUB 2 convention names
// a manifest id in a metadata element instead of flagging the item itself.
fn epub_cover(package: &mut Package, details: &mut Details) -> Option<usize> {
    let container = part(package, "META-INF/container.xml", XML_BYTES).ok()?;
    let root = elements(std::str::from_utf8(&container).ok()?, "rootfile").next()?;
    let path = member_path("", attribute(root, "full-path")?)?;
    let opf = part(package, &path, XML_BYTES).ok()?;
    let xml = std::str::from_utf8(&opf).ok()?;
    properties(xml, details);
    let legacy = elements(xml, "meta")
        .find(|attrs| attribute(attrs, "name") == Some("cover"))
        .and_then(|attrs| attribute(attrs, "content"));
    let cover = elements(xml, "item").find(|attrs| {
        attribute(attrs, "properties")
            .is_some_and(|list| list.split_ascii_whitespace().any(|p| p == "cover-image"))
            || legacy.is_some_and(|id| attribute(attrs, "id") == Some(id))
    })?;
    let name = member_path(&path, attribute(cover, "href")?)?;
    package.index_for_name_raw(name.as_bytes())
}

fn relationship_thumbnail(xml: &str) -> Option<String> {
    let rel = elements(xml, "Relationship").find(|attrs| {
        attribute(attrs, "Type").is_some_and(|t| t.ends_with("/metadata/thumbnail"))
            && attribute(attrs, "TargetMode") != Some("External")
    })?;
    let path = attribute(rel, "Target")?;
    member_path("", path.strip_prefix('/').unwrap_or(path))
}

// A small reader for quoted attributes of named start tags. Skip comments
// and character data and never expand a DTD or resolve external entities.
fn elements<'a>(mut xml: &'a str, name: &'static str) -> impl Iterator<Item = &'a str> {
    std::iter::from_fn(move || {
        loop {
            let (_, start) = xml.split_once('<')?;
            if let Some(comment) = start.strip_prefix("!--") {
                xml = comment.split_once("-->")?.1;
                continue;
            }
            if let Some(data) = start.strip_prefix("![CDATA[") {
                xml = data.split_once("]]>")?.1;
                continue;
            }
            let (tag, rest) = start.split_once('>')?;
            xml = rest;
            if let Some((key, attrs)) = tag.split_once(char::is_whitespace)
                && key.rsplit(':').next() == Some(name)
            {
                return Some(attrs);
            }
        }
    })
}

fn attribute<'a>(mut attrs: &'a str, name: &str) -> Option<&'a str> {
    while let Some((key, rest)) = attrs.split_once('=') {
        let rest = rest.trim_start();
        let quote = rest.chars().next().filter(|&c| c == '"' || c == '\'')?;
        let (value, tail) = rest[1..].split_once(quote)?;
        if key.trim() == name {
            return Some(value);
        }
        attrs = tail;
    }
    None
}

// Resolve only package-relative URLs. The result is a ZIP lookup key and
// must never be passed to the filesystem or to a URL loader.
fn member_path(base: &str, href: &str) -> Option<String> {
    if href.len() > 4096 {
        return None;
    }
    let href = href.split(['#', '?']).next()?.replace("&amp;", "&");
    let mut pieces = href.split('%');
    let mut bytes = pieces.next()?.as_bytes().to_vec();
    for piece in pieces {
        bytes.push(u8::from_str_radix(piece.get(..2)?, 16).ok()?);
        bytes.extend_from_slice(&piece.as_bytes()[2..]);
    }
    let path = std::str::from_utf8(&bytes).ok()?;
    if path.contains(['\\', ':', '\0']) {
        return None;
    }
    let mut parts = base.split('/').collect::<Vec<_>>();
    parts.pop();
    for part in path.split('/') {
        match part {
            "" => return None,
            "." => continue,
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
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
