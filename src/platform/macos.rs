use crate::media::PreviewMode;
use anyhow::{Result, ensure};
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    fs::File,
    future::poll_fn,
    os::{fd::AsRawFd, unix::ffi::OsStrExt},
    path::Path,
    sync::{Arc, Mutex},
    task::{Poll, Waker},
};

#[repr(C)]
struct FinderResult {
    text: *mut c_char,
    label: c_int,
}

type ReceiveImage = unsafe extern "C" fn(*mut c_void, *const u8, usize);

#[repr(C)]
struct ImageSize {
    width: u32,
    height: u32,
}

unsafe extern "C" {
    fn opennf_watch_volumes(notify: unsafe extern "C" fn(*const c_char, bool));
    fn opennf_finder_tags(path: *const c_char) -> FinderResult;
    fn opennf_finder_comment(path: *const c_char) -> *mut c_char;
    fn opennf_set_finder_tags(fd: c_int, tags: *const c_char, label: c_int) -> FinderResult;
    fn free(p: *mut c_void);
    fn opennf_image_thumbnail(
        path: *const c_char,
        bytes: *const u8,
        len: usize,
        edge: u32,
        embedded: bool,
        context: *mut c_void,
        receive: ReceiveImage,
    ) -> ImageSize;
    fn opennf_content_type(extension: *const c_char) -> bool;
    fn opennf_quick_look(
        path: *const c_char,
        edge: u32,
        context: *mut c_void,
        receive: ReceiveImage,
    );
    fn opennf_text_thumbnail(
        bytes: *const u8,
        len: usize,
        edge: u32,
        png: bool,
        context: *mut c_void,
        receive: ReceiveImage,
    );
    fn opennf_svg_thumbnail(
        bytes: *const u8,
        len: usize,
        edge: u32,
        context: *mut c_void,
        receive: ReceiveImage,
    );
    fn opennf_thumbnail(
        path: *const c_char,
        pdf: bool,
        edge: u32,
        context: *mut c_void,
        receive: ReceiveImage,
    ) -> usize;
    fn opennf_decode_original(
        path: *const c_char,
        allow_tiff: bool,
        edge: u32,
        max_pixels: u64,
        context: *mut c_void,
        allocate: unsafe extern "C" fn(*mut c_void, u32, u32) -> *mut u8,
    ) -> bool;
    fn opennf_decode_jpeg(
        bytes: *const u8,
        len: usize,
        width: u32,
        height: u32,
        pixels: *mut u8,
        out_width: u32,
        out_height: u32,
    ) -> bool;
    fn opennf_jpeg_thumbnail(
        bytes: *const u8,
        len: usize,
        width: u32,
        height: u32,
        orientation: u32,
        edge: u32,
        embedded: bool,
        context: *mut c_void,
        receive: ReceiveImage,
    );
    fn opennf_encode_rgb(
        pixels: *const u8,
        width: u32,
        height: u32,
        context: *mut c_void,
        receive: ReceiveImage,
    );
    fn opennf_open_with(
        path: *const c_char,
        context: *const c_void,
        complete: unsafe extern "C" fn(*const c_void, bool, *const c_char),
    );
}

impl FinderResult {
    fn into_result(self) -> Result<(String, u8)> {
        ensure!(!self.text.is_null(), "Missing Finder metadata response.");
        // SAFETY: The bridge returns an owned strdup allocation on both
        // success and failure. Release it with the same system allocator.
        let text = unsafe {
            let text = CStr::from_ptr(self.text).to_string_lossy().into_owned();
            free(self.text.cast());
            text
        };
        ensure!(self.label >= 0, "{text}");
        ensure!(self.label <= 7, "Unknown Finder color.");
        Ok((text, self.label as u8))
    }
}

/// Read names and the legacy Finder label index (0 means no label).
pub fn finder_tags(path: &Path) -> Result<(String, u8)> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: the bridge borrows the terminated buffer only for this call.
    unsafe { opennf_finder_tags(path.as_ptr()) }.into_result()
}

pub(crate) fn finder_comment(path: &Path) -> Option<String> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: the bridge only borrows the path for the call. A non-null
    // result is a terminated copy allocated by strdup and owned by us.
    unsafe {
        let value = opennf_finder_comment(path.as_ptr());
        if value.is_null() {
            return None;
        }
        let comment = CStr::from_ptr(value).to_string_lossy().into_owned();
        free(value.cast());
        Some(comment)
    }
}

/// Write the Finder metadata of a verified original, returning what macOS
/// actually saved. The system may synthesize a name for a color-only tag.
pub fn set_finder_tags(file: &File, tags: &str, color: u8) -> Result<(String, u8)> {
    ensure!(color <= 7, "Unknown Finder color.");
    let names: Vec<_> = tags
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    ensure!(
        !names.iter().any(|name| name.contains(char::is_control)),
        "Finder tag names cannot contain control characters."
    );
    let joined = CString::new(names.join(","))?;
    // SAFETY: the descriptor and string remain valid throughout the call.
    let (written, label) =
        unsafe { opennf_set_finder_tags(file.as_raw_fd(), joined.as_ptr(), color.into()) }
            .into_result()?;
    // NSURL may report success for unsupported resource keys.
    ensure!(
        label == color && (names.is_empty() && color != 0 || written == names.join(", ")),
        "Finder saved different metadata than requested. Check the original and refresh the catalog."
    );
    Ok((written, label))
}

unsafe extern "C" fn receive(ctx: *mut c_void, bytes: *const u8, len: usize) {
    // SAFETY: called synchronously at most once, with bytes owned by
    // NSData for the duration of this callback and a live Vec below.
    unsafe {
        (*ctx.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(bytes, len));
    }
}

pub(crate) fn jpeg_thumbnail(
    bytes: &[u8],
    (width, height): (u32, u32),
    orientation: u8,
    edge: u32,
    embedded: bool,
) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    // SAFETY: ImageIO borrows the compressed bytes only during this call.
    unsafe {
        opennf_jpeg_thumbnail(
            bytes.as_ptr(),
            bytes.len(),
            width,
            height,
            orientation.into(),
            edge,
            embedded,
            (&raw mut data).cast(),
            receive,
        )
    };
    (!data.is_empty()).then_some(data)
}

pub(crate) fn decode_original(
    path: &Path,
    allow_tiff: bool,
    edge: u32,
    max_pixels: u64,
) -> Option<image::RgbaImage> {
    unsafe extern "C" fn allocate(ctx: *mut c_void, w: u32, h: u32) -> *mut u8 {
        // SAFETY: the caller passes a live, exclusive Option for this call.
        let output = unsafe { &mut *ctx.cast::<Option<image::RgbaImage>>() };
        output.insert(image::RgbaImage::new(w, h)).as_mut_ptr()
    }
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut output = None;
    // SAFETY: ImageIO checks the dimensions before calling allocate once,
    // then draws w * h BGRA pixels directly into the buffer before returning.
    let ok = unsafe {
        opennf_decode_original(
            path.as_ptr(),
            allow_tiff,
            edge,
            max_pixels,
            (&raw mut output).cast(),
            allocate,
        )
    };
    output.filter(|_| ok)
}

pub(crate) fn decode_jpeg(
    bytes: &[u8],
    (width, height): (u32, u32),
    (w, h): (u32, u32),
) -> Option<image::RgbaImage> {
    let mut pixels = image::RgbaImage::new(w, h);
    // SAFETY: Both buffers outlive this synchronous call. The bitmap context
    // writes exactly w * h four-byte pixels into the exclusive output slice.
    let ok = unsafe {
        opennf_decode_jpeg(
            bytes.as_ptr(),
            bytes.len(),
            width,
            height,
            pixels.as_mut_ptr(),
            w,
            h,
        )
    };
    ok.then_some(pixels)
}

pub(crate) fn encode_rgb(image: &image::RgbImage) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    // SAFETY: RgbImage stores at least width * height * 3 contiguous bytes.
    // The bridge releases the data provider before returning.
    unsafe {
        opennf_encode_rgb(
            image.as_ptr(),
            image.width(),
            image.height(),
            (&raw mut data).cast(),
            receive,
        )
    };
    (!data.is_empty()).then_some(data)
}

pub(crate) enum ImageSource<'a> {
    File(&'a Path),
    Bytes(&'a [u8]),
}

pub(crate) fn image_thumbnail(
    source: ImageSource<'_>,
    mode: PreviewMode,
) -> Option<(Vec<u8>, u32, u32)> {
    let path;
    let (file, bytes, len) = match source {
        ImageSource::File(p) => {
            path = CString::new(p.as_os_str().as_bytes()).ok()?;
            (path.as_ptr(), std::ptr::null(), 0)
        }
        ImageSource::Bytes(b) => (std::ptr::null(), b.as_ptr(), b.len()),
    };
    let mut data = Vec::new();
    // SAFETY: ImageIO borrows exactly one input and releases it before return.
    let size = unsafe {
        opennf_image_thumbnail(
            file,
            bytes,
            len,
            mode.edge(),
            mode == PreviewMode::Embedded,
            (&raw mut data).cast(),
            receive,
        )
    };
    (!data.is_empty()).then_some((data, size.width, size.height))
}

pub(crate) fn content_type(extension: &str) -> bool {
    let Ok(extension) = CString::new(extension) else {
        return false;
    };
    // SAFETY: the bridge borrows the terminated UTF-8 string for this call.
    unsafe { opennf_content_type(extension.as_ptr()) }
}

pub(crate) fn quick_look(path: &Path, edge: u32) -> Option<Vec<u8>> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut data = Vec::new();
    // SAFETY: only the waiting worker invokes receive, never the completion
    // block that can outlive the path and output on a timeout.
    unsafe { opennf_quick_look(path.as_ptr(), edge, (&raw mut data).cast(), receive) };
    (!data.is_empty()).then_some(data)
}

pub(crate) fn text_thumbnail(text: &str, edge: u32, png: bool) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    // SAFETY: the input and output buffers are borrowed synchronously.
    unsafe {
        opennf_text_thumbnail(
            text.as_ptr(),
            text.len(),
            edge,
            png,
            (&raw mut data).cast(),
            receive,
        )
    };
    (!data.is_empty()).then_some(data)
}

pub(crate) fn svg_thumbnail(bytes: &[u8], edge: u32) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    // SAFETY: the bridge copies the SVG and only borrows the output during this call.
    unsafe {
        opennf_svg_thumbnail(
            bytes.as_ptr(),
            bytes.len(),
            edge,
            (&raw mut data).cast(),
            receive,
        )
    };
    (!data.is_empty()).then_some(data)
}

/// Render from the original on the scanner's worker, never on the UI thread.
pub(crate) fn thumbnail(path: &Path, pdf: bool, edge: u32) -> Option<(Vec<u8>, usize)> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut data = Vec::new();
    // SAFETY: the bridge does not retain either pointer after it returns,
    // even if AVFoundation times out.
    let pages =
        unsafe { opennf_thumbnail(path.as_ptr(), pdf, edge, (&raw mut data).cast(), receive) };
    (!data.is_empty() || pages != 0).then_some((data, pages))
}

#[derive(Default)]
struct Picker {
    result: Option<Result<bool>>,
    waker: Option<Waker>,
}

/// Present an application picker and await the NSWorkspace launch result.
/// Closing the dialog without choosing an application returns Ok(false).
pub async fn open_with(path: &Path) -> Result<bool> {
    unsafe extern "C" fn complete(ctx: *const c_void, opened: bool, error: *const c_char) {
        // SAFETY: the bridge calls this exactly once, on the main thread or
        // a workspace completion queue. The Arc keeps state alive even if
        // the window and its pending future have already been dropped.
        let picker = unsafe { Arc::from_raw(ctx.cast::<Mutex<Picker>>()) };
        let result = if error.is_null() {
            Ok(opened)
        } else {
            // SAFETY: NSError's UTF-8 buffer is borrowed for the callback.
            let message = unsafe { CStr::from_ptr(error) }.to_string_lossy();
            Err(anyhow::anyhow!("{message}"))
        };
        let waker = {
            let mut state = picker.lock().unwrap_or_else(|e| e.into_inner());
            state.result = Some(result);
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
    ensure!(path.is_absolute(), "Choose a local original.");
    let path = CString::new(path.as_os_str().as_bytes())?;
    let picker = Arc::new(Mutex::new(Picker::default()));
    let context = Arc::into_raw(picker.clone()).cast();
    // SAFETY: the path is copied immediately and complete owns one Arc.
    unsafe { opennf_open_with(path.as_ptr(), context, complete) };
    poll_fn(|cx| {
        let mut state = picker.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(result) = state.result.take() {
            Poll::Ready(result)
        } else {
            state.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    })
    .await
}

type MountEvent = (std::path::PathBuf, bool);
static WATCHERS: Mutex<Vec<std::sync::mpsc::Sender<MountEvent>>> = Mutex::new(Vec::new());

unsafe extern "C" fn volume_change(path: *const c_char, mounted: bool) {
    // SAFETY: NSWorkspace lends a terminated filesystem path to the callback.
    let bytes = unsafe { CStr::from_ptr(path) }.to_bytes();
    let path = Path::new(std::ffi::OsStr::from_bytes(bytes));
    if path.is_absolute() {
        WATCHERS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|tx| tx.send((path.to_owned(), mounted)).is_ok());
    }
}

/// Subscribe to changes in mount state, including an unmount and remount
/// between two availability checks. Device identity still needs verification.
pub fn watch_volumes() -> std::sync::mpsc::Receiver<MountEvent> {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    let (tx, rx) = std::sync::mpsc::channel();
    WATCHERS.lock().unwrap_or_else(|e| e.into_inner()).push(tx);
    // SAFETY: registers a process-lifetime function on the workspace's
    // notification center. No pointer to an individual receiver escapes.
    REGISTER.call_once(|| unsafe { opennf_watch_volumes(volume_change) });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn finder_writes_follow_the_verified_handle_and_preserve_file_contents() {
        let dir = std::env::temp_dir().join(format!("opennf-finder-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let before = dir.join("source");
        let after = dir.join("moved");
        fs::write(&before, "original").unwrap();
        let original = File::open(&before).unwrap();
        fs::rename(&before, &after).unwrap();
        fs::write(&before, "different").unwrap();
        let tags = "Test tag, 雪";
        assert_eq!(
            set_finder_tags(&original, tags, 4).unwrap(),
            (tags.into(), 4)
        );
        assert_eq!(finder_tags(&after).unwrap(), (tags.into(), 4));
        assert_eq!(finder_tags(&before).unwrap(), (String::new(), 0));
        assert!(set_finder_tags(&original, "test", 8).is_err());
        assert!(set_finder_tags(&original, "bad\nname", 0).is_err());
        assert_eq!(finder_tags(&after).unwrap(), (tags.into(), 4));
        assert_eq!(
            set_finder_tags(&original, "", 0).unwrap(),
            (String::new(), 0)
        );
        let color_only = set_finder_tags(&original, "", 2).unwrap();
        assert_eq!(color_only.1, 2);
        assert_eq!(finder_tags(&after).unwrap(), color_only);
        set_finder_tags(&original, "untinted", 0).unwrap();
        assert_eq!(finder_tags(&after).unwrap(), ("untinted".into(), 0));
        assert!(finder_tags(&dir.join("missing")).is_err());
        assert_eq!(fs::read(&after).unwrap(), b"original");
        let folder = File::open(&dir).unwrap();
        set_finder_tags(&folder, "folder", 1).unwrap();
        assert_eq!(finder_tags(&dir).unwrap(), ("folder".into(), 1));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reconnect_events_are_ordered_and_include_the_volume_path() {
        let (tx, rx) = std::sync::mpsc::channel();
        WATCHERS.lock().unwrap().push(tx);
        let volume = c"/Volumes/Media Drive";
        // SAFETY: the test supplies a terminated static filesystem path.
        unsafe {
            volume_change(volume.as_ptr(), false);
            volume_change(volume.as_ptr(), true);
        }
        let flags: Vec<bool> = rx
            .try_iter()
            .filter(|(path, _)| path.as_os_str().as_bytes() == volume.to_bytes())
            .map(|(_, mounted)| mounted)
            .collect();
        assert_eq!(flags, [false, true]);
    }
}
