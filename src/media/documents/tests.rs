use super::*;
use std::{
    fs,
    io::{Cursor, Write},
};

fn png(width: u32, height: u32) -> Result<Vec<u8>> {
    let mut data = Cursor::new(Vec::new());
    image::RgbImage::new(width, height).write_to(&mut data, image::ImageFormat::Png)?;
    Ok(data.into_inner())
}

fn check_preview(ext: &str, members: &[(&str, &[u8])], size: Option<(u32, u32)>) -> Result<String> {
    check_mode(ext, members, size, PreviewMode::default())
}

fn check_mode(
    ext: &str,
    members: &[(&str, &[u8])],
    size: Option<(u32, u32)>,
    mode: PreviewMode,
) -> Result<String> {
    let dir = std::env::temp_dir().join(format!(
        "opennf-package-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&dir)?;
    let file = dir.join(format!("document.{ext}"));
    let target = dir.join("preview.jpg");
    let mut package = zip::ZipWriter::new(File::create(&file)?);
    for &(name, bytes) in members {
        package.start_file(name, zip::write::SimpleFileOptions::default())?;
        package.write_all(bytes)?;
    }
    package.finish()?;
    let mut details = Details::default();
    let result = inspect(
        &file,
        Target {
            path: &target,
            mode,
        },
        ext,
        &mut details,
    );
    let dimensions = target
        .exists()
        .then(|| image::image_dimensions(&target))
        .transpose();
    fs::remove_dir_all(dir)?;
    assert_eq!(dimensions?, size, "{ext} {result:?}");
    Ok(details.0.join("\n"))
}

#[test]
fn generated_previews_prefer_the_flattened_artwork() -> Result<()> {
    let artwork = png(1000, 500)?;
    let thumbnail = png(72, 36)?;
    for (ext, name) in [("ora", "Thumbnails/thumbnail.png"), ("kra", "preview.png")] {
        let entries = [
            (name, thumbnail.as_slice()),
            ("mergedimage.png", artwork.as_slice()),
        ];
        check_mode(ext, &entries, Some((72, 36)), PreviewMode::Embedded)?;
        check_mode(ext, &entries, Some((256, 128)), PreviewMode::Small)?;
        check_mode(ext, &entries, Some((1000, 500)), PreviewMode::Large)?;
    }
    Ok(())
}

#[test]
fn epub_uses_manifest_cover_relative_to_the_opf() -> Result<()> {
    let container = br#"<container><rootfiles><rootfile full-path="Book/meta/book.opf"/></rootfiles></container>"#;
    for descriptor in [
        "<opf:item href='../img/front%20page.png' properties='custom:art cover-image'/>",
        "<meta content='art' name='cover'/><item id='art' href = '../img/front%20page.png'/>",
    ] {
        let opf = format!(
            "<package><dc:title>Night &amp; Day</dc:title>
             <!-- <item properties='cover-image' href='wrong.png'/> -->{descriptor}</package>"
        );
        let details = check_preview(
            "epub",
            &[
                ("META-INF/container.xml", container),
                ("Book/meta/book.opf", opf.as_bytes()),
                ("cover.png", &png(1, 1)?),
                ("Book/img/front page.png", &png(4, 9)?),
            ],
            Some((4, 9)),
        )?;
        assert_eq!(details, "Title: Night & Day");
    }
    Ok(())
}

#[test]
fn comics_choose_one_sorted_page_or_named_cover() -> Result<()> {
    let page = png(14, 21)?;
    let other = png(1, 1)?;
    check_preview(
        "cbz",
        &[
            ("__MACOSX/cover.png", &other),
            ("../cover.png", &other),
            ("art/._001.png", &other),
            ("art/010.png", &other),
            ("art/001.PNG", &page),
        ],
        Some((14, 21)),
    )?;
    check_preview(
        "cbz",
        &[("01.png", &other), ("Cover.png", &page)],
        Some((14, 21)),
    )?;
    Ok(())
}

#[test]
fn package_images_are_bounded_and_local() -> Result<()> {
    let mut image = png(23, 17)?;
    for (ext, member) in [
        ("fig", "thumbnail.png"),
        ("xd", "preview.png"),
        ("fcstd", "thumbnails/Thumbnail.png"),
        ("ora", "mergedimage.png"),
        ("krz", "preview.png"),
        ("odg", "Thumbnails/thumbnail.png"),
        ("pages", "preview-web.jpg"),
    ] {
        check_preview(ext, &[(member, &image)], Some((23, 17)))?;
    }
    let rels = br#"<Relationships><Relationship Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail" Target="/Metadata/print.png"/></Relationships>"#;
    check_preview(
        "3mf",
        &[("_rels/.rels", rels), ("Metadata/print.png", &image)],
        Some((23, 17)),
    )?;
    for link in [
        "../cover.png",
        "%2e%2e/cover.png",
        "/path.png",
        "https://example.org/file.png",
        "bad%",
    ] {
        assert!(member_path("book.opf", link).is_none());
    }
    image.resize(PREVIEW_BYTES as usize + 1, 0);
    check_preview("cbz", &[("cover.png", &image)], None)?;
    Ok(())
}
