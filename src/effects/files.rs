//! The files effects work with: each is read once, and not while the sound
//! waits for it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

/// A file that was read, and how it was then: one that changed is read again.
pub struct Kept<T> {
    as_of: (Option<SystemTime>, u64),
    what: Result<Arc<T>, String>,
}

/// The files of one sort that were read so far.
pub type Shelf<T> = LazyLock<Mutex<HashMap<PathBuf, Kept<T>>>>;

/// What a file holds, from the shelf, or read now. When it can't be: why.
pub fn kept<T>(
    shelf: &Shelf<T>,
    path: &Path,
    read: impl FnOnce(&Path) -> Result<T, String>,
) -> Result<Arc<T>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let about = std::fs::metadata(path).map_err(|_| format!("{name} is missing"))?;
    let as_of = (about.modified().ok(), about.len());
    let mut all = shelf.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = all.get(path).filter(|k| k.as_of == as_of) {
        return k.what.clone();
    }
    let what = read(path).map(Arc::new).map_err(|e| format!("{name}: {e}"));
    let kept = Kept {
        as_of,
        what: what.clone(),
    };
    all.insert(path.to_path_buf(), kept);
    what
}

/// What one that comes with Auriscope holds: made once, and it never changes.
pub fn ours<T>(
    shelf: &Shelf<T>,
    file: &str,
    make: impl FnOnce() -> Result<T, String>,
) -> Result<Arc<T>, String> {
    let mut all = shelf.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = all.get(Path::new(file)) {
        return k.what.clone();
    }
    let what = make().map(Arc::new);
    let kept = Kept {
        as_of: (None, 0),
        what: what.clone(),
    };
    all.insert(file.into(), kept);
    what
}
