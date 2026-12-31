// SPDX-License-Identifier: Apache-2.0
//! Clean-room read-only binary dictionary snapshot format (`.ddict`).
//!
//! Layout (all integers little-endian):
//! - Header (56 bytes): magic `DMNDICT1`, version, flags, counts, section offsets, FNV-1a checksum.
//! - Key Index Table (`key_count * 16` bytes): sorted compact pinyin keys for O(log K) exact & prefix search.
//! - Entry Table (`entry_count * 20` bytes): grouped by key, descending frequency, referencing UTF-8 word and space-separated syllables.
//! - Initials Key Table (`init_key_count * 16` bytes): sorted syllable-initial keys (e.g. `nh`, `jzd`, `yxlm`) for O(log I) unified lattice lookup.
//! - Initials Postings Table (`init_posting_count * 4` bytes): indices into Entry Table, sorted by descending frequency.
//! - String Pool: deduplicated UTF-8 byte blob validated once on parse for zero-copy `&'a str` access.

use crate::lexicon::Lexicon;
use crate::scheme::split_syllables;
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::fmt;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetFileSizeEx, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_READ,
    MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READONLY,
};

/// Binary magic header for Daimon `.ddict` snapshots.
pub const DICT_MAGIC: &[u8; 8] = b"DMNDICT1";
/// Binary format version supported by this build.
pub const DICT_VERSION: u32 = 1;

const HEADER_SIZE: usize = 56;
const KEY_RECORD_SIZE: usize = 16;
const ENTRY_RECORD_SIZE: usize = 20;
const INIT_KEY_RECORD_SIZE: usize = 16;
const INIT_POSTING_SIZE: usize = 4;

static ATOMIC_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Errors returned when parsing, compiling, or reading/writing `.ddict` snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DictFormatError {
    InvalidMagic,
    UnsupportedVersion(u32),
    Truncated,
    ChecksumMismatch { expected: u32, actual: u32 },
    InvalidTableBounds,
    InvalidUtf8,
    Io(String),
}

impl fmt::Display for DictFormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic => write!(f, "invalid .ddict magic header"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported .ddict version: {v}"),
            Self::Truncated => write!(f, "truncated .ddict binary payload"),
            Self::ChecksumMismatch { expected, actual } => {
                write!(
                    f,
                    ".ddict checksum mismatch (expected 0x{expected:08x}, actual 0x{actual:08x})"
                )
            }
            Self::InvalidTableBounds => write!(f, "invalid .ddict section offsets or bounds"),
            Self::InvalidUtf8 => write!(f, "invalid UTF-8 in .ddict string pool"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
        }
    }
}

impl std::error::Error for DictFormatError {}

/// Zero-copy dictionary entry borrowed from a `.ddict` byte buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DictEntry<'a> {
    pub word: &'a str,
    pub syllables: &'a str,
    pub freq: i32,
}

#[derive(Debug, Clone, Copy)]
struct ValidatedLayout {
    key_count: usize,
    entry_count: usize,
    init_key_count: usize,
    init_posting_count: usize,
    keys_offset: usize,
    keys_end: usize,
    entries_offset: usize,
    entries_end: usize,
    init_keys_offset: usize,
    init_keys_end: usize,
    init_postings_offset: usize,
    init_postings_end: usize,
    string_pool_offset: usize,
    total_len: usize,
}

impl ValidatedLayout {
    fn parse(bytes: &[u8]) -> Result<Self, DictFormatError> {
        if bytes.len() < HEADER_SIZE {
            return Err(DictFormatError::Truncated);
        }
        if &bytes[0..8] != DICT_MAGIC {
            return Err(DictFormatError::InvalidMagic);
        }
        let version = read_u32(bytes, 8);
        if version != DICT_VERSION {
            return Err(DictFormatError::UnsupportedVersion(version));
        }

        let key_count = read_u32(bytes, 16) as usize;
        let entry_count = read_u32(bytes, 20) as usize;
        let init_key_count = read_u32(bytes, 24) as usize;
        let init_posting_count = read_u32(bytes, 28) as usize;

        let keys_offset = read_u32(bytes, 32) as usize;
        let entries_offset = read_u32(bytes, 36) as usize;
        let init_keys_offset = read_u32(bytes, 40) as usize;
        let init_postings_offset = read_u32(bytes, 44) as usize;
        let string_pool_offset = read_u32(bytes, 48) as usize;
        let expected_checksum = read_u32(bytes, 52);

        let actual_checksum = fnv1a_32(&bytes[HEADER_SIZE..]);
        if actual_checksum != expected_checksum {
            return Err(DictFormatError::ChecksumMismatch {
                expected: expected_checksum,
                actual: actual_checksum,
            });
        }

        let keys_len = key_count
            .checked_mul(KEY_RECORD_SIZE)
            .ok_or(DictFormatError::InvalidTableBounds)?;
        let entries_len = entry_count
            .checked_mul(ENTRY_RECORD_SIZE)
            .ok_or(DictFormatError::InvalidTableBounds)?;
        let init_keys_len = init_key_count
            .checked_mul(INIT_KEY_RECORD_SIZE)
            .ok_or(DictFormatError::InvalidTableBounds)?;
        let init_postings_len = init_posting_count
            .checked_mul(INIT_POSTING_SIZE)
            .ok_or(DictFormatError::InvalidTableBounds)?;

        let keys_end = keys_offset
            .checked_add(keys_len)
            .ok_or(DictFormatError::InvalidTableBounds)?;
        let entries_end = entries_offset
            .checked_add(entries_len)
            .ok_or(DictFormatError::InvalidTableBounds)?;
        let init_keys_end = init_keys_offset
            .checked_add(init_keys_len)
            .ok_or(DictFormatError::InvalidTableBounds)?;
        let init_postings_end = init_postings_offset
            .checked_add(init_postings_len)
            .ok_or(DictFormatError::InvalidTableBounds)?;

        if keys_offset < HEADER_SIZE
            || keys_end > entries_offset
            || entries_end > init_keys_offset
            || init_keys_end > init_postings_offset
            || init_postings_end > string_pool_offset
            || string_pool_offset > bytes.len()
        {
            return Err(DictFormatError::InvalidTableBounds);
        }

        let _ = std::str::from_utf8(&bytes[string_pool_offset..])
            .map_err(|_| DictFormatError::InvalidUtf8)?;

        Ok(Self {
            key_count,
            entry_count,
            init_key_count,
            init_posting_count,
            keys_offset,
            keys_end,
            entries_offset,
            entries_end,
            init_keys_offset,
            init_keys_end,
            init_postings_offset,
            init_postings_end,
            string_pool_offset,
            total_len: bytes.len(),
        })
    }
}

/// Zero-copy read-only view over a `.ddict` byte slice (backed by OS mmap or `Vec<u8>`).
#[derive(Debug, Clone, Copy)]
pub struct DictView<'a> {
    key_count: usize,
    entry_count: usize,
    init_key_count: usize,
    init_posting_count: usize,
    keys_bytes: &'a [u8],
    entries_bytes: &'a [u8],
    init_keys_bytes: &'a [u8],
    init_postings_bytes: &'a [u8],
    string_pool: &'a str,
}

impl<'a> DictView<'a> {
    /// Parses and validates a `.ddict` byte slice without copying entry strings.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, DictFormatError> {
        let layout = ValidatedLayout::parse(bytes)?;
        Ok(Self::from_validated_parts(bytes, layout))
    }

    /// O(1) view constructor for bytes already validated once at snapshot load time.
    #[inline]
    fn from_validated_parts(bytes: &'a [u8], layout: ValidatedLayout) -> Self {
        // Safety: `layout` verified section bounds and valid UTF-8 for `string_pool_offset..total_len`.
        let string_pool =
            unsafe { std::str::from_utf8_unchecked(&bytes[layout.string_pool_offset..layout.total_len]) };
        Self {
            key_count: layout.key_count,
            entry_count: layout.entry_count,
            init_key_count: layout.init_key_count,
            init_posting_count: layout.init_posting_count,
            keys_bytes: &bytes[layout.keys_offset..layout.keys_end],
            entries_bytes: &bytes[layout.entries_offset..layout.entries_end],
            init_keys_bytes: &bytes[layout.init_keys_offset..layout.init_keys_end],
            init_postings_bytes: &bytes[layout.init_postings_offset..layout.init_postings_end],
            string_pool,
        }
    }

    pub fn key_count(&self) -> usize {
        self.key_count
    }

    pub fn entry_count(&self) -> usize {
        self.entry_count
    }

    pub fn initials_key_count(&self) -> usize {
        self.init_key_count
    }

    /// Returns true if an exact compact pinyin key exists in the snapshot.
    pub fn contains_key(&self, key: &str) -> bool {
        self.find_key_index(key).is_some()
    }

    /// Returns true if any compact pinyin key begins with `prefix`.
    pub fn has_key_prefix(&self, prefix: &str) -> bool {
        if prefix.is_empty() {
            return self.key_count > 0;
        }
        let idx = self.lower_bound_key(prefix);
        idx < self.key_count && self.key_str_at(idx).starts_with(prefix)
    }

    /// Returns true if any initials key begins with `prefix`.
    pub fn has_initials_prefix(&self, prefix: &str) -> bool {
        if prefix.is_empty() {
            return self.init_key_count > 0;
        }
        let idx = self.lower_bound_init_key(prefix);
        idx < self.init_key_count && self.init_key_str_at(idx).starts_with(prefix)
    }

    /// Zero-allocation exact lookup visiting up to `max_items` highest-frequency entries.
    pub fn visit_exact(&self, key: &str, max_items: usize, mut f: impl FnMut(DictEntry<'a>)) {
        if max_items == 0 {
            return;
        }
        let Some(idx) = self.find_key_index(key) else {
            return;
        };
        let (_, first, count) = self.key_record_at(idx);
        let limit = count.min(max_items);
        for i in 0..limit {
            if let Some(entry) = self.entry_at(first + i) {
                f(entry);
            }
        }
    }

    /// Zero-allocation initials lookup with early stop (`f` returns `false` to stop)
    /// and a hard scan cap (`max_scan`) so single-letter buckets never stall decoding.
    pub fn visit_initials(
        &self,
        initials: &str,
        max_scan: usize,
        mut f: impl FnMut(DictEntry<'a>) -> bool,
    ) {
        if max_scan == 0 {
            return;
        }
        let Some(idx) = self.find_init_key_index(initials) else {
            return;
        };
        let (_, first, count) = self.init_key_record_at(idx);
        let limit = count.min(max_scan);
        for i in 0..limit {
            let posting_idx = first + i;
            if posting_idx >= self.init_posting_count {
                break;
            }
            let entry_idx =
                read_u32(self.init_postings_bytes, posting_idx * INIT_POSTING_SIZE) as usize;
            if let Some(entry) = self.entry_at(entry_idx) {
                if !f(entry) {
                    break;
                }
            }
        }
    }

    /// Binary-search exact lookup by compact pinyin key (e.g. `"nihao"`).
    pub fn lookup_exact(&self, key: &str) -> Vec<DictEntry<'a>> {
        let Some(idx) = self.find_key_index(key) else {
            return Vec::new();
        };
        let (_, first, count) = self.key_record_at(idx);
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            if let Some(entry) = self.entry_at(first + i) {
                out.push(entry);
            }
        }
        out
    }

    /// Binary-search prefix lookup over compact pinyin keys, returning up to `limit` entries.
    pub fn lookup_prefix(&self, prefix: &str, limit: usize) -> Vec<(&'a str, DictEntry<'a>)> {
        if prefix.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut idx = self.lower_bound_key(prefix);
        let mut out = Vec::new();
        while idx < self.key_count && out.len() < limit {
            let (key, first, count) = self.key_record_at(idx);
            if !key.starts_with(prefix) {
                break;
            }
            for i in 0..count {
                if out.len() >= limit {
                    break;
                }
                if let Some(entry) = self.entry_at(first + i) {
                    out.push((key, entry));
                }
            }
            idx += 1;
        }
        out
    }

    /// Binary-search exact lookup over the initials index (e.g. `"nh"`, `"jzd"`, `"yxlm"`).
    pub fn lookup_initials(&self, initials: &str) -> Vec<DictEntry<'a>> {
        let Some(idx) = self.find_init_key_index(initials) else {
            return Vec::new();
        };
        let (_, first, count) = self.init_key_record_at(idx);
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let posting_idx = first + i;
            if posting_idx < self.init_posting_count {
                let entry_idx = read_u32(self.init_postings_bytes, posting_idx * INIT_POSTING_SIZE) as usize;
                if let Some(entry) = self.entry_at(entry_idx) {
                    out.push(entry);
                }
            }
        }
        out
    }

    /// Binary-search prefix lookup over the initials index, returning up to `limit` entries.
    pub fn lookup_initials_prefix(
        &self,
        prefix: &str,
        limit: usize,
    ) -> Vec<(&'a str, DictEntry<'a>)> {
        if prefix.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut idx = self.lower_bound_init_key(prefix);
        let mut out = Vec::new();
        while idx < self.init_key_count && out.len() < limit {
            let (init_key, first, count) = self.init_key_record_at(idx);
            if !init_key.starts_with(prefix) {
                break;
            }
            for i in 0..count {
                if out.len() >= limit {
                    break;
                }
                let posting_idx = first + i;
                if posting_idx < self.init_posting_count {
                    let entry_idx =
                        read_u32(self.init_postings_bytes, posting_idx * INIT_POSTING_SIZE) as usize;
                    if let Some(entry) = self.entry_at(entry_idx) {
                        out.push((init_key, entry));
                    }
                }
            }
            idx += 1;
        }
        out
    }

    fn pool_str(&self, off: usize, len: usize) -> &'a str {
        off.checked_add(len)
            .and_then(|end| self.string_pool.get(off..end))
            .unwrap_or("")
    }

    fn key_str_at(&self, idx: usize) -> &'a str {
        let base = idx * KEY_RECORD_SIZE;
        let off = read_u32(self.keys_bytes, base) as usize;
        let len = read_u32(self.keys_bytes, base + 4) as usize;
        self.pool_str(off, len)
    }

    fn key_record_at(&self, idx: usize) -> (&'a str, usize, usize) {
        let base = idx * KEY_RECORD_SIZE;
        let off = read_u32(self.keys_bytes, base) as usize;
        let len = read_u32(self.keys_bytes, base + 4) as usize;
        let first = read_u32(self.keys_bytes, base + 8) as usize;
        let count = read_u32(self.keys_bytes, base + 12) as usize;
        (self.pool_str(off, len), first, count)
    }

    fn init_key_str_at(&self, idx: usize) -> &'a str {
        let base = idx * INIT_KEY_RECORD_SIZE;
        let off = read_u32(self.init_keys_bytes, base) as usize;
        let len = read_u32(self.init_keys_bytes, base + 4) as usize;
        self.pool_str(off, len)
    }

    fn init_key_record_at(&self, idx: usize) -> (&'a str, usize, usize) {
        let base = idx * INIT_KEY_RECORD_SIZE;
        let off = read_u32(self.init_keys_bytes, base) as usize;
        let len = read_u32(self.init_keys_bytes, base + 4) as usize;
        let first = read_u32(self.init_keys_bytes, base + 8) as usize;
        let count = read_u32(self.init_keys_bytes, base + 12) as usize;
        (self.pool_str(off, len), first, count)
    }

    fn entry_at(&self, idx: usize) -> Option<DictEntry<'a>> {
        if idx >= self.entry_count {
            return None;
        }
        let base = idx * ENTRY_RECORD_SIZE;
        let word_off = read_u32(self.entries_bytes, base) as usize;
        let word_len = read_u32(self.entries_bytes, base + 4) as usize;
        let syl_off = read_u32(self.entries_bytes, base + 8) as usize;
        let syl_len = read_u32(self.entries_bytes, base + 12) as usize;
        let freq = read_i32(self.entries_bytes, base + 16);
        Some(DictEntry {
            word: self.pool_str(word_off, word_len),
            syllables: self.pool_str(syl_off, syl_len),
            freq,
        })
    }

    fn lower_bound_key(&self, target: &str) -> usize {
        let mut lo = 0usize;
        let mut hi = self.key_count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.key_str_at(mid) < target {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    fn find_key_index(&self, target: &str) -> Option<usize> {
        let idx = self.lower_bound_key(target);
        if idx < self.key_count && self.key_str_at(idx) == target {
            Some(idx)
        } else {
            None
        }
    }

    fn lower_bound_init_key(&self, target: &str) -> usize {
        let mut lo = 0usize;
        let mut hi = self.init_key_count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.init_key_str_at(mid) < target {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    fn find_init_key_index(&self, target: &str) -> Option<usize> {
        let idx = self.lower_bound_init_key(target);
        if idx < self.init_key_count && self.init_key_str_at(idx) == target {
            Some(idx)
        } else {
            None
        }
    }
}

struct MmapBacking {
    ptr: *const u8,
    len: usize,
    mapping: HANDLE,
    file: HANDLE,
}

// Safety: read-only file mapping with immutable backing memory.
unsafe impl Send for MmapBacking {}
unsafe impl Sync for MmapBacking {}

impl MmapBacking {
    fn open(path: &Path) -> Result<Self, DictFormatError> {
        let wide = HSTRING::from(path.as_os_str());
        let file = unsafe {
            CreateFileW(
                &wide,
                GENERIC_READ.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .map_err(|e| DictFormatError::Io(e.to_string()))?
        };
        if file == INVALID_HANDLE_VALUE || file.is_invalid() {
            return Err(DictFormatError::Io("CreateFileW returned invalid handle".to_owned()));
        }

        let mut size_i64 = 0i64;
        if let Err(e) = unsafe { GetFileSizeEx(file, &mut size_i64) } {
            unsafe {
                let _ = CloseHandle(file);
            }
            return Err(DictFormatError::Io(e.to_string()));
        }
        if size_i64 < HEADER_SIZE as i64 {
            unsafe {
                let _ = CloseHandle(file);
            }
            return Err(DictFormatError::Truncated);
        }
        let len = match usize::try_from(size_i64) {
            Ok(v) => v,
            Err(_) => {
                unsafe {
                    let _ = CloseHandle(file);
                }
                return Err(DictFormatError::InvalidTableBounds);
            }
        };

        let mapping = match unsafe { CreateFileMappingW(file, None, PAGE_READONLY, 0, 0, None) } {
            Ok(h) if !h.is_invalid() && !h.0.is_null() => h,
            Ok(_) => {
                unsafe {
                    let _ = CloseHandle(file);
                }
                return Err(DictFormatError::Io("CreateFileMappingW returned null".to_owned()));
            }
            Err(e) => {
                unsafe {
                    let _ = CloseHandle(file);
                }
                return Err(DictFormatError::Io(e.to_string()));
            }
        };

        let view = unsafe { MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, len) };
        if view.Value.is_null() {
            unsafe {
                let _ = CloseHandle(mapping);
                let _ = CloseHandle(file);
            }
            return Err(DictFormatError::Io("MapViewOfFile returned null".to_owned()));
        }

        Ok(Self {
            ptr: view.Value as *const u8,
            len,
            mapping,
            file,
        })
    }

    #[inline]
    fn as_bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl Drop for MmapBacking {
    fn drop(&mut self) {
        unsafe {
            if !self.ptr.is_null() {
                let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: self.ptr as *mut c_void,
                });
            }
            if !self.mapping.is_invalid() && !self.mapping.0.is_null() {
                let _ = CloseHandle(self.mapping);
            }
            if !self.file.is_invalid() && !self.file.0.is_null() {
                let _ = CloseHandle(self.file);
            }
        }
    }
}

impl fmt::Debug for MmapBacking {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MmapBacking").field("len", &self.len).finish()
    }
}

#[derive(Debug)]
enum DictBacking {
    Owned(Vec<u8>),
    Mapped(MmapBacking),
}

impl DictBacking {
    #[inline]
    fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Owned(v) => v.as_slice(),
            Self::Mapped(m) => m.as_bytes(),
        }
    }
}

/// Owned `.ddict` binary snapshot backed by either an in-memory buffer or a
/// read-only OS memory-mapped file (`CreateFileMappingW` / `MapViewOfFile`).
#[derive(Debug)]
pub struct CompiledDict {
    backing: DictBacking,
    layout: ValidatedLayout,
}

impl CompiledDict {
    /// Wraps and validates an existing `.ddict` byte vector.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, DictFormatError> {
        let layout = ValidatedLayout::parse(&bytes)?;
        Ok(Self {
            backing: DictBacking::Owned(bytes),
            layout,
        })
    }

    /// Opens and validates a `.ddict` snapshot on disk via read-only OS memory mapping.
    /// Zero heap copy: cold dictionary pages remain managed by the Windows file cache.
    pub fn from_file(path: &Path) -> Result<Self, DictFormatError> {
        let mmap = MmapBacking::open(path)?;
        let layout = ValidatedLayout::parse(mmap.as_bytes())?;
        Ok(Self {
            backing: DictBacking::Mapped(mmap),
            layout,
        })
    }

    /// Compiles the built-in `Lexicon::starter()` directly into a `.ddict` snapshot.
    pub fn from_starter() -> Self {
        let starter = Lexicon::starter();
        Self::from_lexicon(&starter)
    }

    /// Compiles an in-memory `Lexicon` into a `.ddict` snapshot.
    pub fn from_lexicon(lexicon: &Lexicon) -> Self {
        let bytes = Self::compile_records(
            lexicon
                .iter_entries()
                .map(|(pinyin, word, score)| (word, pinyin, score)),
        );
        let layout = ValidatedLayout::parse(&bytes).expect("starter lexicon must compile validly");
        Self {
            backing: DictBacking::Owned(bytes),
            layout,
        }
    }

    /// Compiles Rime `.dict.yaml` or plain tab-separated `word\tpinyin\tfreq` text
    /// into `.ddict` binary bytes.
    pub fn compile_rime_text(text: &str) -> Result<Vec<u8>, DictFormatError> {
        let mut records: Vec<(String, String, i32)> = Vec::new();
        let mut in_yaml_header = false;

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line == "---" {
                in_yaml_header = true;
                continue;
            }
            if line == "..." {
                in_yaml_header = false;
                continue;
            }
            if in_yaml_header {
                continue;
            }

            let mut cols = line.split('\t');
            let Some(word) = cols.next().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let Some(pinyin) = cols.next().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let freq = cols
                .next()
                .map(str::trim)
                .and_then(|s| s.parse::<i32>().ok())
                .unwrap_or(100);
            records.push((word.to_owned(), pinyin.to_owned(), freq));
        }

        Ok(Self::compile_records(
            records
                .iter()
                .map(|(w, p, f)| (w.as_str(), p.as_str(), *f)),
        ))
    }

    /// Compiles an iterator of `(word, pinyin, freq)` tuples into `.ddict` binary bytes.
    ///
    /// `pinyin` may be space-separated (e.g. `"ni hao"`) or compact (`"nihao"`).
    pub fn compile_records<'a, I>(records: I) -> Vec<u8>
    where
        I: IntoIterator<Item = (&'a str, &'a str, i32)>,
    {
        // Map compact_key -> Map<(word, syllables), max_freq>
        let mut grouped: BTreeMap<String, HashMap<(String, String), i32>> = BTreeMap::new();

        for (word, raw_pinyin, freq) in records {
            let word = word.trim();
            if word.is_empty() {
                continue;
            }
            let Some((compact, syllables)) = normalize_pinyin(raw_pinyin) else {
                continue;
            };
            let bucket = grouped.entry(compact).or_default();
            let entry = bucket.entry((word.to_owned(), syllables)).or_insert(freq);
            if freq > *entry {
                *entry = freq;
            }
        }

        let mut pool = StringPoolBuilder::default();
        let mut key_records: Vec<(u32, u32, u32, u32)> = Vec::with_capacity(grouped.len());
        let mut entry_records: Vec<(u32, u32, u32, u32, i32)> = Vec::new();
        // initials_key -> Vec<(freq, entry_idx)>
        let mut initials_map: BTreeMap<String, Vec<(i32, u32)>> = BTreeMap::new();

        for (compact_key, entries_map) in grouped {
            let mut items: Vec<(String, String, i32)> = entries_map
                .into_iter()
                .map(|((word, syllables), freq)| (word, syllables, freq))
                .collect();
            items.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));

            let first_entry = entry_records.len() as u32;
            let entry_count = items.len() as u32;
            let (key_off, key_len) = pool.intern(&compact_key);
            key_records.push((key_off, key_len, first_entry, entry_count));

            for (word, syllables, freq) in items {
                let entry_idx = entry_records.len() as u32;
                let (word_off, word_len) = pool.intern(&word);
                let (syl_off, syl_len) = pool.intern(&syllables);
                entry_records.push((word_off, word_len, syl_off, syl_len, freq));

                let initials = extract_initials(&syllables);
                let syl_count = syllables.split_whitespace().count();
                // Keep all single-char and <=4-syllable/high-freq phrase initials;
                // skip ultra-rare 5-6 syllable idiom initials to keep .ddict compact.
                if !initials.is_empty() && (syl_count <= 4 || freq >= 500) {
                    initials_map.entry(initials).or_default().push((freq, entry_idx));
                }
            }
        }

        let mut init_key_records: Vec<(u32, u32, u32, u32)> = Vec::with_capacity(initials_map.len());
        let mut init_postings: Vec<u32> = Vec::new();

        for (init_key, mut postings) in initials_map {
            postings.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            let first_posting = init_postings.len() as u32;
            let posting_count = postings.len() as u32;
            let (init_off, init_len) = pool.intern(&init_key);
            init_key_records.push((init_off, init_len, first_posting, posting_count));
            for (_, entry_idx) in postings {
                init_postings.push(entry_idx);
            }
        }

        let keys_offset = HEADER_SIZE;
        let entries_offset = keys_offset + key_records.len() * KEY_RECORD_SIZE;
        let init_keys_offset = entries_offset + entry_records.len() * ENTRY_RECORD_SIZE;
        let init_postings_offset = init_keys_offset + init_key_records.len() * INIT_KEY_RECORD_SIZE;
        let string_pool_offset = init_postings_offset + init_postings.len() * INIT_POSTING_SIZE;
        let total_size = string_pool_offset + pool.bytes.len();

        let mut buf = Vec::with_capacity(total_size);
        // Placeholder header (checksum filled after payload is written).
        buf.extend_from_slice(DICT_MAGIC);
        buf.extend_from_slice(&DICT_VERSION.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes()); // flags
        buf.extend_from_slice(&(key_records.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(entry_records.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(init_key_records.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(init_postings.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(keys_offset as u32).to_le_bytes());
        buf.extend_from_slice(&(entries_offset as u32).to_le_bytes());
        buf.extend_from_slice(&(init_keys_offset as u32).to_le_bytes());
        buf.extend_from_slice(&(init_postings_offset as u32).to_le_bytes());
        buf.extend_from_slice(&(string_pool_offset as u32).to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes()); // checksum placeholder

        for (k_off, k_len, first, count) in key_records {
            buf.extend_from_slice(&k_off.to_le_bytes());
            buf.extend_from_slice(&k_len.to_le_bytes());
            buf.extend_from_slice(&first.to_le_bytes());
            buf.extend_from_slice(&count.to_le_bytes());
        }

        for (w_off, w_len, s_off, s_len, freq) in entry_records {
            buf.extend_from_slice(&w_off.to_le_bytes());
            buf.extend_from_slice(&w_len.to_le_bytes());
            buf.extend_from_slice(&s_off.to_le_bytes());
            buf.extend_from_slice(&s_len.to_le_bytes());
            buf.extend_from_slice(&freq.to_le_bytes());
        }

        for (i_off, i_len, first, count) in init_key_records {
            buf.extend_from_slice(&i_off.to_le_bytes());
            buf.extend_from_slice(&i_len.to_le_bytes());
            buf.extend_from_slice(&first.to_le_bytes());
            buf.extend_from_slice(&count.to_le_bytes());
        }

        for entry_idx in init_postings {
            buf.extend_from_slice(&entry_idx.to_le_bytes());
        }

        buf.extend_from_slice(&pool.bytes);

        let checksum = fnv1a_32(&buf[HEADER_SIZE..]);
        buf[52..56].copy_from_slice(&checksum.to_le_bytes());
        buf
    }

    /// Atomically writes a `.ddict` snapshot to disk via temporary sibling file,
    /// `flush` + `sync_all`, and atomic rename/replace.
    pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), DictFormatError> {
        // Validate bytes before writing so corrupt snapshots never overwrite good ones.
        let _ = DictView::parse(bytes)?;

        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| DictFormatError::Io(e.to_string()))?;
            }
        }

        let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("dict.ddict");
        let tmp_name = format!("{file_name}.{pid}.{seq}.tmp");
        let tmp_path = path.with_file_name(tmp_name);

        let write_result = (|| -> Result<(), DictFormatError> {
            let mut file =
                File::create(&tmp_path).map_err(|e| DictFormatError::Io(e.to_string()))?;
            file.write_all(bytes)
                .map_err(|e| DictFormatError::Io(e.to_string()))?;
            file.flush()
                .map_err(|e| DictFormatError::Io(e.to_string()))?;
            file.sync_all()
                .map_err(|e| DictFormatError::Io(e.to_string()))?;
            Ok(())
        })();

        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }

        if let Err(err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(DictFormatError::Io(err.to_string()));
        }

        Ok(())
    }

    /// Returns an O(1) zero-copy `DictView` over the validated snapshot buffer.
    #[inline]
    pub fn view(&self) -> DictView<'_> {
        DictView::from_validated_parts(self.backing.as_bytes(), self.layout)
    }

    /// Returns the raw `.ddict` snapshot bytes.
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        self.backing.as_bytes()
    }
}

#[derive(Default)]
struct StringPoolBuilder {
    bytes: Vec<u8>,
    index: HashMap<String, (u32, u32)>,
}

impl StringPoolBuilder {
    fn intern(&mut self, s: &str) -> (u32, u32) {
        if let Some(&loc) = self.index.get(s) {
            return loc;
        }
        let off = self.bytes.len() as u32;
        let len = s.len() as u32;
        self.bytes.extend_from_slice(s.as_bytes());
        self.index.insert(s.to_owned(), (off, len));
        (off, len)
    }
}

/// Normalizes a raw pinyin string into `(compact_key, space_separated_syllables)`.
pub fn normalize_pinyin(raw: &str) -> Option<(String, String)> {
    let mut cleaned = String::with_capacity(raw.len());
    for ch in raw.chars() {
        let low = ch.to_ascii_lowercase();
        if low.is_ascii_lowercase() {
            cleaned.push(low);
        } else if low == 'ü' {
            cleaned.push('v');
        } else if low.is_ascii_whitespace() || low == '\'' || low == '-' {
            if !cleaned.ends_with(' ') && !cleaned.is_empty() {
                cleaned.push(' ');
            }
        }
        // Tone digits (1-5) and other decorators are ignored.
    }
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }

    let syllables: Vec<String> = if trimmed.contains(' ') {
        trimmed
            .split_whitespace()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        split_syllables(trimmed)
            .into_iter()
            .map(str::to_owned)
            .collect()
    };

    if syllables.is_empty() {
        return None;
    }
    let compact: String = syllables.iter().map(String::as_str).collect();
    let spaced = syllables.join(" ");
    Some((compact, spaced))
}

/// Extracts the first ASCII character of each space-separated syllable.
pub(crate) fn extract_initials(syllables: &str) -> String {
    syllables
        .split_whitespace()
        .filter_map(|s| s.bytes().next().map(|b| b as char))
        .collect()
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn read_i32(bytes: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn fnv1a_32(data: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for &b in data {
        hash ^= b as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(name: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!("daimon_ddict_test_{}_{}_{}", std::process::id(), nanos, name))
    }

    #[test]
    fn starter_lexicon_compiles_and_supports_zero_copy_exact_prefix_and_initials_lookup() {
        let dict = CompiledDict::from_starter();
        let view = dict.view();
        assert!(view.key_count() > 200);
        assert!(view.entry_count() >= 400);

        let nihao = view.lookup_exact("nihao");
        assert!(!nihao.is_empty());
        assert_eq!(nihao[0].word, "你好");
        assert_eq!(nihao[0].syllables, "ni hao");

        let prefix = view.lookup_prefix("zhongw", 10);
        assert!(prefix.iter().any(|(k, e)| *k == "zhongwen" && e.word == "中文"));

        let yxlm = view.lookup_initials("yxlm");
        assert!(yxlm.iter().any(|e| e.word == "英雄联盟"));

        let jzd = view.lookup_initials("jzd");
        assert!(jzd.iter().any(|e| e.word == "就知道"));
    }

    #[test]
    fn compile_rime_text_and_atomic_write_roundtrip() {
        let rime = "\
# Custom clean-room dictionary
---
name: sample
version: \"1.0\"
...
你好\tni hao\t1000
英雄联盟\tying xiong lian meng\t950
就知道\tjiu zhi dao\t900
输入法\tshurufa\t990
玩机\twan ji\t880
";
        let bytes = CompiledDict::compile_rime_text(rime).expect("compile rime text");
        let path = temp_path("sample.ddict");

        CompiledDict::write_atomic(&path, &bytes).expect("first atomic write");
        // Overwrite atomically a second time to verify replacement semantics on Windows.
        CompiledDict::write_atomic(&path, &bytes).expect("second atomic replace");

        let loaded = CompiledDict::from_file(&path).expect("load compiled .ddict");
        let view = loaded.view();
        assert_eq!(view.lookup_exact("nihao")[0].word, "你好");
        assert_eq!(view.lookup_exact("shurufa")[0].syllables, "shu ru fa");
        assert_eq!(view.lookup_initials("yxlm")[0].word, "英雄联盟");
        assert_eq!(view.lookup_initials("jzd")[0].word, "就知道");
        assert_eq!(view.lookup_exact("wanji")[0].word, "玩机");

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn corrupt_magic_and_checksum_are_rejected() {
        let mut bytes = CompiledDict::from_starter().as_bytes().to_vec();
        bytes[0] = b'X';
        assert_eq!(DictView::parse(&bytes).unwrap_err(), DictFormatError::InvalidMagic);

        let mut bytes2 = CompiledDict::from_starter().as_bytes().to_vec();
        let last = bytes2.len() - 1;
        bytes2[last] ^= 0xFF;
        assert!(matches!(
            DictView::parse(&bytes2),
            Err(DictFormatError::ChecksumMismatch { .. })
        ));
    }

    #[test]
    fn visit_initials_early_stops_and_mmap_reads_cleanly() {
        let rime = "\
---\n\
name: mmap_test\n\
...\n\
你好\tni hao\t1000\n\
拟好\tni hao\t900\n\
你豪\tni hao\t800\n\
泥号\tni hao\t700\n";
        let bytes = CompiledDict::compile_rime_text(rime).expect("compile");
        let path = temp_path("mmap_early.ddict");
        CompiledDict::write_atomic(&path, &bytes).expect("write");

        let mapped = CompiledDict::from_file(&path).expect("mmap open");
        let view = mapped.view();

        let mut exact_seen = Vec::new();
        view.visit_exact("nihao", 2, |e| exact_seen.push(e.word));
        assert_eq!(exact_seen, vec!["你好", "拟好"]);

        let mut init_seen = Vec::new();
        view.visit_initials("nh", 10, |e| {
            init_seen.push(e.word);
            init_seen.len() < 2
        });
        assert_eq!(init_seen.len(), 2);

        // Drop mapping before deleting on Windows.
        drop(mapped);
        let _ = fs::remove_file(&path);
    }
}
