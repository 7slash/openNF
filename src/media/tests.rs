use super::*;
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "opennf-media-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    fn target(&self) -> PathBuf {
        self.0.join("preview.jpg")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn classifies_offline_names_and_handles_unknown_extensions() {
    for (name, expected) in [
        ("clip.R3D", Kind::Video),
        ("photo.CR3", Kind::Image),
        ("shot.hEiC", Kind::Image),
        ("front.afdesign", Kind::Design),
        ("note.pages", Kind::Document),
        ("song.flac", Kind::Audio),
        ("archive.tar.gz", Kind::Archive),
        ("main.rs", Kind::Code),
        ("README", Kind::Other),
        (".gitignore", Kind::Other),
    ] {
        assert_eq!(Kind::for_path(Path::new(name)), expected);
    }
}

#[test]
fn generates_bounded_offline_preview_without_overwriting_files() {
    let scratch = Scratch::new();
    let source = scratch.0.join("blue.png");
    image::RgbImage::from_pixel(900, 450, image::Rgb([3, 7, 155]))
        .save(&source)
        .unwrap();
    let original = fs::read(&source).unwrap();
    assert_eq!(inspect(&source, &scratch.target()), "Dimensions: 900 × 450");
    assert_eq!(
        image::image_dimensions(scratch.target()).unwrap(),
        (640, 320)
    );
    inspect(&source, &source);
    assert_eq!(fs::read(&source).unwrap(), original);
    fs::remove_file(source).unwrap();
    assert!(image::open(scratch.target()).is_ok());
}

#[test]
fn reads_exif_and_rotates_preview() {
    let scratch = Scratch::new();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
        .encode_image(&image::RgbImage::new(15, 10))
        .unwrap();
    // Little-endian TIFF IFD with Model = "Cam" and Orientation = 6.
    let exif = b"Exif\0\0II*\0\x08\0\0\0\x02\0\x10\x01\x02\0\x04\0\0\0Cam\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let mut file = vec![0xff, 0xd8, 0xff, 0xe1];
    file.extend(((exif.len() + 2) as u16).to_be_bytes());
    file.extend(exif);
    file.extend(&jpeg[2..]);
    let path = scratch.write("shot.JPG", file);
    let metadata = inspect(&path, &scratch.target());
    assert!(metadata.contains("Dimensions: 10 × 15"), "{metadata}");
    assert!(metadata.contains("Camera: Cam"), "{metadata}");
    assert_eq!(image::image_dimensions(scratch.target()).unwrap(), (10, 15));
}

#[test]
fn extracts_audio_properties_from_pcm() {
    let scratch = Scratch::new();
    // One second of 8-bit, 8 kHz mono silence.
    let mut wave = b"RIFF\x64\x1f\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x40\x1f\0\0".to_vec();
    wave.resize(8044, 128);
    let metadata = inspect(&scratch.write("sample.wav", wave), &scratch.target());
    assert!(metadata.contains("Duration: 0:01"), "{metadata}");
    assert!(metadata.contains("Sample rate: 8000 Hz"), "{metadata}");
    assert!(!scratch.target().exists());
}

#[test]
fn reads_movie_headers_after_media_payload() {
    fn atom(name: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = ((8 + payload.len()) as u32).to_be_bytes().to_vec();
        out.extend(name);
        out.extend(payload);
        out
    }
    let scratch = Scratch::new();
    let mut mvhd = [0; 100];
    mvhd[12..16].copy_from_slice(&1000_u32.to_be_bytes());
    mvhd[16..20].copy_from_slice(&61000_u32.to_be_bytes());
    let mut tkhd = [0; 84];
    tkhd[76..78].copy_from_slice(&1920_u16.to_be_bytes());
    tkhd[80..82].copy_from_slice(&1080_u16.to_be_bytes());
    let mut contents = atom(b"mvhd", &mvhd);
    contents.extend(atom(b"trak", &atom(b"tkhd", &tkhd)));
    let mut movie = atom(b"mdat", &[1; 32768]);
    movie.extend(atom(b"moov", &contents));
    let metadata = inspect(&scratch.write("clip.mov", movie), &scratch.target());
    assert_eq!(metadata, "Dimensions: 1920 × 1080\nDuration: 1:01");
}

#[test]
fn reads_office_metadata_and_embedded_art() {
    let scratch = Scratch::new();
    let file = scratch.0.join("book.docx");
    let mut writer = zip::ZipWriter::new(File::create(&file).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("docProps/core.xml", options).unwrap();
    writer
        .write_all(b"<dc:title>Me &amp; You</dc:title><dc:creator>Ola</dc:creator>")
        .unwrap();
    writer
        .start_file("docProps/thumbnail.jpeg", options)
        .unwrap();
    image::codecs::jpeg::JpegEncoder::new(&mut writer)
        .encode_image(&image::RgbImage::new(8, 5))
        .unwrap();
    writer.finish().unwrap();
    assert_eq!(
        inspect(&file, &scratch.target()),
        "Title: Me & You\nAuthor: Ola"
    );
    assert_eq!(image::image_dimensions(scratch.target()).unwrap(), (8, 5));
}

#[test]
fn reads_pdf_information_and_caps_plain_text_at_a_utf8_boundary() {
    let scratch = Scratch::new();
    let pdf = scratch.write(
        "work.pdf",
        b"%PDF-1.6\n3 0 obj <</Title (Hello)/Author (Sam)>> endobj\ntrailer <</Info 3 0 R>>\n%%EOF",
    );
    assert_eq!(
        inspect(&pdf, &scratch.target()),
        "PDF version: 1.6\nTitle: Hello\nAuthor: Sam"
    );
    let text = scratch.write("day.md", "🌎\n".repeat(500));
    let details = inspect(&text, &scratch.target());
    assert_eq!(details.lines().count(), 1);
    assert_eq!(details.matches('🌎').count(), 128);
}

#[test]
fn skips_damaged_files_and_inconsistent_archives() {
    let scratch = Scratch::new();
    for name in [
        "bad.jpg", "bad.dng", "bad.heic", "bad.mp4", "bad.wav", "bad.psd", "bad.docx",
    ] {
        let path = scratch.write(name, [0xff; 32]);
        assert_eq!(inspect(&path, &scratch.target()), "");
    }
    assert!(!scratch.target().exists());
    let mut trailer = [0; 22];
    trailer[..4].copy_from_slice(b"PK\x05\x06");
    trailer[10..12].copy_from_slice(&1000_u16.to_le_bytes());
    assert!(open_zip(&scratch.write("bad.zip", trailer)).is_err());
}

#[test]
fn extracts_a_tiff_camera_preview_without_decoding_the_raw_sensor_data() {
    let scratch = Scratch::new();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
        .encode_image(&image::RgbImage::new(12, 8))
        .unwrap();
    // TIFF-based camera file. IFD0 has the sensor dimensions and IFD1 points to JPEG data.
    let mut tiff = b"II*\0\x08\0\0\0".to_vec();
    for (fields, next) in [
        ([(0x100u16, 3600u32), (0x101, 2400)], 38u32),
        ([(0x201, 68), (0x202, jpeg.len() as u32)], 0),
    ] {
        tiff.extend(2u16.to_le_bytes());
        for (tag, value) in fields {
            tiff.extend(tag.to_le_bytes());
            tiff.extend(4u16.to_le_bytes());
            tiff.extend(1u32.to_le_bytes());
            tiff.extend(value.to_le_bytes());
        }
        tiff.extend(next.to_le_bytes());
    }
    tiff.extend(jpeg);
    let source = scratch.write("camera.dng", tiff);
    assert_eq!(
        inspect(&source, &scratch.target()),
        "Dimensions: 3600 × 2400"
    );
    assert_eq!(image::image_dimensions(scratch.target()).unwrap(), (12, 8));
}

#[test]
fn extracts_photoshop_thumbnail_from_a_named_resource() {
    let scratch = Scratch::new();
    let mut resource = vec![0; 28];
    resource[..4].copy_from_slice(&1u32.to_be_bytes());
    image::codecs::jpeg::JpegEncoder::new(&mut resource)
        .encode_image(&image::RgbImage::new(9, 12))
        .unwrap();
    let mut psd = vec![0; 30];
    psd[..6].copy_from_slice(b"8BPS\0\x01");
    psd[14..18].copy_from_slice(&2000u32.to_be_bytes());
    psd[18..22].copy_from_slice(&1500u32.to_be_bytes());
    psd.extend((14 + resource.len() as u32).to_be_bytes());
    psd.extend(b"8BIM\x04\x0c\x02Hi\0");
    psd.extend((resource.len() as u32).to_be_bytes());
    psd.extend(resource);
    let source = scratch.write("art.psd", psd);
    assert_eq!(
        inspect(&source, &scratch.target()),
        "Dimensions: 1500 × 2000"
    );
    assert_eq!(image::image_dimensions(scratch.target()).unwrap(), (9, 12));
}
