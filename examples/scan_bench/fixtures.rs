//! Original, deterministic fixtures. No network, user files, hard links or external tools.
use anyhow::Result;
use image::{Rgb, RgbImage, codecs::jpeg::JpegEncoder};
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::Path,
    thread,
};
use zip::{ZipWriter, write::SimpleFileOptions};

pub const PROJECTS: usize = 12;
pub const PHOTOS: usize = 10;
pub const NOTES: usize = 48;
pub const MEMBERS: usize = 24;

pub const DAYS: usize = 5;

/// Five daily copies. One different project is edited each day.
/// Use separate files, even for projects unchanged since the preceding day.
pub fn backups(root: &Path) -> Result<()> {
    let mut previous = root.join("Day 0");
    generate(&previous)?;
    for day in 1..DAYS {
        let current = root.join(format!("Day {day}"));
        fs::create_dir(&current)?;
        for n in 0..PROJECTS {
            let name = format!("Project {n:02}");
            let dest = current.join(&name);
            if n == day {
                project(&dest, PROJECTS + day - 1)?;
            } else {
                fs::create_dir(&dest)?;
                for entry in fs::read_dir(previous.join(&name))? {
                    let entry = entry?;
                    fs::copy(entry.path(), dest.join(entry.file_name()))?;
                }
            }
        }
        previous = current;
    }
    Ok(())
}

pub fn generate(root: &Path) -> Result<()> {
    fs::create_dir_all(root)?;
    // Fixture generation takes longer than a fast scan. Keep it outside all timers.
    thread::scope(|scope| {
        let mut tasks = Vec::new();
        for worker in 0..4 {
            tasks.push(scope.spawn(move || -> Result<()> {
                for n in (worker..PROJECTS).step_by(4) {
                    project(&root.join(format!("Project {n:02}")), n)?;
                }
                Ok(())
            }));
        }
        for task in tasks {
            task.join().unwrap()?;
        }
        Ok(())
    })
}

fn project(dir: &Path, n: usize) -> Result<()> {
    fs::create_dir(dir)?;
    for i in 0..PHOTOS {
        let seed = (PHOTOS * n + i) as u32;
        let (w, h) = [(4096, 3072), (6000, 4000), (7360, 4912)][seed as usize % 3];
        let pixels = pattern(w, h, seed);
        let mut out = BufWriter::new(File::create(dir.join(format!("Frame {i}.jpg")))?);
        JpegEncoder::new_with_quality(&mut out, 88).encode_image(&pixels)?;
        out.flush()?;
    }
    for (i, ext) in ["png", "tiff", "bmp", "ppm"].iter().enumerate() {
        let pixels = pattern(1440, 960, (n * 4 + i) as u32);
        pixels.save(dir.join(format!("Drawing.{ext}")))?;
    }
    for i in 0..NOTES {
        let ext = ["txt", "md", "csv", "rs", "svg", "bin"][i % 6];
        let data = match ext {
            "svg" => format!(r#"<svg xmlns="http://www.w3.org/2000/svg"><circle r="{i}"/></svg>"#),
            "rs" => format!("const PROJECT_{i}: usize = {n};"),
            "csv" => format!("project,entry\n{n},{i}\n"),
            "bin" => format!("\0{n}\0{i}").repeat(4096),
            _ => format!("Field notes {n}/{i} — café\n").repeat(50),
        };
        fs::write(dir.join(format!("Notes {i}.{ext}")), data)?;
    }
    fs::write(dir.join(".hidden"), "excluded")?;
    let mut wave = b"RIFF\x64\x1f\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x40\x1f\0\0".to_vec();
    wave.extend((0..8000).map(|i| (i * (n + 1)) as u8));
    fs::write(dir.join("Sound.wav"), wave)?;

    let mut book = ZipWriter::new(File::create(dir.join("Report.docx"))?);
    book.start_file("docProps/core.xml", SimpleFileOptions::default())?;
    write!(book, "<dc:title>Report {n}</dc:title>")?;
    book.finish()?;
    let mut zip = ZipWriter::new(File::create(dir.join("Archive.zip"))?);
    for i in 0..MEMBERS {
        zip.start_file(format!("Prior/draft-{i}.txt"), SimpleFileOptions::default())?;
        write!(zip, "Revision {i} for project {n}")?;
    }
    zip.finish()?;
    Ok(())
}

fn pattern(w: u32, h: u32, seed: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| {
        let grain = (((x * 37) ^ (y * 173) ^ (seed * 13)) % 17) as u8;
        let layer = ((x / 113 + y / 61 + seed) % 5) * 19;
        Rgb([
            ((x / 29 + seed * 17) % 160 + layer) as u8 + grain,
            ((y / 21 + seed * 23) % 210) as u8 + grain,
            ((x / 45 + y / 33 + layer) % 225) as u8 + grain,
        ])
    })
}
