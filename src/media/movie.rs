//! Read ISO BMFF / QuickTime metadata without loading media payloads.
//! <https://developer.apple.com/documentation/quicktime-file-format/atoms>
use super::Details;
use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

#[derive(Default)]
struct Movie {
    duration: Option<u64>,
    dimensions: Option<(u32, u32)>,
    codec: Option<&'static str>,
    atoms: usize,
}

pub(super) fn inspect(path: &Path, details: &mut Details) -> anyhow::Result<()> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut movie = Movie::default();
    movie.walk(&mut BufReader::new(file), 0, size, 0)?;
    if let Some((w, h)) = movie.dimensions {
        details.dimensions(w, h);
    }
    if let Some(seconds) = movie.duration {
        details.duration(seconds);
    }
    if let Some(codec) = movie.codec {
        details.field("Codec", codec);
    }
    Ok(())
}

impl Movie {
    fn walk(
        &mut self,
        reader: &mut (impl Read + Seek),
        mut pos: u64,
        end: u64,
        depth: usize,
    ) -> io::Result<()> {
        while end - pos >= 8 && self.atoms < 4096 {
            self.atoms += 1;
            reader.seek(SeekFrom::Start(pos))?;
            let mut header = [0; 8];
            reader.read_exact(&mut header)?;
            let (size, header_size) = match u32::from_be_bytes(header[..4].try_into().unwrap()) {
                0 => (end - pos, 8),
                1 if end - pos >= 16 => {
                    let mut extended = [0; 8];
                    reader.read_exact(&mut extended)?;
                    (u64::from_be_bytes(extended), 16)
                }
                size => (u64::from(size), 8),
            };
            if size < header_size || size > end - pos {
                break;
            }
            let start = pos + header_size;
            pos += size;
            match &header[4..] {
                b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" if depth < 5 => {
                    self.walk(reader, start, pos, depth + 1)?;
                }
                name @ (b"mvhd" | b"tkhd" | b"stsd") => {
                    let mut data = [0; 96];
                    let len = (pos - start).min(data.len() as u64) as usize;
                    reader.read_exact(&mut data[..len])?;
                    let word =
                        |index| u32::from_be_bytes(data[index..index + 4].try_into().unwrap());
                    match name {
                        b"mvhd" => {
                            let (scale, ticks) = match data[0] {
                                0 if len >= 20 && word(16) != u32::MAX => {
                                    (word(12), u64::from(word(16)))
                                }
                                1 if len >= 32 => (
                                    word(20),
                                    u64::from_be_bytes(data[24..32].try_into().unwrap()),
                                ),
                                _ => continue,
                            };
                            if scale != 0 && ticks != u64::MAX && ticks > 0 {
                                self.duration = Some(ticks / u64::from(scale));
                            }
                        }
                        b"tkhd" => {
                            let offset = match data[0] {
                                0 if len >= 84 => 0,
                                1 if len >= 96 => 12,
                                _ => continue,
                            };
                            // Track dimensions are 16.16 fixed-point. Honor quarter turns.
                            let mut w = word(76 + offset) >> 16;
                            let mut h = word(80 + offset) >> 16;
                            if word(40 + offset) == 0 && word(44 + offset) != 0 {
                                std::mem::swap(&mut w, &mut h);
                            }
                            if w > 0 && h > 0 && self.dimensions.is_none() {
                                self.dimensions = Some((w, h));
                            }
                        }
                        b"stsd" if len >= 16 && word(4) > 0 => {
                            self.codec = match &data[12..16] {
                                b"avc1" | b"avc3" => Some("H.264"),
                                b"hvc1" | b"hev1" => Some("HEVC"),
                                b"av01" => Some("AV1"),
                                b"vp09" => Some("VP9"),
                                b"apch" | b"apcn" | b"apcs" | b"apco" | b"ap4h" | b"ap4x" => {
                                    Some("ProRes")
                                }
                                _ => self.codec,
                            };
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}
