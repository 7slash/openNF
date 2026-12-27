//! File kinds are available offline, independently of optional metadata readers.
use std::{fs::File, io::Read, path::Path};

use lofty::{
    file::{AudioFile, TaggedFileExt},
    probe::Probe,
    tag::Accessor,
};

mod buffered;
mod documents;
mod movie;
mod photo;
mod preview;
pub use photo::decode_original;
pub use preview::{Miniature, decode_preview};
#[cfg(test)]
mod tests;

/// Stored with each catalog. Sizes are maximum pixel dimensions, never
/// instructions to enlarge a smaller source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum PreviewMode {
    Embedded = 0,
    Small = 256,
    #[default]
    Medium = 640,
    Large = 1280,
}

impl PreviewMode {
    pub fn from_value(value: u32) -> Self {
        [Self::Embedded, Self::Small, Self::Medium, Self::Large]
            .into_iter()
            .find(|mode| mode.value() == value)
            .unwrap_or_default()
    }

    pub const fn value(self) -> u32 {
        self as u32
    }

    pub const fn edge(self) -> u32 {
        match self {
            Self::Embedded => Self::Medium.value(),
            _ => self.value(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Target<'a> {
    pub path: &'a Path,
    pub mode: PreviewMode,
}

impl Target<'_> {
    fn save(self, bytes: &[u8]) -> anyhow::Result<()> {
        photo::save_preview(self.path, bytes)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn quick_look(self, path: &Path) -> bool {
        crate::platform::quick_look(path, self.mode.edge())
            .is_some_and(|jpeg| self.save(&jpeg).is_ok())
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum Kind {
    Folder,
    Image,
    Video,
    Audio,
    Document,
    Archive,
    Design,
    Code,
    Other,
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

impl Kind {
    pub const ALL: [Self; 9] = [
        Self::Folder,
        Self::Image,
        Self::Video,
        Self::Audio,
        Self::Document,
        Self::Archive,
        Self::Design,
        Self::Code,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => "Folder",
            Self::Image => "Image",
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Document => "Document",
            Self::Archive => "Archive",
            Self::Design => "Design",
            Self::Code => "Code",
            Self::Other => "Other",
        }
    }

    /// Classify a file without querying its source. Directories are identified by the scanner.
    pub fn for_path(path: &Path) -> Self {
        Self::from_extension(&extension(path))
    }

    fn from_extension(ext: &str) -> Self {
        match ext {
            "jpg" | "jpeg" | "jfif" | "jpe" | "png" | "apng" | "gif" | "tiff" | "tif" | "bmp"
            | "webp" | "ico" | "icns" | "tga" | "heic" | "heif" | "hif" | "avif" | "jxl"
            | "jp2" | "jpx" | "j2c" | "jpf" | "hdr" | "exr" | "dpx" | "pnm" | "pam" | "pgm"
            | "pbm" | "ppm" | "qoi" | "dds" | "insp" | "mpo" | "raw" | "dng" | "cr2" | "cr3"
            | "crw" | "arw" | "nef" | "nrw" | "orf" | "ori" | "raf" | "rw2" | "srw" | "rwl"
            | "pef" | "3fr" | "fff" | "iiq" | "mos" | "mrw" | "srf" | "sr2" | "x3f" | "gpr"
            | "kdc" | "dcr" | "erf" | "mef" | "ptx" | "nefx" | "axr" | "dxo" | "heics" | "avci"
            | "j2k" | "cur" | "pict" | "pct" | "sgi" | "pic" | "astc" | "ktx" | "ktx2" | "pvr"
            | "atx" | "dcm" | "dicom" | "cot" => Self::Image,
            "mp4" | "m4v" | "mov" | "qt" | "mkv" | "webm" | "avi" | "divx" | "mpg" | "mpeg"
            | "wmv" | "flv" | "vob" | "mts" | "m2ts" | "m2v" | "dv" | "3gp" | "3g2" | "ogv"
            | "mxf" | "r3d" | "braw" | "nev" | "crm" | "insv" | "lrv" | "h264" | "hevc"
            | "3gpp" | "3gpp2" | "m2t" | "m2p" | "mkv3d" | "eyetv" => Self::Video,
            "mp3" | "m4a" | "m4b" | "m4p" | "m4r" | "aac" | "alac" | "flac" | "ogg" | "oga"
            | "opus" | "wav" | "wave" | "bwf" | "aif" | "aiff" | "aifc" | "caf" | "wma" | "wv"
            | "ape" | "mpc" | "mid" | "midi" | "dsf" | "dsd" | "amr" | "mp2" | "sd2" => Self::Audio,
            "pdf" | "doc" | "docx" | "docm" | "xls" | "xlsx" | "xlsm" | "ppt" | "pptx" | "pptm"
            | "pages" | "numbers" | "key" | "odt" | "ods" | "odp" | "ott" | "rtf" | "rtfd"
            | "txt" | "text" | "md" | "markdown" | "csv" | "tsv" | "epub" | "mobi" | "azw3"
            | "eml" | "msg" | "srt" | "vtt" | "nfo" | "tex" | "log" | "dotx" | "dotm" | "xltx"
            | "xltm" | "xlsb" | "potx" | "potm" | "ppsx" | "ppsm" | "vsdx" | "vsdm" | "odg"
            | "otg" | "ots" | "otp" | "odm" | "odf" | "odc" | "odb" | "pps" | "dot" | "pot"
            | "xlt" | "pages-tef" | "numbers-tef" | "key-tef" | "emlx" | "webarchive" | "ics"
            | "vcf" | "webloc" | "textclipping" | "plist" => Self::Document,
            "zip" | "zipx" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "txz" | "7z" | "rar" | "zst"
            | "lz" | "lz4" | "cab" | "dmg" | "iso" | "img" | "sparseimage" | "jar" | "apk"
            | "ipa" | "cbz" | "cbr" | "war" | "xar" | "pkg" | "deb" | "rpm" => Self::Archive,
            "psd" | "psb" | "ai" | "eps" | "indd" | "idml" | "xd" | "fig" | "sketch" | "svg"
            | "svgz" | "afphoto" | "afdesign" | "afpub" | "pxm" | "pxd" | "procreate" | "kra"
            | "xcf" | "ora" | "cdr" | "c4d" | "blend" | "fbx" | "obj" | "gltf" | "glb" | "stl"
            | "step" | "stp" | "dwg" | "dxf" | "usd" | "usdz" | "aep" | "prproj" | "drp"
            | "otf" | "ttf" | "ttc" | "woff" | "woff2" | "dfont" | "otc" | "3mf" | "fcstd"
            | "krz" | "jam" | "deck" | "eip" | "af" | "qxd" | "qxp" | "ezdraw" | "ezddata"
            | "reb" | "amb" | "fpa" | "usda" | "usdc" | "dae" | "scn" | "skp" => Self::Design,
            "rs" | "c" | "h" | "cc" | "cpp" | "hpp" | "cs" | "m" | "mm" | "swift" | "go" | "py"
            | "js" | "mjs" | "ts" | "tsx" | "jsx" | "vue" | "svelte" | "java" | "kt" | "rb"
            | "php" | "sh" | "bash" | "zsh" | "ps1" | "sql" | "lua" | "dart" | "json" | "toml"
            | "xml" | "yaml" | "yml" | "html" | "htm" | "css" | "scss" | "cjs" | "cxx" | "hxx"
            | "ipynb" | "r" | "scala" | "zig" | "clj" | "ex" | "exs" | "fish" | "ini" | "conf"
            | "cfg" | "jsonl" | "metal" => Self::Code,
            _ => Self::Other,
        }
    }
}

/// Avoid a cache lookup, worker and filesystem probes for unsupported types.
/// Archive members are indexed separately by the scanner.
pub(crate) fn has_reader(path: &Path) -> bool {
    let ext = extension(path);
    match Kind::from_extension(&ext) {
        Kind::Image | Kind::Audio | Kind::Video | Kind::Code => true,
        #[cfg(target_os = "macos")]
        Kind::Other => registered_content(&ext),
        #[cfg(target_os = "macos")]
        Kind::Archive if ext == "cbr" => true,
        Kind::Document | Kind::Design if cfg!(target_os = "macos") => true,
        Kind::Design if matches!(ext.as_str(), "psd" | "psb") => true,
        Kind::Document | Kind::Design | Kind::Archive => documents::format(&ext).is_some(),
        _ => false,
    }
}

// A user-installed Quick Look extension can support a format unknown to
// openNF. Resolve each suffix once, without consulting the source volume.
#[cfg(target_os = "macos")]
fn registered_content(ext: &str) -> bool {
    use std::{cell::RefCell, collections::HashMap};
    if ext.is_empty() || ext.len() > 64 {
        return false;
    }
    thread_local! {
        static TYPES: RefCell<HashMap<String, bool>> = RefCell::default();
    }
    TYPES.with_borrow_mut(|types| {
        if let Some(&result) = types.get(ext) {
            return result;
        }
        if types.len() >= 512 {
            types.clear();
        }
        let result = crate::platform::content_type(ext);
        types.insert(ext.to_owned(), result);
        result
    })
}

/// Enrichment is optional. Keep partial metadata if a reader encounters a damaged file.
/// The caller supplies a fresh thumbnail path and never passes directories or symlinks.
pub fn inspect(path: &Path, thumbnail_target: &Path) -> String {
    inspect_to(
        path,
        Target {
            path: thumbnail_target,
            mode: PreviewMode::default(),
        },
    )
}

pub(crate) fn inspect_to(path: &Path, target: Target<'_>) -> String {
    let ext = extension(path);
    let kind = Kind::from_extension(&ext);
    let mut details = Details::default();
    #[cfg(target_os = "macos")]
    if (kind == Kind::Video || matches!(ext.as_str(), "pdf" | "ai"))
        && let Some((jpeg, pages)) =
            crate::platform::thumbnail(path, kind != Kind::Video, target.mode.edge())
    {
        if pages > 0 {
            details.field("Pages", &pages.to_string());
        }
        if !jpeg.is_empty() {
            let _ = target.save(&jpeg);
        }
    }
    let _ = match kind {
        Kind::Image => photo::image(path, target, &ext, &mut details),
        Kind::Audio => audio(path, target, &mut details),
        Kind::Video
            if matches!(
                ext.as_str(),
                "mp4" | "mov" | "qt" | "m4v" | "3gp" | "3g2" | "3gpp" | "3gpp2" | "lrv"
            ) =>
        {
            movie::inspect(path, &mut details)
        }
        Kind::Design if matches!(ext.as_str(), "psd" | "psb") => {
            photo::photoshop(path, target, &mut details)
        }
        Kind::Design | Kind::Archive | Kind::Document | Kind::Code => {
            documents::inspect(path, target, &ext, &mut details)
        }
        _ => Ok(()),
    };
    #[cfg(target_os = "macos")]
    if quick_look_candidate(kind, &ext) && !target.path.exists() {
        target.quick_look(path);
    }
    details.0.join("\n")
}

#[cfg(target_os = "macos")]
fn quick_look_candidate(kind: Kind, ext: &str) -> bool {
    match kind {
        // Never retry rejected portable rasters (including over-budget images)
        // or binary files masquerading as text. Audio without artwork often
        // yields the same music-note icon even in thumbnail-only mode.
        Kind::Image => photo::raster_format(ext).is_none(),
        Kind::Video => true,
        Kind::Archive => ext == "cbr",
        // Package readers choose between a provider and embedded artwork.
        Kind::Document | Kind::Design => {
            matches!(documents::format(ext), None | Some(documents::Format::Pdf))
        }
        Kind::Other => registered_content(ext),
        _ => false,
    }
}

#[derive(Default)]
struct Details(Vec<String>);

impl Details {
    const FIELD_LIMIT: usize = 256;

    fn field(&mut self, name: &str, value: &str) {
        let text: String = value
            .chars()
            .take(Self::FIELD_LIMIT)
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let text = text.trim();
        if !text.is_empty() {
            self.0.push(format!("{name}: {text}"));
        }
    }

    fn dimensions(&mut self, width: u32, height: u32) {
        if width != 0 && height != 0 {
            self.field("Dimensions", &format!("{width} × {height}"));
        }
    }

    fn duration(&mut self, seconds: u64) {
        let label = if seconds >= 3600 {
            format!(
                "{}:{:02}:{:02}",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60
            )
        } else {
            format!("{}:{:02}", seconds / 60, seconds % 60)
        };
        self.field("Duration", &label);
    }
}

fn prefix(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)?.take(limit).read_to_end(&mut data)?;
    Ok(data)
}

fn audio(path: &Path, target: Target<'_>, details: &mut Details) -> anyhow::Result<()> {
    let file = Probe::open(path)?.guess_file_type()?.read()?;
    let properties = file.properties();
    if !properties.duration().is_zero() {
        details.duration(properties.duration().as_secs());
    }
    if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
        for (name, value) in [
            ("Artist", tag.artist()),
            ("Album", tag.album()),
            ("Title", tag.title()),
            ("Genre", tag.genre()),
        ] {
            if let Some(value) = value {
                details.field(name, &value);
            }
        }
        if let Some(date) = tag.date() {
            details.field("Year", &date.year.to_string());
        }
    }
    if let Some(rate) = properties.sample_rate() {
        details.field("Sample rate", &format!("{rate} Hz"));
    }
    if let Some(channels) = properties.channels() {
        details.field("Channels", &channels.to_string());
    }
    if let Some(rate) = properties.audio_bitrate() {
        details.field("Bitrate", &format!("{rate} kbps"));
    }
    let mut artwork = file.tags().iter().flat_map(|tag| tag.pictures());
    if let Some(picture) = artwork
        .clone()
        .find(|p| p.pic_type() == lofty::picture::PictureType::CoverFront)
        .or_else(|| artwork.next())
    {
        photo::embedded(picture.data(), target)?;
    }
    Ok(())
}

pub(crate) use buffered::{Buffered, BufferedFormat};
pub(crate) use documents::open_zip;
pub(crate) use photo::{clean_cached_exif, save_preview};
