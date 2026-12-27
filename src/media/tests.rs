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

#[cfg(target_os = "macos")]
#[test]
fn native_jpeg_preview_checks_headers_scales_the_source_and_preserves_color() {
    use crate::platform::{encode_rgb, jpeg_thumbnail};
    let pixels = image::RgbImage::from_fn(1280, 640, |x, _| {
        if x < 640 {
            image::Rgb([220, 10, 20])
        } else {
            image::Rgb([20, 10, 220])
        }
    });
    let original = encode_rgb(&pixels).unwrap();
    assert!(jpeg_thumbnail(&original, (1280, 639), 1, 640, false).is_none());
    assert!(jpeg_thumbnail(&original, pixels.dimensions(), 6, 640, false).is_none());
    let preview = jpeg_thumbnail(&original, pixels.dimensions(), 1, 640, false).unwrap();
    let thumb = image::load_from_memory(&preview).unwrap().into_rgb8();
    assert_eq!(thumb.dimensions(), (640, 320));
    assert!(thumb.get_pixel(100, 100)[0] > 180);
    assert!(thumb.get_pixel(500, 100)[2] > 180);

    let scratch = Scratch::new();
    let path = scratch.write("large.jpg", &original);
    inspect(&path, &path);
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn jpeg_preview_handles_long_headers_and_rejects_excessive_pixel_counts() {
    let scratch = Scratch::new();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
        .encode_image(&image::RgbImage::new(16, 8))
        .unwrap();
    // Valid comment segments push the image header beyond the fast prefix.
    let mut padded = jpeg[..2].to_vec();
    for _ in 0..3 {
        padded.extend([0xff, 0xfe, 0xff, 0xff]);
        padded.resize(padded.len() + 65_533, b' ');
    }
    padded.extend(&jpeg[2..]);
    let path = scratch.write("long.jpg", padded);
    assert_eq!(inspect(&path, &scratch.target()), "Dimensions: 16 × 8");
    assert_eq!(image::image_dimensions(scratch.target()).unwrap(), (16, 8));
    fs::remove_file(scratch.target()).unwrap();

    let frame = jpeg.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
    jpeg[frame + 5..frame + 9].copy_from_slice(&[0x20, 0, 0x20, 0]);
    let path = scratch.write("oversize.jpg", jpeg);
    assert_eq!(inspect(&path, &scratch.target()), "Dimensions: 8192 × 8192");
    assert!(!scratch.target().exists());
}

#[test]
fn reads_exif_and_rotates_preview() {
    use exif::{Field, In, Tag, Value, experimental::Writer};
    use image::ImageEncoder;

    let scratch = Scratch::new();
    // Fixed-width fields can have many NULs after the text or be entirely blank.
    let mut lens = b"NIKKOR Z 24-70mm f/4 S".to_vec();
    lens.resize(64, 0);
    let fields = [
        (Tag::Model, Value::Ascii(vec![b"Cam".to_vec()])),
        (
            Tag::Make,
            Value::Ascii(vec![
                b" Studio ".to_vec(),
                b" ".to_vec(),
                b"\"ABC\"".to_vec(),
            ]),
        ),
        (Tag::Orientation, Value::Short(vec![6])),
        (Tag::LensModel, Value::Ascii(vec![lens])),
        (Tag::Artist, Value::Ascii(vec![vec![0; 36]])),
        (
            Tag::DateTimeOriginal,
            Value::Ascii(vec![b"2026:07:14 13:19:03".to_vec()]),
        ),
        (Tag::FocalLength, Value::Rational(vec![(24, 1).into()])),
    ]
    .map(|(tag, value)| Field {
        tag,
        ifd_num: In::PRIMARY,
        value,
    });
    let mut writer = Writer::new();
    for field in &fields {
        writer.push_field(field);
    }
    let mut exif = std::io::Cursor::new(Vec::new());
    writer.write(&mut exif, true).unwrap();
    let mut jpeg = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new(&mut jpeg);
    encoder.set_exif_metadata(exif.into_inner()).unwrap();
    encoder.encode_image(&image::RgbImage::new(15, 10)).unwrap();
    let path = scratch.write("shot.JPG", jpeg);
    let metadata = inspect(&path, &scratch.target());
    assert_eq!(
        metadata,
        "Dimensions: 10 × 15\nCamera: Cam\nMake: Studio, \"ABC\"\nLens: NIKKOR Z 24-70mm f/4 S\n\
         Captured: 2026-07-14 13:19:03\nFocal length: 24 mm"
    );
    assert_eq!(image::image_dimensions(scratch.target()).unwrap(), (10, 15));
}

#[test]
fn cached_exif_cleanup_recognizes_truncated_padding_and_preserves_punctuation() {
    let photo = Path::new("shot.NEF");
    let mut legacy = format!("Wide\",{}", " \"\",".repeat(80));
    legacy.truncate(Details::FIELD_LIMIT);
    assert_eq!(
        clean_cached_exif(
            photo,
            format!("Lens: {legacy}\nCamera: Cam\",\nCaptured: ,")
        ),
        "Lens: Wide\nCamera: Cam"
    );
    let clean = "Make: Studio, \"ABC\"\nArtist: Doe, Jane \"JJ\",\nLens: 24,5 mm";
    assert_eq!(clean_cached_exif(photo, clean.into()), clean);
    let audio = "Artist: , \"\",\nAlbum: A, B";
    assert_eq!(
        clean_cached_exif(Path::new("song.mp3"), audio.into()),
        audio
    );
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

fn atom(name: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = ((8 + payload.len()) as u32).to_be_bytes().to_vec();
    out.extend(name);
    out.extend(payload);
    out
}

#[test]
fn reads_movie_headers_after_media_payload() {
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

#[cfg(target_os = "macos")]
fn sample_movie(colors: &[[u8; 3]]) -> Vec<u8> {
    // One chunk of original JPEG samples, each displayed for one second.
    // https://developer.apple.com/documentation/quicktime-file-format/sample_table_atom
    fn words(values: &[u32]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_be_bytes())
            .collect()
    }
    let count = colors.len() as u32;
    let duration = 600 * count;
    let mut sizes = vec![0, 0, count];
    let mut payload = Vec::new();
    for &color in colors {
        let start = payload.len();
        image::codecs::jpeg::JpegEncoder::new(&mut payload)
            .encode_image(&image::RgbImage::from_pixel(80, 40, image::Rgb(color)))
            .unwrap();
        sizes.push((payload.len() - start) as u32);
    }
    let mut file = atom(b"ftyp", b"qt  \0\0\0\0qt  ");
    let offset = file.len() as u32 + 8;
    file.extend(atom(b"mdat", &payload));
    let mut movie = [0; 25];
    movie[3..6].copy_from_slice(&[600, duration, 1 << 16]);
    movie[24] = 2;
    let mut track = [0; 21];
    track[0] = 7;
    track[3] = 1;
    track[5] = duration;
    for header in [&mut movie[..], &mut track[..]] {
        header[9] = 1 << 16;
        header[13] = 1 << 16;
        header[17] = 1 << 30;
    }
    track[18..20].copy_from_slice(&[80 << 16, 40 << 16]);
    let mut sample = [0u8; 78];
    sample[7] = 1;
    sample[24..36].copy_from_slice(&words(&[(80 << 16) | 40, 72 << 16, 72 << 16]));
    sample[41] = 1;
    sample[74..].copy_from_slice(&[0, 24, 255, 255]);
    let mut table = atom(b"stsd", &[words(&[0, 1]), atom(b"jpeg", &sample)].concat());
    table.extend(atom(b"stts", &words(&[0, 1, count, 600])));
    table.extend(atom(b"stsc", &words(&[0, 1, 1, count, 1])));
    table.extend(atom(b"stsz", &words(&sizes)));
    table.extend(atom(b"stco", &words(&[0, 1, offset])));
    let refs = [words(&[0, 1]), atom(b"url ", &words(&[1]))].concat();
    let mut info = atom(b"vmhd", &words(&[1, 0, 0]));
    info.extend(atom(b"dinf", &atom(b"dref", &refs)));
    info.extend(atom(b"stbl", &table));
    let mut media = atom(b"mdhd", &words(&[0, 0, 0, 600, duration, 0]));
    let mut handler = [0; 25];
    handler[4..12].copy_from_slice(b"mhlrvide");
    media.extend(atom(b"hdlr", &handler));
    media.extend(atom(b"minf", &info));
    let trak = [atom(b"tkhd", &words(&track)), atom(b"mdia", &media)].concat();
    let moov = [atom(b"mvhd", &words(&movie)), atom(b"trak", &trak)].concat();
    file.extend(atom(b"moov", &moov));
    file
}

#[cfg(target_os = "macos")]
#[test]
fn extracts_an_offline_movie_frame() {
    let scratch = Scratch::new();
    let path = scratch.write("clip.mov", sample_movie(&[[5, 20, 200]]));
    inspect(&path, &scratch.target());
    fs::remove_file(path).unwrap();
    let pixels = image::open(scratch.target()).unwrap().to_rgb8();
    assert_eq!(pixels.dimensions(), (80, 40));
    assert!(pixels.get_pixel(40, 20)[2] > 150);
}

#[cfg(target_os = "macos")]
#[test]
fn movie_preview_skips_a_black_intro() {
    let scratch = Scratch::new();
    let mut colors = [[0; 3]; 10];
    colors[2] = [14, 215, 26];
    let path = scratch.write("clip.mov", sample_movie(&colors));
    let details = inspect(&path, &scratch.target());
    assert!(details.contains("Duration: 0:10"));
    let pixels = image::open(scratch.target()).unwrap().to_rgb8();
    assert!(pixels.get_pixel(40, 20)[1] > 150);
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
    let mut data = b"%PDF-1.6\n".to_vec();
    let mut offsets = vec![];
    let drawing = "0 0 1 rg 0 0 100 200 re f\n";
    for object in [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Count 1 /Kids [4 0 R] >>",
        "<< /Title (Hello) /Author (Sam) >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 200] /Rotate 90 /Resources << >> /Contents 5 0 R >>",
        &format!(
            "<< /Length {} >>\nstream\n{drawing}endstream",
            drawing.len()
        ),
    ] {
        offsets.push(data.len());
        writeln!(data, "{} 0 obj\n{object}\nendobj", offsets.len()).unwrap();
    }
    let xref = data.len();
    writeln!(data, "xref\n0 6\n0000000000 65535 f ").unwrap();
    for offset in offsets {
        writeln!(data, "{offset:010} 00000 n ").unwrap();
    }
    writeln!(
        data,
        "trailer << /Size 6 /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref}\n%%EOF"
    )
    .unwrap();
    let pdf = scratch.write("work.pdf", &data);
    let information = "PDF version: 1.6\nTitle: Hello\nAuthor: Sam";
    let details = inspect(&pdf, &scratch.target());
    #[cfg(target_os = "macos")]
    assert_eq!(details, format!("Pages: 1\n{information}"));
    #[cfg(not(target_os = "macos"))]
    assert_eq!(details, information);
    #[cfg(target_os = "macos")]
    {
        inspect(&pdf, &pdf);
        assert_eq!(fs::read(&pdf).unwrap(), data);
        fs::remove_file(pdf).unwrap();
        let pixels = image::open(scratch.target()).unwrap().to_rgb8();
        assert_eq!(pixels.dimensions(), (640, 320));
        let color = pixels.get_pixel(320, 160);
        assert!(color[2] > 230 && color[0] < 20);
    }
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

#[test]
fn original_display_preserves_straight_alpha_and_bounds_panorama_textures() {
    let scratch = Scratch::new();
    let path = scratch.0.join("transparent.png");
    image::RgbaImage::from_pixel(1400, 25, image::Rgba([200, 40, 20, 128]))
        .save(&path)
        .unwrap();
    for pixels in [
        decode_original(&path).unwrap(),
        photo::portable_original(&path, image::ImageFormat::Png).unwrap(),
    ] {
        assert_eq!(pixels.dimensions(), (1400, 25));
        let [blue, green, red, alpha] = pixels.get_pixel(10, 10).0;
        assert_eq!(alpha, 128);
        // Native BGRA conversion may round when undoing premultiplication.
        assert!(blue.abs_diff(20) <= 1 && green.abs_diff(40) <= 1 && red.abs_diff(200) <= 1);
    }
    let wide = scratch.0.join("panorama.png");
    image::RgbImage::new(20_480, 10).save(&wide).unwrap();
    assert_eq!(decode_original(&wide).unwrap().dimensions(), (16_384, 8));
    assert!(decode_original(&scratch.write("empty.jpg", [])).is_err());
    assert!(decode_original(&scratch.write("invalid.jpg", b"invalid")).is_err());
}

#[test]
fn embedded_mode_uses_the_camera_jpeg_and_generated_modes_use_the_original() {
    use exif::{Field, In, Tag, Value, experimental::Writer};
    use image::ImageEncoder;
    let scratch = Scratch::new();
    let mut preview = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut preview)
        .encode_image(&image::RgbImage::from_pixel(
            48,
            24,
            image::Rgb([220, 5, 25]),
        ))
        .unwrap();
    let orientation = Field {
        tag: Tag::Orientation,
        ifd_num: In::PRIMARY,
        value: Value::Short(vec![6]),
    };
    let mut writer = Writer::new();
    writer.push_field(&orientation);
    writer.set_jpeg(&preview, In::THUMBNAIL);
    let mut exif = std::io::Cursor::new(Vec::new());
    writer.write(&mut exif, true).unwrap();
    let mut jpeg = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new(&mut jpeg);
    encoder.set_exif_metadata(exif.into_inner()).unwrap();
    encoder
        .encode_image(&image::RgbImage::from_pixel(
            800,
            400,
            image::Rgb([25, 5, 220]),
        ))
        .unwrap();
    let path = scratch.write("camera.jpg", jpeg);
    for full in [
        decode_original(&path).unwrap(),
        photo::portable_original(&path, image::ImageFormat::Jpeg).unwrap(),
    ] {
        assert_eq!(full.dimensions(), (400, 800));
        assert!(full.get_pixel(10, 10)[0] > 180); // Blue in BGRA, unlike the red embedded JPEG.
    }
    for (mode, dimensions, channel) in [
        (PreviewMode::Embedded, (24, 48), 0),
        (PreviewMode::Small, (128, 256), 2),
        (PreviewMode::Medium, (320, 640), 2),
        (PreviewMode::Large, (400, 800), 2),
    ] {
        let target = scratch.target();
        assert_eq!(
            inspect_to(
                &path,
                Target {
                    path: &target,
                    mode
                }
            ),
            "Dimensions: 400 × 800"
        );
        let thumb = image::open(&target).unwrap().into_rgb8();
        assert_eq!(thumb.dimensions(), dimensions, "{mode:?}");
        assert!(thumb.get_pixel(10, 10)[channel] > 180);
        fs::remove_file(target).unwrap();
    }
}

#[cfg(target_os = "macos")]
#[test]
fn system_thumbnails_capture_document_contents_and_skip_generic_binaries() {
    let scratch = Scratch::new();
    assert!(!has_reader(Path::new("private.bin")));
    assert!(!has_reader(Path::new("data.unknown-opennf-format")));
    for (name, content) in [
        (
            "drawing.svg",
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 150"><rect width="300" height="150" fill="blue"/></svg>"#,
        ),
        ("story.rtf", r"{\rtf1\ansi\fs60 A typeset page}"),
        ("script.rs", "fn main() { println!(\"Hi\"); }"),
    ] {
        let path = scratch.write(name, content);
        let target = scratch.target();
        assert!(has_reader(&path));
        inspect_to(
            &path,
            Target {
                path: &target,
                mode: PreviewMode::Small,
            },
        );
        fs::remove_file(path).unwrap();
        let thumb = image::open(&target)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .into_rgb8();
        assert!(thumb.width().max(thumb.height()) <= 256);
        assert!(thumb.pixels().any(|p| p[0] < 180), "{name}");
        if name.ends_with(".svg") {
            assert_eq!(thumb.dimensions(), (256, 128));
            assert!(thumb.get_pixel(128, 64)[2] > 180);
        }
        fs::remove_file(target).unwrap();
    }
}
