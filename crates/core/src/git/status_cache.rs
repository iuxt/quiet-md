//! Reuse verified worktree asset pointers between change-list scans.
use super::*;

#[derive(Default)]
pub struct StatusCache {
    root: PathBuf, assets: HashMap<String, (AssetStamp, Pointer)>,
}

impl StatusCache {
    pub(super) fn retain(&mut self, root: &Path, files: &BTreeSet<String>) {
        if self.root != root { self.assets.clear(); self.root = root.to_path_buf(); }
        self.assets.retain(|path, _| files.contains(path));
    }

    pub(super) fn pointer(&mut self, path: &str, file: &Path) -> Result<(Pointer, bool)> {
        let file = std::fs::File::open(file)?;
        let stamp = AssetStamp::read(&file);
        if let Some((cached, pointer)) = self.assets.get(path) && stamp.as_ref() == Some(cached) {
            return Ok((pointer.clone(), false));
        }
        self.assets.remove(path);
        let bytes = crate::store::read_open_bounded(&file, crate::store::EXPORT_FILE_LIMIT)?;
        if let Some(pointer) = Pointer::parse(&bytes)? { return Ok((pointer, true)) }
        let pointer = Pointer::of(&bytes);
        if let Some(stamp) = stamp && AssetStamp::read(&file).as_ref() == Some(&stamp) {
            self.assets.insert(path.to_string(), (stamp, pointer.clone()));
        }
        Ok((pointer, false))
    }
}

#[derive(PartialEq, Eq)]
struct AssetStamp {
    device: u64, inode: u64, size: u64, modified: (i64, i64), changed: (i64, i64),
}

impl AssetStamp {
    #[cfg(unix)]
    fn read(file: &std::fs::File) -> Option<Self> {
        use std::{os::unix::fs::MetadataExt, time::{SystemTime, UNIX_EPOCH}};
        let meta = file.metadata().ok()?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
        // Require a settled change time so edits in the same filesystem tick
        // as the initial read cannot reuse its pointer. ctime catches edits
        // that preserve mtime, and the inode catches atomic replacements.
        if !meta.is_file() || meta.ctime_nsec() == 0 || meta.ctime() >= now { return None }
        Some(Self { device: meta.dev(), inode: meta.ino(), size: meta.len(), modified: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()) })
    }

    #[cfg(not(unix))]
    fn read(_: &std::fs::File) -> Option<Self> { None }
}
