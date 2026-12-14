//! Inputs that can safely share rendering across copies in a single scan.
//! Hash exactly what the renderer sees, including just the prefix for text.
#[cfg(target_os = "macos")]
use super::documents;
use super::{Details, Kind, Target, extension, photo};
use image::ImageFormat;
use std::{fs::File, io::Read, path::Path};

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(crate) enum BufferedFormat {
    Raster(ImageFormat),
    #[cfg(target_os = "macos")]
    ImageIO,
    #[cfg(target_os = "macos")]
    Text,
    #[cfg(target_os = "macos")]
    Svg,
}

pub(crate) struct Buffered<'a> {
    pub format: BufferedFormat,
    pub bytes: &'a [u8],
}

impl<'a> Buffered<'a> {
    pub fn load(path: &Path, size: u64, bytes: &'a mut Vec<u8>) -> Option<Self> {
        use BufferedFormat::*;
        let ext = extension(path);
        let (format, length) = match Kind::from_extension(&ext) {
            Kind::Image if size <= 16 * 1024 * 1024 => {
                let format = match ext.as_str() {
                    #[cfg(target_os = "macos")]
                    "heic" | "heics" | "heif" | "hif" | "avif" | "avci" | "jxl" | "jp2" | "jpx"
                    | "j2c" | "jpf" | "j2k" => ImageIO,
                    _ => {
                        let f = photo::raster_format(&ext)?;
                        // Portable hashing can be more expensive than the decode.
                        if !cfg!(target_os = "macos")
                            && !matches!(f, ImageFormat::Jpeg | ImageFormat::Png)
                        {
                            return None;
                        }
                        Raster(f)
                    }
                };
                (format, size)
            }
            #[cfg(target_os = "macos")]
            Kind::Code | Kind::Document
                if matches!(documents::format(&ext), Some(documents::Format::Text)) =>
            {
                (Text, size.min(documents::TEXT_BYTES))
            }
            #[cfg(target_os = "macos")]
            Kind::Design if ext == "svg" && size <= documents::SVG_BYTES => (Svg, size),
            _ => return None,
        };
        bytes.clear();
        // Notice a growing file unless we intentionally read only its prefix.
        let limit = length + u64::from(length == size);
        bytes.reserve_exact(limit as usize);
        File::open(path).ok()?.take(limit).read_to_end(bytes).ok()?;
        (bytes.len() as u64 == length).then_some(Self { format, bytes })
    }

    #[cfg(target_os = "macos")]
    pub fn can_try_provider(&self) -> bool {
        matches!(self.format, BufferedFormat::ImageIO | BufferedFormat::Svg)
    }

    pub fn inspect(&self, target: Target<'_>) -> String {
        let mut details = Details::default();
        let _ = match self.format {
            BufferedFormat::Raster(format) => {
                photo::buffered(self.bytes, format, target, &mut details)
            }
            #[cfg(target_os = "macos")]
            BufferedFormat::ImageIO => photo::native_bytes(self.bytes, target, &mut details),
            #[cfg(target_os = "macos")]
            BufferedFormat::Text => documents::text(self.bytes, target, &mut details),
            #[cfg(target_os = "macos")]
            BufferedFormat::Svg => documents::svg(self.bytes, target),
        };
        details.0.join("\n")
    }
}
