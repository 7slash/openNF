//! Root identity combines the volume with its cataloged directory. Device
//! numbers alone may change on remount or be reused by an unrelated disk.
use super::*;
use std::fs::Metadata;

#[derive(Default)]
pub(super) struct Volume {
    pub identity: String,
    pub capacity: Option<u64>,
    pub available: Option<u64>,
}

impl Catalog {
    /// A cheap eligibility check. Call is_online() separately on a worker.
    pub fn can_auto_refresh(&self) -> bool {
        !self.identity_conflict && self.identity.as_deref().is_some_and(strong)
    }

    pub fn is_online(&self) -> bool {
        volume(&self.root).is_ok_and(|current| {
            self.identity
                .as_ref()
                .is_none_or(|id| *id == current.identity)
        })
    }
}

pub(super) fn strong(id: &str) -> bool {
    id.starts_with("uuid:") || id.starts_with("win:")
}

pub(super) fn volume(root: &Path) -> Result<Volume> {
    let meta = root.symlink_metadata()?;
    ensure!(
        meta.is_dir() && !scan::is_link(&meta),
        "Choose a folder or mounted volume directly."
    );
    Ok(query(root, &meta))
}

#[cfg(target_os = "linux")]
pub(super) fn scan_volume(root: &Path) -> Result<Volume> {
    let mut result = volume(root)?;
    // Once per scan only. No shell, paths are separate arguments. Capacity
    // is optional on machines without GNU-compatible df.
    if let Ok(output) = std::process::Command::new("/bin/df")
        .args(["-B1", "--output=size,avail", "--"])
        .arg(root)
        .env("LC_ALL", "C")
        .output()
        && output.status.success()
        && let Ok(text) = std::str::from_utf8(&output.stdout)
        && let Some(row) = text.lines().nth(1)
    {
        let mut fields = row.split_ascii_whitespace();
        let mut bytes = || u64::try_from(fields.next()?.parse::<i64>().ok()?).ok();
        result.capacity = bytes();
        result.available = bytes();
    }
    Ok(result)
}

#[cfg(not(target_os = "linux"))]
pub(super) use volume as scan_volume;

#[cfg(unix)]
pub(super) fn file_key(_path: &Path, meta: &Metadata, source: &Metadata) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    // Inodes may be recycled. Include birth time at full available precision.
    // Nested mounts have their own inode namespace.
    let birth = meta
        .created()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let dev = if meta.dev() == source.dev() {
        0
    } else {
        meta.dev()
    };
    (meta.ino() != 0 && birth != 0).then(|| format!("{dev:x}:{:x}:{birth:x}", meta.ino()))
}

#[cfg(unix)]
fn unix_volume(meta: &Metadata, uuid: Option<String>) -> Volume {
    use std::os::unix::fs::MetadataExt;
    let dir = file_key(Path::new(""), meta, meta);
    let identity = match (uuid, dir) {
        (Some(uuid), Some(dir)) => format!("uuid:{uuid}:{dir}"),
        (_, key) => format!(
            "weak:{:x}:{}",
            meta.dev(),
            key.unwrap_or_else(|| format!("{:x}", meta.ino()))
        ),
    };
    Volume {
        identity,
        ..Default::default()
    }
}

#[cfg(target_os = "macos")]
fn query(root: &Path, meta: &Metadata) -> Volume {
    use std::ffi::{CString, c_char, c_uint};
    use std::os::unix::ffi::OsStrExt;
    // getattrlist(2), <sys/attr.h>. Request fixed-width slots even for
    // unsupported attributes and inspect the returned mask before using them.
    const RETURNED: u32 = 0x80000000;
    const VOL_INFO: u32 = 0x80000000;
    const SIZE: u32 = 4;
    const AVAILABLE: u32 = 16;
    const CAPABILITIES: u32 = 0x20000;
    const UUID: u32 = 0x40000;
    const PACK_INVALID: u32 = 8;
    #[repr(C)]
    struct AttrList {
        count: u16,
        reserved: u16,
        fields: [u32; 5],
    }
    unsafe extern "C" {
        fn getattrlist(
            path: *const c_char,
            attrs: *mut AttrList,
            output: *mut u8,
            len: usize,
            options: c_uint,
        ) -> i32;
    }
    let Ok(path) = CString::new(root.as_os_str().as_bytes()) else {
        return unix_volume(meta, None);
    };
    let mut attrs = AttrList {
        count: 5,
        reserved: 0,
        fields: [
            RETURNED,
            VOL_INFO | SIZE | AVAILABLE | CAPABILITIES | UUID,
            0,
            0,
            0,
        ],
    };
    // length + returned attribute_set_t + two off_t + capabilities + UUID
    let mut buf = [0u8; 4 + 20 + 16 + 32 + 16];
    // SAFETY: NUL-terminated path, live attrlist and explicit output buffer size.
    let code = unsafe {
        getattrlist(
            path.as_ptr(),
            &mut attrs,
            buf.as_mut_ptr(),
            buf.len(),
            PACK_INVALID,
        )
    };
    let word = |i| u32::from_ne_bytes(buf[i..i + 4].try_into().unwrap());
    if code != 0 || word(0) as usize != buf.len() {
        return unix_volume(meta, None);
    }
    let flags = word(8);
    // Capability zero, bit 0 is VOL_CAP_FMT_PERSISTENTOBJECTIDS.
    let persistent = flags & CAPABILITIES != 0 && word(40) & word(56) & 1 != 0;
    let uuid = (persistent && flags & UUID != 0 && buf[72..] != [0; 16]).then(|| {
        format!(
            "{:032x}",
            u128::from_be_bytes(buf[72..].try_into().unwrap())
        )
    });
    let mut result = unix_volume(meta, uuid);
    let bytes = |i| u64::try_from(i64::from_ne_bytes(buf[i..i + 8].try_into().unwrap())).ok();
    if flags & SIZE != 0 {
        result.capacity = bytes(24);
    }
    if flags & AVAILABLE != 0 {
        result.available = bytes(32);
    }
    result
}

#[cfg(all(unix, not(target_os = "macos")))]
fn query(_root: &Path, meta: &Metadata) -> Volume {
    use std::os::unix::fs::MetadataExt;
    // Linux udev publishes UUID symlinks for local block devices. Network
    // mounts and other filesystems without such a mapping stay manual-only.
    let uuid = fs::read_dir("/dev/disk/by-uuid").ok().and_then(|entries| {
        entries.flatten().find_map(|entry| {
            let dev = fs::metadata(entry.path()).ok()?.rdev();
            (dev != 0 && dev == meta.dev())
                .then(|| entry.file_name().to_string_lossy().into_owned())
        })
    });
    unix_volume(meta, uuid)
}

#[cfg(windows)]
pub(super) fn file_key(path: &Path, meta: &Metadata, _: &Metadata) -> Option<String> {
    use std::os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    };
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(file: std::os::windows::io::RawHandle, info: *mut u32)
        -> i32;
    }
    // Backup semantics allow directory handles. Open reparse points directly.
    let file = fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(0x02200000)
        .open(path)
        .ok()?;
    // BY_HANDLE_FILE_INFORMATION consists of 13 DWORDs including three FILETIMEs.
    let mut info = [0u32; 13];
    // SAFETY: valid file handle and a full writable information record.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return None;
    }
    let id = (u64::from(info[11]) << 32) | u64::from(info[12]);
    (id != 0 && info[7] != 0 && meta.creation_time() != 0)
        .then(|| format!("{:x}:{id:x}:{:x}", info[7], meta.creation_time()))
}

#[cfg(windows)]
fn query(root: &Path, meta: &Metadata) -> Volume {
    use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            path: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let identity = file_key(root, meta, meta).map_or_else(
        || format!("weak:{:x}", meta.creation_time()),
        |key| format!("win:{key}"),
    );
    let path: Vec<u16> = root.as_os_str().encode_wide().chain([0]).collect();
    let (mut available, mut total) = (0, 0);
    // SAFETY: NUL-terminated wide string and valid 64-bit outputs.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut available,
            &mut total,
            std::ptr::null_mut(),
        )
    } != 0;
    Volume {
        identity,
        capacity: ok.then_some(total),
        available: ok.then_some(available),
    }
}
