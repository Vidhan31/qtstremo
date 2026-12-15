//! Synchronous RAR archive operations
//!
//! This module provides safe wrappers around the raw FFI bindings.

use std::ffi::CString;
use std::path::Path;
use std::ptr;

use crate::error::{RarError, Result};

use crate::ffi;

// Callback function for UnRAR
#[expect(
    clippy::as_conversions,
    reason = "UnRAR C callback ABI passes pointers as integer parameters"
)]
extern "C" fn rar_callback(msg: u32, user_data: isize, p1: isize, p2: isize) -> i32 {
    if msg == ffi::UCM_PROCESSDATA {
        // UnRAR passes no data pointer for a zero-length chunk; a null
        // user_data means no callback is registered for this handle.
        if user_data == 0 || p1 == 0 {
            return 1; // Continue; nothing to deliver
        }
        // SAFETY: user_data was passed via RARSetCallback and points to a valid `&mut dyn FnMut(&[u8]) -> bool`.
        let callback = unsafe { &mut *(user_data as *mut &mut dyn FnMut(&[u8]) -> bool) };
        let size = usize::try_from(p2).unwrap_or(0);
        if size > 0 {
            // SAFETY: UnRAR provides a pointer to a readable buffer of `size` bytes when msg == UCM_PROCESSDATA.
            let data = unsafe { std::slice::from_raw_parts(p1 as *const u8, size) };
            // Stop a panicking consumer at the FFI boundary instead of
            // unwinding into C++: abort the operation with the same -1
            // sentinel a `false` return uses.
            let accepted =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(data)));
            match accepted {
                Ok(true) => {}
                Ok(false) | Err(_) => return -1,
            }
        }
    }
    1 // Continue
}

/// Mode for opening a RAR archive
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenMode {
    /// Open for listing entries only
    List,
    /// Open for extraction
    Extract,
    /// Open for listing including split volumes
    ListIncludingSplit,
}

impl OpenMode {
    fn to_raw(self) -> u32 {
        match self {
            OpenMode::List => ffi::RAR_OM_LIST,
            OpenMode::Extract => ffi::RAR_OM_EXTRACT,
            OpenMode::ListIncludingSplit => ffi::RAR_OM_LIST_INCSPLIT,
        }
    }
}

/// Information about an entry in a RAR archive
#[derive(Debug, Clone)]
pub struct RarEntry {
    /// File name (path inside archive)
    pub name: String,
    /// Uncompressed size in bytes
    pub size: u64,
    /// Compressed size in bytes
    pub compressed_size: u64,
    /// Whether this entry is a directory
    pub is_directory: bool,
    /// Whether this entry is encrypted
    pub is_encrypted: bool,
    /// CRC32 checksum
    pub crc: u32,
    /// File attributes
    pub attributes: u32,
    /// Modification time (Unix timestamp)
    pub mtime: u64,
}

/// Maximum total unpacked size `extract_all` will write to disk.
pub const MAX_EXTRACT_TOTAL_BYTES: u64 = 1 << 30;

/// Reject entry names that could escape the extraction destination:
/// absolute paths (either separator), drive prefixes, and `..` components.
/// Entry name from a header: prefer the narrow field, but decode the wide
/// field when the narrow one is empty. The narrow conversion can fail
/// wholesale in C/POSIX locales, leaving `FileName` empty while
/// `FileNameW` holds the correct name.
fn header_file_name(header: &ffi::RARHeaderDataEx_Wrapper) -> String {
    // Bounded narrow read: scan only within the fixed-size FileName
    // array for the terminator instead of trusting a null byte exists.
    // SAFETY: FileName is a fixed-size array inside the header struct
    // that RARReadHeaderEx filled; size_of_val is its real length.
    let narrow_bytes = unsafe {
        std::slice::from_raw_parts(
            header.FileName.as_ptr().cast::<u8>(),
            std::mem::size_of_val(&header.FileName),
        )
    };
    let narrow_len = narrow_bytes
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(narrow_bytes.len());
    let narrow = String::from_utf8_lossy(&narrow_bytes[..narrow_len]);
    if !narrow.is_empty() {
        return narrow.into_owned();
    }
    #[cfg(windows)]
    {
        // wchar_t is 16-bit on Windows: halves of a surrogate pair are
        // not scalar values, so decode the unit stream properly.
        let units: Vec<u16> = header
            .FileNameW
            .iter()
            .take_while(|&&w| autocxx::wchar_t::from(w) != 0)
            .map(|&w| autocxx::wchar_t::from(w))
            .collect();
        return char::decode_utf16(units.into_iter())
            .map(|result| result.unwrap_or('\u{FFFD}'))
            .collect();
    }
    #[cfg(not(windows))]
    {
        header
            .FileNameW
            .iter()
            .take_while(|&&w| autocxx::wchar_t::from(w) != 0)
            .map(|&w| {
                u32::try_from(i64::from(autocxx::wchar_t::from(w)))
                    .ok()
                    .and_then(char::from_u32)
                    .unwrap_or('\u{FFFD}')
            })
            .collect()
    }
}

fn validate_entry_name(name: &str) -> Result<()> {
    let bytes = name.as_bytes();
    let drive_prefixed = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    let absolute = name.starts_with(['/', '\\']);
    let traverses = name.split(['/', '\\']).any(|component| component == "..");
    if name.is_empty() || drive_prefixed || absolute || traverses {
        return Err(RarError::UnsafeEntryPath(name.to_owned()));
    }
    Ok(())
}

/// A handle to an opened RAR archive (synchronous)
#[derive(Debug)]
pub struct RarArchive {
    handle: *mut std::ffi::c_void,
    path: std::path::PathBuf,
    mode: OpenMode,
    password: Option<String>,
}

// RAR operations are NOT thread-safe, but we can move between threads
// SAFETY: RarArchive owns the unique native handle and has no shared mutable state across threads.
unsafe impl Send for RarArchive {}

/// Clears the `UnRAR` callback registered by
/// [`RarArchive::stream_entry`] when the stack frame holding the
/// callback trait object goes away, including on early returns.
struct CallbackGuard(*mut std::ffi::c_void);

impl Drop for CallbackGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: handle outlives this guard (declared after
            // `self`, dropped before it while still valid).
            unsafe {
                ffi::RARSetCallback_Wrapper(
                    self.0.cast::<autocxx::c_void>(),
                    ptr::null_mut(),
                    autocxx::c_longlong(0),
                );
            }
        }
    }
}

impl RarArchive {
    /// Open a RAR archive.
    ///
    /// # Errors
    ///
    /// Returns [`RarError`] if the path is invalid or `UnRAR` fails to open the archive.
    pub fn open(path: impl AsRef<Path>, mode: OpenMode) -> Result<Self> {
        // Accept non-UTF-8 paths: pass the OS-encoded bytes to UnRAR.
        let path_buf = path.as_ref().to_path_buf();
        let c_path = CString::new(path_buf.as_os_str().as_encoded_bytes())
            .map_err(|_| RarError::InvalidPath)?;

        // Create open archive data structure
        // SAFETY: RAROpenArchiveDataEx_Wrapper is a plain C struct that is valid when zero-initialized.
        let mut open_data = unsafe { std::mem::zeroed::<ffi::RAROpenArchiveDataEx_Wrapper>() };

        // Set archive name
        open_data.ArcName = c_path.as_ptr().cast_mut();
        open_data.OpenMode = mode.to_raw();

        // Allocate comment buffer
        let mut comment_buf = vec![0u8; 65536];
        open_data.CmtBuf = comment_buf.as_mut_ptr().cast();
        open_data.CmtBufSize = u32::try_from(comment_buf.len()).unwrap_or(u32::MAX);

        // SAFETY: open_data has valid pointers to c_path and comment_buf alive across this call.
        let handle = unsafe { ffi::RAROpenArchiveEx_Wrapper(&raw mut open_data) };

        if handle.is_null() || open_data.OpenResult != 0 {
            return Err(RarError::from_code(
                i32::try_from(open_data.OpenResult).unwrap_or(ffi::RAR_UNKNOWN),
            ));
        }

        Ok(Self {
            handle: handle.cast(),
            path: path_buf,
            mode,
            password: None,
        })
    }

    /// Re-open this archive from its path (same mode/password), positioned
    /// at the first entry. Listing consumes the native handle to EOF, so
    /// operations that follow a list need a fresh handle.
    pub(crate) fn reopen(&self) -> Result<Self> {
        let mut archive = Self::open(&self.path, self.mode)?;
        if let Some(password) = &self.password {
            archive.set_password(password)?;
        }
        Ok(archive)
    }

    /// Set password for encrypted archives.
    ///
    /// # Errors
    ///
    /// Returns [`RarError::InvalidPath`] if `password` contains interior NUL bytes.
    pub fn set_password(&mut self, password: &str) -> Result<()> {
        // Validate first: on failure the previously set password must
        // survive (reopen() replays self.password).
        let c_password = CString::new(password).map_err(|_| RarError::InvalidPath)?;
        self.password = Some(password.to_owned());
        // SAFETY: self.handle is a valid UnRAR handle and c_password is a valid null-terminated C string.
        unsafe {
            ffi::RARSetPassword(self.handle.cast(), c_password.as_ptr().cast_mut());
        }
        Ok(())
    }

    /// List all entries in the archive.
    ///
    /// # Errors
    ///
    /// Returns [`RarError`] if reading archive headers or skipping entries fails.
    pub fn list_entries(&mut self) -> Result<Vec<RarEntry>> {
        let mut entries = Vec::new();

        loop {
            // SAFETY: RARHeaderDataEx_Wrapper is a C struct valid when zeroed.
            let mut header = unsafe { std::mem::zeroed::<ffi::RARHeaderDataEx_Wrapper>() };

            // SAFETY: self.handle is valid and header is writable.
            let result =
                unsafe { ffi::RARReadHeaderEx_Wrapper(self.handle.cast(), &raw mut header) };

            if result == autocxx::c_int(ffi::RAR_END_ARCHIVE) {
                break;
            }

            if result != autocxx::c_int(ffi::RAR_SUCCESS) {
                return Err(RarError::from_code(result.into()));
            }

            let name = header_file_name(&header);

            let entry = RarEntry {
                name,
                size: (u64::from(header.UnpSizeHigh) << 32) | u64::from(header.UnpSize),
                compressed_size: (u64::from(header.PackSizeHigh) << 32)
                    | u64::from(header.PackSize),
                is_directory: (header.Flags & 0x20) != 0, // RHDF_DIRECTORY (0x10 is RHDF_SOLID)
                is_encrypted: (header.Flags & 0x04) != 0, // RHDF_ENCRYPTED
                crc: header.FileCRC,
                attributes: header.FileAttr,
                mtime: u64::from(header.MtimeLow) | (u64::from(header.MtimeHigh) << 32),
            };

            entries.push(entry);

            // Skip to next entry
            // SAFETY: self.handle is a valid UnRAR handle.
            let skip_result = unsafe {
                ffi::RARProcessFile(
                    self.handle.cast(),
                    autocxx::c_int(ffi::RAR_SKIP),
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            };
            if skip_result != autocxx::c_int(ffi::RAR_SUCCESS)
                && skip_result != autocxx::c_int(ffi::RAR_END_ARCHIVE)
            {
                return Err(RarError::from_code(skip_result.into()));
            }
        }

        Ok(entries)
    }

    /// Extract all files to a destination directory.
    ///
    /// Entry names are validated before anything is written: absolute
    /// paths, drive prefixes, and `..` components are refused, as is a
    /// total unpacked size over [`MAX_EXTRACT_TOTAL_BYTES`]. Extraction
    /// runs on a freshly re-opened handle, so this also works immediately
    /// after [`list_entries`](Self::list_entries) consumed this handle.
    ///
    /// # Errors
    ///
    /// Returns [`RarError`] if `dest` is invalid, an entry is unsafe or
    /// oversized, or extraction fails.
    pub fn extract_all(&mut self, dest: impl AsRef<Path>) -> Result<()> {
        std::fs::create_dir_all(dest.as_ref())?;
        let c_dest = CString::new(dest.as_ref().as_os_str().as_encoded_bytes())
            .map_err(|_| RarError::InvalidPath)?;

        // Reopen before listing for the safety checks: a prior
        // `list_entries()` consumed this handle to EOF, so listing it
        // here would return no entries and silently skip the size/path
        // validation below while extraction (on a fresh handle) wrote
        // the whole archive.
        let mut checked = self.reopen()?;
        let entries = checked.list_entries()?;
        let mut total_unpacked: u64 = 0;
        for entry in &entries {
            if entry.is_directory {
                continue;
            }
            validate_entry_name(&entry.name)?;
            total_unpacked = total_unpacked
                .checked_add(entry.size)
                .ok_or(RarError::ArchiveTooLarge(u64::MAX))?;
            if total_unpacked > MAX_EXTRACT_TOTAL_BYTES {
                return Err(RarError::ArchiveTooLarge(total_unpacked));
            }
        }

        let mut fresh = self.reopen()?;
        fresh.extract_loop(&c_dest)
    }

    fn extract_loop(&mut self, c_dest: &std::ffi::CStr) -> Result<()> {
        loop {
            // SAFETY: RARHeaderDataEx_Wrapper is a C struct valid when zeroed.
            let mut header = unsafe { std::mem::zeroed::<ffi::RARHeaderDataEx_Wrapper>() };

            // SAFETY: self.handle is valid and header is writable.
            let result =
                unsafe { ffi::RARReadHeaderEx_Wrapper(self.handle.cast(), &raw mut header) };

            if result == autocxx::c_int(ffi::RAR_END_ARCHIVE) {
                break;
            }

            if result != autocxx::c_int(ffi::RAR_SUCCESS) {
                return Err(RarError::from_code(result.into()));
            }

            // SAFETY: self.handle is valid and c_dest is a valid null-terminated C string.
            let extract_result = unsafe {
                ffi::RARProcessFile(
                    self.handle.cast(),
                    autocxx::c_int(ffi::RAR_EXTRACT),
                    c_dest.as_ptr().cast_mut(),
                    ptr::null_mut(),
                )
            };

            if extract_result != autocxx::c_int(ffi::RAR_SUCCESS) {
                // No destination cleanup here: UnRAR's File ownership
                // already deletes a newly created broken file on exactly
                // this failure path (~File -> Delete when NewFile), and
                // removing by header name from Rust could delete a
                // pre-existing destination file when extraction failed
                // before ever creating/opening the entry.
                return Err(RarError::from_code(extract_result.into()));
            }
        }

        Ok(())
    }

    /// Get the path to the archive
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Stream an entry's data via callback.
    ///
    /// # Errors
    ///
    /// Returns [`RarError`] if the entry is not found or reading/processing fails.
    #[expect(
        clippy::as_conversions,
        reason = "UnRAR C callback API requires pointer-to-integer user_data and function pointer cast"
    )]
    pub fn stream_entry<F>(&mut self, entry_name: &str, mut callback: F) -> Result<()>
    where
        F: FnMut(&[u8]) -> bool,
    {
        // Track consumer cancellation ourselves: when the callback
        // returns false, UnRAR translates the callback's -1 sentinel
        // into its generic code 21 (ERAR_UNKNOWN), so the caller-visible
        // classification must come from this flag, not the native code.
        let mut cancelled = false;
        let mut tracking_callback = |data: &[u8]| {
            let accepted = callback(data);
            if !accepted {
                cancelled = true;
            }
            accepted
        };
        // Trait object to pass safe pointer
        let mut trait_obj: &mut dyn FnMut(&[u8]) -> bool = &mut tracking_callback;
        let user_data = &raw mut trait_obj as isize;

        // SAFETY: self.handle is valid, rar_callback matches signature, and user_data lives for the loop duration.
        unsafe {
            ffi::RARSetCallback_Wrapper(
                self.handle.cast(),
                rar_callback as *const () as *mut autocxx::c_void,
                autocxx::c_longlong(user_data as i64),
            );
        }
        let _callback_guard = CallbackGuard(self.handle.cast());

        loop {
            // SAFETY: RARHeaderDataEx_Wrapper is valid when zeroed.
            let mut header = unsafe { std::mem::zeroed::<ffi::RARHeaderDataEx_Wrapper>() };
            // SAFETY: self.handle is valid and header is writable.
            let result =
                unsafe { ffi::RARReadHeaderEx_Wrapper(self.handle.cast(), &raw mut header) };

            if result == autocxx::c_int(ffi::RAR_END_ARCHIVE) {
                break;
            }

            if result != autocxx::c_int(ffi::RAR_SUCCESS) {
                return Err(RarError::from_code(result.into()));
            }

            if header_file_name(&header) == entry_name {
                // Found the entry, process it with RAR_TEST to trigger callbacks without extracting to file
                // Note: RAR_TEST + Callback receiving UCM_PROCESSDATA acts as extraction to memory
                // SAFETY: self.handle is valid.
                let process_result = unsafe {
                    ffi::RARProcessFile(
                        self.handle.cast(),
                        autocxx::c_int(ffi::RAR_TEST),
                        ptr::null_mut(),
                        ptr::null_mut(),
                    )
                };

                if process_result != autocxx::c_int(ffi::RAR_SUCCESS) {
                    if cancelled {
                        return Err(RarError::AbortedByConsumer);
                    }
                    return Err(RarError::from_code(process_result.into()));
                }

                if cancelled {
                    return Err(RarError::AbortedByConsumer);
                }

                // We are done with this specific entry
                return Ok(());
            }

            // Skip other entries
            // SAFETY: self.handle is valid.
            let skip_result = unsafe {
                ffi::RARProcessFile(
                    self.handle.cast(),
                    autocxx::c_int(ffi::RAR_SKIP),
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            };
            if skip_result != autocxx::c_int(ffi::RAR_SUCCESS) {
                return Err(RarError::from_code(skip_result.into()));
            }
        }

        Err(RarError::EntryNotFound)
    }
}

impl Drop for RarArchive {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: self.handle is non-null and closed exactly once on drop.
            unsafe {
                ffi::RARCloseArchive(self.handle.cast());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AsyncRarArchive;

    fn crc32(data: &[u8]) -> u32 {
        let mut table = [0_u32; 256];
        for (index, entry) in table.iter_mut().enumerate() {
            let mut crc = u32::try_from(index).expect("byte index fits");
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    0xEDB8_8320 ^ (crc >> 1)
                } else {
                    crc >> 1
                };
            }
            *entry = crc;
        }
        let mut crc = 0xFFFF_FFFF_u32;
        for byte in data {
            let index = usize::try_from((crc ^ u32::from(*byte)) & 0xFF).unwrap_or_default();
            crc = table[index] ^ (crc >> 8);
        }
        crc ^ 0xFFFF_FFFF
    }

    fn varint(mut value: u64, out: &mut Vec<u8>) {
        loop {
            let mut byte = u8::try_from(value & 0x7F).expect("7-bit chunk fits in u8");
            value >>= 7;
            if value != 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if value == 0 {
                break;
            }
        }
    }

    fn rar_header(
        header_type: u64,
        flags: u64,
        data_size: Option<u64>,
        specific: &[u8],
    ) -> Vec<u8> {
        let mut generic = Vec::new();
        varint(header_type, &mut generic);
        varint(flags, &mut generic);
        if flags & 0x0002 != 0 {
            varint(data_size.expect("data flag needs size"), &mut generic);
        }
        generic.extend_from_slice(specific);

        let mut size_bytes = Vec::new();
        varint(
            u64::try_from(generic.len()).expect("header len"),
            &mut size_bytes,
        );
        let mut crc_input = size_bytes.clone();
        crc_input.extend_from_slice(&generic);
        let mut out = crc32(&crc_input).to_le_bytes().to_vec();
        out.extend(size_bytes);
        out.extend(generic);
        out
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "Test fixture builder mirrors the entry kinds it lays out"
    )]
    fn file_entry(
        name: &str,
        data: &[u8],
        is_dir: bool,
        declared_size: Option<u64>,
        crc_override: Option<u32>,
    ) -> Vec<u8> {
        let mut specific = Vec::new();
        // file_flags: bit0 directory, bit2 CRC present (files only).
        varint(if is_dir { 0x01 } else { 0x04 }, &mut specific);
        varint(
            declared_size.unwrap_or(u64::try_from(data.len()).expect("len")),
            &mut specific,
        );
        // Unix mode in attributes (host_os=1): regular file 0100644 / dir 0040755.
        varint(if is_dir { 0o40755 } else { 0o100_644 }, &mut specific);
        if !is_dir {
            specific.extend_from_slice(&crc_override.unwrap_or_else(|| crc32(data)).to_le_bytes());
        }
        varint(0, &mut specific); // compression_info: store method
        varint(1, &mut specific); // host_os: Unix
        varint(u64::try_from(name.len()).expect("name len"), &mut specific);
        specific.extend_from_slice(name.as_bytes());

        let flags = if is_dir { 0 } else { 0x0002 };
        let data_size = if is_dir {
            None
        } else {
            Some(u64::try_from(data.len()).expect("data len"))
        };
        let mut out = rar_header(2, flags, data_size, &specific);
        if !is_dir {
            out.extend_from_slice(data);
        }
        out
    }

    fn make_rar(entries: Vec<Vec<u8>>) -> Vec<u8> {
        let mut out = vec![0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x01, 0x00];
        out.extend(rar_header(1, 0, None, &[0])); // main header, archive_flags = 0
        for entry in entries {
            out.extend(entry);
        }
        out.extend(rar_header(5, 0, None, &[0])); // end header, end_flags = 0
        out
    }

    fn write_archive(dir: &std::path::Path, bytes: &[u8]) -> std::path::PathBuf {
        let path = dir.join("fixture.rar");
        std::fs::write(&path, bytes).expect("write fixture");
        path
    }

    #[test]
    fn list_then_extract_all_on_same_handle_roundtrips() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive_path = write_archive(
            dir.path(),
            &make_rar(vec![
                file_entry("hello.txt", b"hello rar", false, None, None),
                file_entry("sub/nested.txt", b"nested!", false, None, None),
            ]),
        );

        let mut archive = RarArchive::open(&archive_path, OpenMode::Extract).expect("open");
        let entries = archive.list_entries().expect("list");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "hello.txt");
        assert_eq!(entries[0].size, 9);

        // Regression: listing consumed the handle; extraction must still work.
        let dest = dir.path().join("out");
        archive.extract_all(&dest).expect("extract after list");
        assert_eq!(
            std::fs::read(dest.join("hello.txt")).expect("hello extracted"),
            b"hello rar"
        );
        assert_eq!(
            std::fs::read(dest.join("sub/nested.txt")).expect("nested extracted"),
            b"nested!"
        );
    }

    #[test]
    fn traversal_entry_is_refused_before_any_extraction() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive_path = write_archive(
            dir.path(),
            &make_rar(vec![
                file_entry("good.txt", b"good", false, None, None),
                file_entry("../evil.txt", b"evil", false, None, None),
            ]),
        );

        let mut archive = RarArchive::open(&archive_path, OpenMode::Extract).expect("open");
        let dest = dir.path().join("out");
        let error = archive
            .extract_all(&dest)
            .expect_err("traversal must be refused");
        assert!(
            matches!(error, RarError::UnsafeEntryPath(_)),
            "expected UnsafeEntryPath, got {error:?}"
        );
        assert!(
            !dest.join("good.txt").exists(),
            "validation happens before any extraction"
        );
        assert!(
            !dir.path().join("evil.txt").exists(),
            "nothing may be written outside the destination"
        );
    }

    #[test]
    fn oversized_total_unpacked_is_refused() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive_path = write_archive(
            dir.path(),
            &make_rar(vec![file_entry(
                "huge.bin",
                b"x",
                false,
                Some(MAX_EXTRACT_TOTAL_BYTES + 1),
                None,
            )]),
        );

        let mut archive = RarArchive::open(&archive_path, OpenMode::Extract).expect("open");
        let error = archive
            .extract_all(dir.path().join("out"))
            .expect_err("oversized archive must be refused");
        assert!(
            matches!(error, RarError::ArchiveTooLarge(_)),
            "expected ArchiveTooLarge, got {error:?}"
        );
    }

    #[test]
    fn failed_password_validation_preserves_previous_password() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive_path = write_archive(
            dir.path(),
            &make_rar(vec![file_entry(
                "hello.txt",
                b"hello rar",
                false,
                None,
                None,
            )]),
        );
        let mut archive = RarArchive::open(&archive_path, OpenMode::Extract).expect("open");
        archive
            .set_password("good")
            .expect("valid password applies");
        assert_eq!(archive.password.as_deref(), Some("good"));

        archive
            .set_password("bad\0pw")
            .expect_err("interior NUL must be rejected");
        assert_eq!(
            archive.password.as_deref(),
            Some("good"),
            "rejected password must not replace the previous one (reopen replays it)"
        );

        archive
            .set_password("better")
            .expect("valid replacement applies");
        assert_eq!(archive.password.as_deref(), Some("better"));
    }

    #[test]
    fn failed_entry_extraction_removes_partial_output() {
        let dir = tempfile::tempdir().expect("temp dir");
        let wrong_crc = crc32(b"corrupt data") ^ 0xFFFF_FFFF;
        let archive_path = write_archive(
            dir.path(),
            &make_rar(vec![
                file_entry("good.txt", b"good", false, None, None),
                file_entry("bad.txt", b"corrupt data", false, None, Some(wrong_crc)),
            ]),
        );

        let mut archive = RarArchive::open(&archive_path, OpenMode::Extract).expect("open");
        let dest = dir.path().join("out");
        archive
            .extract_all(&dest)
            .expect_err("CRC-corrupt entry must fail extraction");
        assert!(
            !dest.join("bad.txt").exists(),
            "partial output of the failed entry must be removed"
        );
        assert_eq!(
            std::fs::read(dest.join("good.txt")).expect("good entry extracted"),
            b"good"
        );
    }

    #[test]
    fn list_then_oversized_archive_is_refused_and_nothing_extracted() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive_path = write_archive(
            dir.path(),
            &make_rar(vec![file_entry(
                "huge.bin",
                b"x",
                false,
                Some(MAX_EXTRACT_TOTAL_BYTES + 1),
                None,
            )]),
        );

        let mut archive = RarArchive::open(&archive_path, OpenMode::Extract).expect("open");
        // Listing first consumes the original handle; the size check in
        // `extract_all` must still see the entry (regression: it listed
        // the exhausted handle, saw nothing, and extracted everything).
        let entries = archive.list_entries().expect("list");
        assert_eq!(entries.len(), 1);

        let dest = dir.path().join("out");
        let error = archive
            .extract_all(&dest)
            .expect_err("oversized archive must be refused after a prior list");
        assert!(
            matches!(error, RarError::ArchiveTooLarge(_)),
            "expected ArchiveTooLarge, got {error:?}"
        );
        assert!(!dest.join("huge.bin").exists(), "nothing may be extracted");
    }

    #[test]
    fn stream_entry_callback_false_is_aborted_by_consumer() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive_path = write_archive(
            dir.path(),
            &make_rar(vec![file_entry(
                "hello.txt",
                b"hello rar",
                false,
                None,
                None,
            )]),
        );

        let mut archive = RarArchive::open(&archive_path, OpenMode::Extract).expect("open");
        let error = archive
            .stream_entry("hello.txt", |_data| false)
            .expect_err("consumer cancellation must fail the stream");
        assert!(
            matches!(error, RarError::AbortedByConsumer),
            "expected AbortedByConsumer (not Unknown(21)), got {error:?}"
        );
    }

    #[tokio::test]
    async fn async_list_then_stream_entry_yields_content() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive_path = write_archive(
            dir.path(),
            &make_rar(vec![file_entry(
                "hello.txt",
                b"hello rar",
                false,
                None,
                None,
            )]),
        );

        let mut archive = AsyncRarArchive::open(&archive_path)
            .await
            .expect("async open");
        let entries = archive.list_entries().await.expect("async list");
        assert_eq!(entries.len(), 1);

        let mut receiver = archive
            .stream_entry("hello.txt".to_owned())
            .await
            .expect("stream entry");
        let mut collected = Vec::new();
        while let Some(chunk) =
            tokio::time::timeout(std::time::Duration::from_secs(5), receiver.recv())
                .await
                .expect("stream must finish")
        {
            collected.extend_from_slice(&chunk.expect("no error chunks on valid archive"));
        }
        assert_eq!(collected, b"hello rar");
    }

    #[tokio::test]
    async fn async_stream_entry_corrupt_data_yields_error_not_eof() {
        let dir = tempfile::tempdir().expect("temp dir");
        let wrong_crc = crc32(b"hello rar") ^ 0xFFFF_FFFF;
        let archive_path = write_archive(
            dir.path(),
            &make_rar(vec![file_entry(
                "hello.txt",
                b"hello rar",
                false,
                None,
                Some(wrong_crc),
            )]),
        );

        let mut archive = AsyncRarArchive::open(&archive_path)
            .await
            .expect("async open");
        let mut receiver = archive
            .stream_entry("hello.txt".to_owned())
            .await
            .expect("stream entry");
        let mut saw_error = false;
        while let Some(item) =
            tokio::time::timeout(std::time::Duration::from_secs(5), receiver.recv())
                .await
                .expect("stream must finish")
        {
            if item.is_err() {
                saw_error = true;
            }
        }
        assert!(
            saw_error,
            "CRC-corrupt entry must surface an Err item, not a clean EOF"
        );
    }
}
