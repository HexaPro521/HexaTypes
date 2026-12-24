//! Loading and saving: encodings, line endings and safe replacement of files.

#[cfg(not(target_arch = "wasm32"))]
pub use disk::{stamp, write_atomic};
use std::time::SystemTime;

use encoding_rs::{Encoding as Enc, WINDOWS_1252};
use ropey::Rope;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// Any other encoding known to encoding_rs, by index into `LEGACY`.
    Legacy(u8),
}

pub static LEGACY: [(&str, &Enc); 9] = [
    ("Windows-1252 (Western)", WINDOWS_1252),
    ("Windows-1250 (Central European)", encoding_rs::WINDOWS_1250),
    ("Windows-1251 (Cyrillic)", encoding_rs::WINDOWS_1251),
    ("ISO-8859-2", encoding_rs::ISO_8859_2),
    ("ISO-8859-15", encoding_rs::ISO_8859_15),
    ("Shift JIS (Japanese)", encoding_rs::SHIFT_JIS),
    ("GB18030 (Chinese)", encoding_rs::GB18030),
    ("Big5 (Chinese)", encoding_rs::BIG5),
    ("EUC-KR (Korean)", encoding_rs::EUC_KR),
];

impl Encoding {
    pub fn all() -> impl Iterator<Item = Encoding> {
        [Self::Utf8, Self::Utf8Bom, Self::Utf16Le, Self::Utf16Be]
            .into_iter()
            .chain((0..LEGACY.len() as u8).map(Self::Legacy))
    }
    /// What to assume when the file is read again: only encodings that can't be
    /// recognised from the content have to be remembered.
    pub fn sticky(self) -> Option<Self> {
        matches!(self, Self::Legacy(1..)).then_some(self)
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 with BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Legacy(i) => LEGACY[i as usize % LEGACY.len()].0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Eol {
    Crlf,
    Lf,
    Cr,
}

impl Eol {
    /// For new files, and for files without any line break.
    pub const DEFAULT: Self = if cfg!(windows) { Self::Crlf } else { Self::Lf };

    pub fn name(self) -> &'static str {
        match self {
            Self::Crlf => "CRLF",
            Self::Lf => "LF",
            Self::Cr => "CR",
        }
    }
    fn str(self) -> &'static str {
        match self {
            Self::Crlf => "\r\n",
            Self::Lf => "\n",
            Self::Cr => "\r",
        }
    }
}

/// Identifies a version of a file on disk.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

#[cfg(target_arch = "wasm32")]
impl Stamp {
    pub fn new(ms: f64, len: f64) -> Self {
        let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_millis(ms.max(0.0) as u64);
        Self { modified: Some(t), len: len as u64 }
    }
    pub fn parts(&self) -> (f64, f64) {
        let t = self.modified.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
        (t.map_or(0.0, |d| d.as_millis() as f64), self.len as f64)
    }
}

pub struct Loaded {
    pub text: String,
    pub encoding: Encoding,
    pub eol: Eol,
    /// Line endings were not uniform and have been unified.
    pub mixed_eol: bool,
    /// The bytes can't be represented exactly, so saving would damage the file.
    pub lossy: bool,
}

pub fn decode(bytes: &[u8], force: Option<Encoding>) -> Loaded {
    let bom = match bytes {
        [0xEF, 0xBB, 0xBF, ..] => Some(Encoding::Utf8Bom),
        [0xFF, 0xFE, ..] => Some(Encoding::Utf16Le),
        [0xFE, 0xFF, ..] => Some(Encoding::Utf16Be),
        _ => None,
    };
    let encoding = force.or(bom).unwrap_or_else(|| {
        if std::str::from_utf8(bytes).is_ok() { Encoding::Utf8 } else { Encoding::Legacy(0) }
    });
    let body = match (encoding, bom) {
        (Encoding::Utf8 | Encoding::Utf8Bom, Some(Encoding::Utf8Bom)) => &bytes[3..],
        (Encoding::Utf16Le, Some(Encoding::Utf16Le)) => &bytes[2..],
        (Encoding::Utf16Be, Some(Encoding::Utf16Be)) => &bytes[2..],
        _ => bytes,
    };
    let (raw, mut lossy) = match encoding {
        Encoding::Utf8 | Encoding::Utf8Bom => {
            let (t, bad) = encoding_rs::UTF_8.decode_without_bom_handling(body);
            (t.into_owned(), bad)
        }
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let units = body.chunks_exact(2).map(|b| match encoding {
                Encoding::Utf16Le => u16::from_le_bytes([b[0], b[1]]),
                _ => u16::from_be_bytes([b[0], b[1]]),
            });
            let mut bad = body.len() % 2 != 0;
            let t = char::decode_utf16(units)
                .map(|r| {
                    r.unwrap_or_else(|_| {
                        bad = true;
                        char::REPLACEMENT_CHARACTER
                    })
                })
                .collect();
            (t, bad)
        }
        Encoding::Legacy(i) => {
            let (t, bad) = LEGACY[i as usize % LEGACY.len()].1.decode_without_bom_handling(body);
            (t.into_owned(), bad)
        }
    };
    // NUL characters mean binary data.
    lossy |= raw.contains('\0');
    let crlf = raw.matches("\r\n").count();
    let lf = raw.bytes().filter(|b| *b == b'\n').count() - crlf;
    let cr = raw.bytes().filter(|b| *b == b'\r').count() - crlf;
    let eol = if crlf + lf + cr == 0 {
        Eol::DEFAULT
    } else if crlf >= lf && crlf >= cr {
        Eol::Crlf
    } else if lf >= cr {
        Eol::Lf
    } else {
        Eol::Cr
    };
    let mixed_eol = [crlf, lf, cr].iter().filter(|n| **n > 0).count() > 1;
    let text = if crlf + cr > 0 { raw.replace("\r\n", "\n").replace('\r', "\n") } else { raw };
    Loaded { text, encoding, eol, mixed_eol, lossy }
}

/// Encodes the text, or names the first character the encoding lacks.
pub fn encode(rope: &Rope, encoding: Encoding, eol: Eol) -> Result<Vec<u8>, String> {
    let mut text = rope.to_string();
    if eol != Eol::Lf {
        text = text.replace('\n', eol.str());
    }
    Ok(match encoding {
        Encoding::Utf8 => text.into_bytes(),
        Encoding::Utf8Bom => [&[0xEF, 0xBB, 0xBF], text.as_bytes()].concat(),
        Encoding::Utf16Le => {
            [0xFEFF].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect()
        }
        Encoding::Utf16Be => {
            [0xFEFF].into_iter().chain(text.encode_utf16()).flat_map(u16::to_be_bytes).collect()
        }
        Encoding::Legacy(i) => {
            let enc = LEGACY[i as usize % LEGACY.len()].1;
            let (bytes, _, bad) = enc.encode(&text);
            if bad {
                let mut tmp = [0; 4];
                let c = text.chars().find(|c| enc.encode(c.encode_utf8(&mut tmp)).2);
                return Err(format!(
                    "The character '{}' can't be saved as {}. Choose UTF-8 in the status bar, then save again.",
                    c.unwrap_or('?'),
                    encoding.name()
                ));
            }
            bytes.into_owned()
        }
    })
}

#[cfg(not(target_arch = "wasm32"))]
mod disk {
    use std::fs;
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};

    use super::Stamp;

    pub fn stamp(path: &Path) -> Option<Stamp> {
        let m = fs::metadata(path).ok()?;
        Some(Stamp { modified: m.modified().ok(), len: m.len() })
    }

    fn sibling_temp(path: &Path) -> PathBuf {
        let mut name = std::ffi::OsString::from(".");
        name.push(path.file_name().unwrap_or_default());
        name.push(format!(".{}.tmp", std::process::id()));
        path.with_file_name(name)
    }

    /// With `private`, only the owner can read a file created here.
    fn write_synced(path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        if private {
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        }
        #[cfg(windows)]
        let _ = private;
        let mut f = options.open(path)?;
        f.write_all(bytes)?;
        f.sync_all()
    }

    /// Writes a file so that a crash leaves either the old or the new content.
    pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
        // Follow links, so the target is updated and not the link replaced.
        let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        if fs::metadata(&target).is_ok_and(|m| m.permissions().readonly()) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the file is read-only"));
        }
        let tmp = sibling_temp(&target);
        let exists = target.exists();
        // The old file's permissions follow once the content is complete.
        let swapped = write_synced(&tmp, bytes, exists).and_then(|_| {
            if exists { replace_file(&target, &tmp) } else { fs::rename(&tmp, &target) }
        });
        if swapped.is_ok() {
            return Ok(());
        }
        // No permission to create files here, or the file is open elsewhere: write in place.
        let direct = write_synced(&target, bytes, false);
        // After a failure half way, the temporary file is the only complete copy.
        if direct.as_ref().map_or_else(|e| e.kind() == io::ErrorKind::PermissionDenied, |_| true) {
            let _ = fs::remove_file(&tmp);
        }
        direct
    }

    /// Swaps in the new content while keeping the old file's permissions and attributes.
    #[cfg(unix)]
    fn replace_file(target: &Path, tmp: &Path) -> io::Result<()> {
        use std::os::unix::fs::{MetadataExt, chown};
        let (old, new) = (fs::metadata(target)?, fs::metadata(tmp)?);
        // Other names of the file must see the change too, so write into it.
        if old.nlink() > 1 {
            return Err(io::ErrorKind::Unsupported.into());
        }
        if (old.uid(), old.gid()) != (new.uid(), new.gid()) {
            chown(tmp, Some(old.uid()), Some(old.gid()))?;
        }
        for name in xattr::list(target).into_iter().flatten() {
            if let Ok(Some(value)) = xattr::get(target, &name) {
                // Labels of the security system are set by the system itself.
                if xattr::set(tmp, &name, &value).is_err() && !name.to_string_lossy().starts_with("security.") {
                    return Err(io::ErrorKind::Unsupported.into());
                }
            }
        }
        fs::set_permissions(tmp, old.permissions())?;
        fs::rename(tmp, target)
    }

    #[cfg(windows)]
    fn replace_file(target: &Path, tmp: &Path) -> io::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
        let (t, s) = (wide(target), wide(tmp));
        let ok = unsafe {
            windows_sys::Win32::Storage::FileSystem::ReplaceFileW(
                t.as_ptr(),
                s.as_ptr(),
                std::ptr::null(),
                0,
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn round_trips() {
        let text = "héllo\nwörld €\n";
        let rope = Rope::from_str(text);
        for enc in [Encoding::Utf8, Encoding::Utf8Bom, Encoding::Utf16Le, Encoding::Utf16Be, Encoding::Legacy(0)] {
            for eol in [Eol::Crlf, Eol::Lf, Eol::Cr] {
                let bytes = encode(&rope, enc, eol).unwrap();
                let l = decode(&bytes, None);
                assert_eq!((l.text.as_str(), l.encoding, l.eol), (text, enc, eol));
                assert!(!l.lossy && !l.mixed_eol);
            }
        }
        assert!(encode(&Rope::from_str("日"), Encoding::Legacy(0), Eol::Lf).is_err());
        let jp = encode(&Rope::from_str("日本"), Encoding::Legacy(5), Eol::Lf).unwrap();
        assert_eq!(decode(&jp, Some(Encoding::Legacy(5))).text, "日本");
        // Every byte survives the fallback encoding.
        let all: Vec<u8> = (1..=255).filter(|b| *b != b'\r').collect();
        let l = decode(&all, None);
        assert_eq!(encode(&Rope::from_str(&l.text), l.encoding, l.eol).unwrap(), all);
    }

    #[cfg(unix)]
    #[test]
    fn unix_attributes_survive() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
        let dir = std::env::temp_dir().join(format!("hexatypes-unix-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (file, link, hard) = (dir.join("run.sh"), dir.join("link"), dir.join("hard"));
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o750)).unwrap();
        let tagged = xattr::set(&file, "user.tag", b"blue").is_ok();
        symlink(&file, &link).unwrap();
        write_atomic(&link, b"new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o750);
        if tagged {
            assert_eq!(xattr::get(&file, "user.tag").unwrap().unwrap(), b"blue");
        }
        fs::hard_link(&file, &hard).unwrap();
        write_atomic(&file, b"both").unwrap();
        assert_eq!(fs::read(&hard).unwrap(), b"both");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn odd_files() {
        assert!(decode(b"a\0b", None).lossy);
        assert!(decode(&[0xFF, 0xFE, 0x41], None).lossy);
        let l = decode(b"a\r\nb\r\nc\nd", None);
        assert!(l.mixed_eol && l.eol == Eol::Crlf && l.text == "a\nb\nc\nd");
        assert_eq!(decode(b"", None).text, "");
    }

    #[test]
    fn atomic_write() {
        let dir = std::env::temp_dir().join(format!("hexatypes-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a b.txt");
        write_atomic(&f, b"one").unwrap();
        write_atomic(&f, b"two").unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"two");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let mut p = fs::metadata(&f).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&f, p.clone()).unwrap();
        assert!(write_atomic(&f, b"three").is_err());
        assert_eq!(fs::read(&f).unwrap(), b"two");
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(false);
        fs::set_permissions(&f, p).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }
}
