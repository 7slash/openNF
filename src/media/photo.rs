use super::{Details, Kind, prefix};
use anyhow::{Result, ensure};
use exif::{Exif, In, Tag, Value};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder,
    metadata::Orientation,
};
use std::{
    fs::File,
    io::{BufRead, Cursor, Read, Seek, Write},
    path::Path,
    sync::{Condvar, Mutex},
};

const MAX_INPUT: u64 = 96 * 1024 * 1024;
const MAX_DECODED: u64 = 160 * 1024 * 1024;
const MAX_METADATA: u64 = 8 * 1024 * 1024;
pub(super) const PREVIEW: u32 = 640;

// Keep the per-file allocation limits from multiplying by the entire pool.
// Input and decoded allocations have separate budgets, always acquired in that order.
struct LargeBuffers {
    active: Mutex<usize>,
    available: Condvar,
}

impl LargeBuffers {
    const fn new() -> Self {
        Self {
            active: Mutex::new(0),
            available: Condvar::new(),
        }
    }

    fn reserve(&self) -> Reservation<'_> {
        let active = self.active.lock().unwrap();
        *self.available.wait_while(active, |n| *n >= 2).unwrap() += 1;
        Reservation(self)
    }
}

struct Reservation<'a>(&'a LargeBuffers);
impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        *self.0.active.lock().unwrap() -= 1;
        self.0.available.notify_one();
    }
}

fn raster_format(ext: &str) -> Option<ImageFormat> {
    // Some camera formats have TIFF headers. Treating their mosaics as ordinary
    // RGB images can generate misleading previews, so look for a camera JPEG.
    match ext {
        "jfif" | "jpe" | "mpo" => Some(ImageFormat::Jpeg),
        "apng" => Some(ImageFormat::Png),
        _ => ImageFormat::from_extension(ext),
    }
    .filter(|f| f.reading_enabled())
}

/// A scan can compare and render the exact same bytes without reading an
/// original twice. Large images and camera formats retain their usual readers.
pub(crate) struct Raster<'a> {
    pub format: ImageFormat,
    pub bytes: &'a [u8],
}

impl<'a> Raster<'a> {
    pub fn load(path: &Path, size: u64, bytes: &'a mut Vec<u8>) -> Option<Self> {
        if size > 16 * 1024 * 1024 {
            return None;
        }
        let format = raster_format(&super::extension(path))?;
        // The portable digest is expensive relative to decoding uncompressed files.
        if !cfg!(target_os = "macos") && !matches!(format, ImageFormat::Jpeg | ImageFormat::Png) {
            return None;
        }
        bytes.clear();
        bytes.reserve_exact(size as usize + 1);
        File::open(path)
            .ok()?
            .take(size + 1)
            .read_to_end(bytes)
            .ok()?;
        (bytes.len() as u64 == size).then_some(Self { format, bytes })
    }

    pub fn inspect(&self, target: &Path) -> String {
        let mut details = Details::default();
        let _ = self.render(target, &mut details);
        details.0.join("\n")
    }

    fn render(&self, target: &Path, details: &mut Details) -> Result<()> {
        #[cfg(target_os = "macos")]
        if self.format == ImageFormat::Jpeg {
            return render_jpeg(self.bytes, target, details);
        }
        if self.format == ImageFormat::Tiff
            && let Ok(exif) = camera_metadata(self.bytes)
        {
            camera_fields(&exif, details);
        }
        let reader = ImageReader::with_format(Cursor::new(self.bytes), self.format);
        render(reader, target, Some(details), Orientation::NoTransforms)
    }
}

pub(super) fn image(path: &Path, target: &Path, ext: &str, details: &mut Details) -> Result<()> {
    if let Some(format) = raster_format(ext)
        && let size = path.metadata()?.len()
        && size <= MAX_INPUT
    {
        static INPUTS: LargeBuffers = LargeBuffers::new();
        let _input = (size > 32 * 1024 * 1024).then(|| INPUTS.reserve());
        #[cfg(target_os = "macos")]
        if format == ImageFormat::Jpeg {
            let bytes = prefix(path, MAX_INPUT + 1)?;
            ensure!(bytes.len() <= MAX_INPUT as usize);
            return render_jpeg(&bytes, target, details);
        }
        if format == ImageFormat::Tiff {
            // The image crate reads TIFF orientation but doesn't return its EXIF.
            if let Ok(exif) = read_camera_metadata(path) {
                camera_fields(&exif, details);
            }
        }
        let mut reader = ImageReader::open(path)?;
        reader.set_format(format);
        return render(reader, target, Some(details), Orientation::NoTransforms);
    }

    let exif = read_camera_metadata(path)?;
    let get = |tag, ifd| exif.get_field(tag, ifd)?.value.get_uint(0);
    let width =
        get(Tag::PixelXDimension, In::PRIMARY).or_else(|| get(Tag::ImageWidth, In::PRIMARY));
    let height =
        get(Tag::PixelYDimension, In::PRIMARY).or_else(|| get(Tag::ImageLength, In::PRIMARY));
    let orientation = get(Tag::Orientation, In::PRIMARY)
        .and_then(|v| Orientation::from_exif(v.try_into().ok()?))
        .unwrap_or(Orientation::NoTransforms);
    if let (Some(w), Some(h)) = (width, height) {
        oriented_dimensions(details, w, h, orientation);
    }
    camera_fields(&exif, details);
    for ifd in [In::THUMBNAIL, In::PRIMARY] {
        if let (Some(offset), Some(size)) = (
            get(Tag::JPEGInterchangeFormat, ifd),
            get(Tag::JPEGInterchangeFormatLength, ifd),
        ) && let Some(end) = offset.checked_add(size)
            && let Some(bytes) = exif.buf().get(offset as usize..end as usize)
        {
            let reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Jpeg);
            if render(reader, target, None, orientation).is_ok() {
                break;
            }
        }
    }
    Ok(())
}

fn read_camera_metadata(path: &Path) -> Result<Exif> {
    // kamadak-exif buffers entire TIFF containers, including their pixel data.
    camera_metadata(&prefix(path, MAX_METADATA)?)
}

fn camera_metadata(bytes: &[u8]) -> Result<Exif> {
    let bytes = &bytes[..bytes.len().min(MAX_METADATA as usize)];
    Ok(exif::Reader::new()
        .continue_on_error(true)
        .read_from_container(&mut Cursor::new(bytes))
        .or_else(|e| e.distill_partial_result(|_| {}))?)
}

fn camera_fields(exif: &Exif, details: &mut Details) {
    for (name, tag) in [
        ("Camera", Tag::Model),
        ("Make", Tag::Make),
        ("Lens", Tag::LensModel),
        ("Captured", Tag::DateTimeOriginal),
        ("ISO", Tag::PhotographicSensitivity),
        ("Aperture", Tag::FNumber),
        ("Shutter", Tag::ExposureTime),
        ("Focal length", Tag::FocalLength),
        ("Artist", Tag::Artist),
    ] {
        if let Some(field) = exif.get_field(tag, In::PRIMARY) {
            let value = match &field.value {
                Value::Ascii(parts) => camera_text(tag, parts),
                _ => field.display_value().with_unit(exif).to_string(),
            };
            details.field(name, &value);
        }
    }
}

fn camera_text(tag: Tag, parts: &[Vec<u8>]) -> String {
    if tag == Tag::DateTimeOriginal
        && let Some(first) = parts.first()
    {
        match exif::DateTime::from_ascii(first) {
            Ok(date) => return date.to_string(),
            Err(exif::Error::BlankValue(_)) => return String::new(),
            Err(_) => {} // Preserve nonstandard timestamps as plain text.
        }
    }
    // Each NUL in a fixed-width field separates another string, often empty.
    parts
        .iter()
        .map(|part| part.trim_ascii())
        .filter(|part| !part.is_empty())
        .take(Details::FIELD_LIMIT)
        .map(String::from_utf8_lossy)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Older catalogs stored the quoted EXIF list with its outer quotes trimmed.
/// For example, a padded lens became `Lens: Glass", "",` and a blank artist `Artist: , "",`.
/// Repair those rows even when the original photo is offline.
pub(crate) fn clean_cached_exif(path: &Path, details: String) -> String {
    if !details.contains(',') || Kind::for_path(path) != Kind::Image {
        return details;
    }
    let mut clean = Details::default();
    for line in details.lines() {
        if let Some((name @ ("Camera" | "Make" | "Lens" | "Captured" | "Artist"), value)) =
            line.split_once(": ")
        {
            // The old ASCII formatter could hit the field limit mid-quote.
            let candidate = if value.len() == Details::FIELD_LIMIT {
                value.trim_end_matches('"').trim_end()
            } else {
                value
            };
            let unpadded = candidate.trim_end_matches(" \"\",");
            if unpadded == "," {
                continue;
            }
            // A lone closing quote and comma can also end a real quoted name.
            if let Some(text) = unpadded.strip_suffix("\",")
                && (unpadded != value || !text.contains('"'))
            {
                clean.field(name, text);
                continue;
            }
        }
        clean.0.push(line.to_owned());
    }
    clean.0.join("\n")
}

fn oriented_dimensions(details: &mut Details, w: u32, h: u32, orientation: Orientation) {
    if orientation.to_exif() >= 5 {
        details.dimensions(h, w);
    } else {
        details.dimensions(w, h);
    }
}

pub(super) fn embedded(bytes: &[u8], target: &Path) -> Result<()> {
    ensure!(bytes.len() <= MAX_INPUT as usize);
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    render(reader, target, None, Orientation::NoTransforms)
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(32_768);
    limits.max_image_height = Some(32_768);
    limits.max_alloc = Some(MAX_DECODED);
    limits
}

fn read_header(
    decoder: &mut impl ImageDecoder,
    details: Option<&mut Details>,
    fallback: Orientation,
) -> Result<Orientation> {
    let (w, h) = decoder.dimensions();
    // The JPEG reader caches orientation when reading the EXIF block.
    let exif = details.as_ref().and_then(|_| decoder.exif_metadata().ok()?);
    let orientation = match decoder.orientation() {
        Ok(Orientation::NoTransforms) | Err(_) => fallback,
        Ok(value) => value,
    };
    if let Some(details) = details {
        oriented_dimensions(details, w, h, orientation);
        if let Some(bytes) = exif
            && bytes.len() <= MAX_METADATA as usize
            && let Ok(exif) = exif::Reader::new().read_raw(bytes)
        {
            camera_fields(&exif, details);
        }
    }
    // Decoder allocation limits are best-effort. Bound our own output separately.
    ensure!(w > 0 && h > 0 && decoder.total_bytes() <= MAX_DECODED);
    Ok(orientation)
}

#[cfg(target_os = "macos")]
fn render_jpeg(bytes: &[u8], target: &Path, details: &mut Details) -> Result<()> {
    // Both decoders see exactly the same bounded input, even if the source
    // changes. image's JPEG decoder copies its entire reader just to parse
    // the header. Try a short prefix first and fall back for long headers.
    let header = &bytes[..bytes.len().min(128 * 1024)];
    let mut reader = ImageReader::with_format(Cursor::new(header), ImageFormat::Jpeg);
    reader.limits(limits());
    let fields = if let Ok(mut decoder) = reader.into_decoder() {
        let orientation = read_header(&mut decoder, Some(details), Orientation::NoTransforms)?;
        let (w, h) = decoder.dimensions();
        if let Some(jpeg) = crate::platform::jpeg_thumbnail(
            bytes,
            (w, h),
            orientation.to_exif(),
            PREVIEW.min(w.max(h)),
        ) {
            return save_preview(target, &jpeg);
        }
        // Keep a single copy of the camera fields when ImageIO declines.
        None
    } else {
        Some(details)
    };
    render(
        ImageReader::with_format(Cursor::new(bytes), ImageFormat::Jpeg),
        target,
        fields,
        Orientation::NoTransforms,
    )
}

fn render<R: BufRead + Seek>(
    mut reader: ImageReader<R>,
    target: &Path,
    details: Option<&mut Details>,
    fallback: Orientation,
) -> Result<()> {
    reader.limits(limits());
    let mut decoder = reader.into_decoder()?;
    let orientation = read_header(&mut decoder, details, fallback)?;
    let (w, h) = decoder.dimensions();
    static DECODES: LargeBuffers = LargeBuffers::new();
    let _pixels = (decoder.total_bytes() > 32 * 1024 * 1024).then(|| DECODES.reserve());
    let image = DynamicImage::from_decoder(decoder)?;
    let mut thumb = if w.max(h) > PREVIEW {
        image.thumbnail(PREVIEW, PREVIEW)
    } else {
        image
    };
    thumb.apply_orientation(orientation);
    let rgb = thumb.into_rgb8();
    #[cfg(target_os = "macos")]
    if let Some(jpeg) = crate::platform::encode_rgb(&rgb) {
        return save_preview(target, &jpeg);
    }
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 85).encode_image(&rgb)?;
    save_preview(target, &jpeg)
}

pub(crate) fn save_preview(target: &Path, jpeg: &[u8]) -> Result<()> {
    let mut file = File::create_new(target)?;
    if let Err(error) = file.write_all(jpeg) {
        drop(file);
        let _ = std::fs::remove_file(target);
        return Err(error.into());
    }
    Ok(())
}

// PSD/PSB file headers, image resource blocks and thumbnail resource 1036.
// https://www.adobe.com/devnet-apps/photoshop/fileformatashtml/
pub(super) fn photoshop(path: &Path, target: &Path, details: &mut Details) -> Result<()> {
    let bytes = prefix(path, MAX_METADATA)?;
    let mut data = bytes.as_slice();
    ensure!(data.starts_with(b"8BPS") && data.len() >= 30);
    let take_u32 = |bytes: &[u8]| u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    details.dimensions(take_u32(&data[18..]), take_u32(&data[14..]));
    let color_mode_len = take_u32(&data[26..]) as usize;
    ensure!(color_mode_len <= data.len() - 30);
    data = &data[30 + color_mode_len..];
    ensure!(data.len() >= 4);
    let resource_len = take_u32(data) as usize;
    data = &data[4..][..resource_len.min(data.len() - 4)];
    while data.starts_with(b"8BIM") && data.len() >= 12 {
        let id = u16::from_be_bytes([data[4], data[5]]);
        let name_len = (1 + usize::from(data[6])).next_multiple_of(2);
        ensure!(data.len() >= 6 + name_len + 4);
        let size = take_u32(&data[6 + name_len..]) as usize;
        data = &data[6 + name_len + 4..];
        ensure!(size <= data.len());
        if id == 1036 && size > 28 && take_u32(data) == 1 {
            return embedded(&data[28..size], target);
        }
        ensure!(size.next_multiple_of(2) <= data.len());
        data = &data[size.next_multiple_of(2)..];
    }
    Ok(())
}
