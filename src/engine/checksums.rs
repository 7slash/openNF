//! SHA-256 over the original bytes. No full-file allocation or stale digest reuse.
use super::*;
use std::{fmt::Write, io::Read, sync::atomic::Ordering};

pub(super) fn hash(path: &Path, expected: &fs::Metadata, cancel: &AtomicBool) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let unchanged = |meta: &fs::Metadata| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if expected.dev() != meta.dev() || expected.ino() != meta.ino() {
                return false;
            }
        }
        meta.is_file()
            && !scan::is_link(meta)
            && expected.len() == meta.len()
            && expected.modified().ok() == meta.modified().ok()
            && expected.created().ok() == meta.created().ok()
    };
    ensure!(unchanged(&file.metadata()?), "File changed before reading");
    let value = digest(&mut file, cancel)?;
    ensure!(
        unchanged(&file.metadata()?) && unchanged(&path.symlink_metadata()?),
        "File changed while reading"
    );
    Ok(value)
}

// In-memory preview deduplication. This isn't a verification baseline:
// only hash() checks that the file stayed unchanged throughout the read.
pub(super) fn digest_bytes(bytes: &[u8]) -> [u8; 32] {
    #[cfg(target_os = "macos")]
    let mut sha = native::Sha256::new();
    #[cfg(not(target_os = "macos"))]
    let mut sha = portable::Sha256::new();
    sha.update(bytes);
    sha.finish()
}

fn digest(reader: &mut impl Read, cancel: &AtomicBool) -> Result<String> {
    #[cfg(target_os = "macos")]
    let mut sha = native::Sha256::new();
    #[cfg(not(target_os = "macos"))]
    let mut sha = portable::Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        ensure!(!cancel.load(Ordering::Relaxed), "Checksum cancelled");
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => sha.update(&buffer[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(hex(sha.finish()))
}

fn hex(bytes: [u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in bytes {
        write!(out, "{byte:02x}").unwrap();
    }
    out
}

#[cfg(target_os = "macos")]
mod native {
    // CommonCrypto/CommonDigest.h defines CC_SHA256_CTX as 26 32-bit words.
    #[repr(transparent)]
    pub(super) struct Sha256([u32; 26]);
    unsafe extern "C" {
        fn CC_SHA256_Init(ctx: *mut Sha256) -> i32;
        fn CC_SHA256_Update(ctx: *mut Sha256, bytes: *const u8, count: u32) -> i32;
        fn CC_SHA256_Final(out: *mut u8, ctx: *mut Sha256) -> i32;
    }
    impl Sha256 {
        pub(super) fn new() -> Self {
            let mut state = Self([0; 26]);
            // SAFETY: live, correctly aligned CC_SHA256_CTX.
            unsafe {
                CC_SHA256_Init(&mut state);
            }
            state
        }
        pub(super) fn update(&mut self, bytes: &[u8]) {
            for chunk in bytes.chunks(u32::MAX as usize) {
                // SAFETY: each borrowed slice fits CommonCrypto's 32-bit count.
                unsafe {
                    CC_SHA256_Update(self, chunk.as_ptr(), chunk.len() as u32);
                }
            }
        }
        pub(super) fn finish(mut self) -> [u8; 32] {
            let mut out = [0; 32];
            // SAFETY: exclusive initialized context and a full digest buffer.
            unsafe {
                CC_SHA256_Final(out.as_mut_ptr(), &mut self);
            }
            out
        }
    }
}

#[cfg(any(not(target_os = "macos"), test))]
mod portable {
    // FIPS 180-4 sections 4.2.2, 5.3.3 and 6.2.
    const ROUND: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    pub(super) struct Sha256 {
        state: [u32; 8],
        size: u64,
        tail: [u8; 64],
    }
    impl Sha256 {
        pub(super) fn new() -> Self {
            Self {
                state: [
                    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c,
                    0x1f83d9ab, 0x5be0cd19,
                ],
                size: 0,
                tail: [0; 64],
            }
        }
        pub(super) fn update(&mut self, mut chunk: &[u8]) {
            let filled = self.size as usize % 64;
            self.size += chunk.len() as u64;
            if filled > 0 {
                let take = (64 - filled).min(chunk.len());
                self.tail[filled..filled + take].copy_from_slice(&chunk[..take]);
                if filled + take < 64 {
                    return;
                }
                let block = self.tail;
                self.compress(&block);
                chunk = &chunk[take..];
            }
            let (blocks, tail) = chunk.as_chunks::<64>();
            for block in blocks {
                self.compress(block);
            }
            self.tail[..tail.len()].copy_from_slice(tail);
        }
        pub(super) fn finish(mut self) -> [u8; 32] {
            let bits = self.size.wrapping_mul(8).to_be_bytes();
            let mut pad = [0; 64];
            pad[0] = 0x80;
            self.update(&pad[..64 - (self.size as usize + 8) % 64]);
            self.update(&bits);
            let mut out = [0; 32];
            for (target, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.state) {
                target.copy_from_slice(&word.to_be_bytes());
            }
            out
        }
        fn compress(&mut self, block: &[u8; 64]) {
            let mut w = [0u32; 64];
            for (slot, bytes) in w.iter_mut().zip(block.as_chunks::<4>().0) {
                *slot = u32::from_be_bytes(*bytes);
            }
            for i in 16..64 {
                let x = w[i - 15];
                let y = w[i - 2];
                w[i] = w[i - 16]
                    .wrapping_add(x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3))
                    .wrapping_add(w[i - 7])
                    .wrapping_add(y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10));
            }
            let mut v = self.state;
            for (k, word) in ROUND.into_iter().zip(w) {
                let [a, b, c, d, e, f, g, h] = v;
                let t = h
                    .wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
                    .wrapping_add((e & f) ^ (!e & g))
                    .wrapping_add(k)
                    .wrapping_add(word);
                let u = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
                    .wrapping_add((a & b) ^ (b & c) ^ (a & c));
                v = [t.wrapping_add(u), a, b, c, d.wrapping_add(t), e, f, g];
            }
            for (slot, value) in self.state.iter_mut().zip(v) {
                *slot = slot.wrapping_add(value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_stops_before_another_read() {
        struct Once(AtomicBool);
        impl Read for &Once {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                assert!(!self.0.swap(true, Ordering::Relaxed));
                Ok(buf.len())
            }
        }
        let reader = Once(AtomicBool::new(false));
        assert!(digest(&mut &reader, &reader.0).is_err());
    }

    #[test]
    fn sha256_standard_vectors_and_arbitrary_chunk_boundaries() -> Result<()> {
        for (input, expected) in [
            (
                vec![],
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                b"abc".to_vec(),
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq".to_vec(),
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
            (
                vec![b'a'; 1_000_000],
                "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0",
            ),
        ] {
            assert_eq!(
                digest(&mut input.as_slice(), &AtomicBool::new(false))?,
                expected
            );
            assert_eq!(hex(digest_bytes(&input)), expected);
            let mut portable = portable::Sha256::new();
            for chunk in input.chunks(39) {
                portable.update(chunk);
            }
            assert_eq!(hex(portable.finish()), expected);
        }
        Ok(())
    }
}
