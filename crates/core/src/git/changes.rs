//! Read-only comparisons against the same managed tree used by commits.
use super::*;
use std::sync::Arc;
use crate::{diff::{self, DiffChange}, model::{Block, BlockKind}};

pub(super) fn owner(path: &str) -> Option<&str> {
    let (dir, file) = path.split_once('/')?;
    if dir == NOTES { return file.rsplit_once('.').map(|(id, _)| id) }
    crate::store::explicit_owner(path)
}

#[derive(Clone, Debug)]
pub struct ChangeDocument {
    pub id: String,
    pub title: String,
    pub parents: Vec<String>,
}

pub struct ChangePreview {
    pub from_index: bool,
    pub title: String,
    pub lines: Vec<DiffChange<String>>,
    pub source: Option<Vec<DiffChange<String>>>,
    pub formatted: Option<diff::FormattedDiff>,
    pub binary: bool,
    /// Baseline (HEAD or index) and working tree. A missing side was added or deleted.
    pub drawing: Option<[Option<String>; 2]>,
}

impl LibraryRepo {
    // Resolve the whole breadcrumb in the manifest that supplied the title.
    // A deleted document's parents may have moved or disappeared since then.
    pub(super) fn change_documents<'a>(&self, trees: impl IntoIterator<Item = Option<&'a git2::Tree<'a>>>, mut ids: BTreeSet<&str>) -> BTreeMap<String, Arc<ChangeDocument>> {
        let mut docs = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for tree in trees.into_iter().flatten() {
            if ids.is_empty() { break }
            let Some(entry) = tree.get_name(MANIFEST) else { continue };
            if !seen.insert(entry.id()) { continue }
            let Ok(blob) = self.repo.find_blob(entry.id()) else { continue };
            let Ok(manifest) = Manifest::parse(blob.content()) else { continue };
            let notes: BTreeMap<_, _> = manifest.notes.iter().map(|n| (&n.id, (&n.title, n.parent.as_ref())))
                .chain(manifest.trash.iter().map(|n| (&n.id, (&n.title, n.parent.as_ref())))).collect();
            for (&id, &(title, mut parent)) in &notes {
                if !ids.remove(id.as_str()) { continue }
                let mut parents = vec![];
                let mut visited = BTreeSet::from([id]);
                while let Some(p) = parent && visited.insert(p) && let Some(&(name, next)) = notes.get(p) {
                    parents.push(name.clone());
                    parent = next;
                }
                parents.reverse();
                docs.insert(id.clone(), Arc::new(ChangeDocument { id: id.clone(), title: title.clone(), parents }));
            }
        }
        docs
    }

    fn drawing_pointer(&self, tree: &git2::Tree<'_>, path: &str) -> Option<Pointer> {
        if !is_asset_path(path) { return None }
        let entry = tree.get_path(Path::new(path)).ok()?;
        let blob = self.repo.find_blob(entry.id()).ok()?;
        Pointer::parse(blob.content()).ok().flatten()
    }

    pub fn change_preview(&self, path: &str) -> Result<ChangePreview> {
        safe_path(&self.root, path)?;
        let head = self.repo.head().ok().and_then(|h| h.peel_to_tree().ok());
        let working = self.read_worktree(false)?;
        let after = self.repo.find_tree(working.id)?;
        let new = after.get_path(Path::new(path)).ok();
        // A staged addition can be permanently deleted before its first commit.
        // Use the same index tree for its body, title and all historical drawings.
        let from_index = new.is_none() && head.as_ref().is_none_or(|t| t.get_path(Path::new(path)).is_err());
        let before = if from_index { Some(self.index_tree()?) } else { head };
        let old = before.as_ref().and_then(|t| t.get_path(Path::new(path)).ok());
        ensure!(old.is_some() || new.is_some(), "这个文件不在 Git 管理的文档库中");
        let read = |entry: Option<git2::TreeEntry<'_>>| -> Result<Vec<u8>> {
            let Some(entry) = entry else { return Ok(vec![]) };
            let blob = self.repo.find_blob(entry.id())?;
            ensure!(blob.size() <= crate::store::EXPORT_FILE_LIMIT as usize, "文件过大，无法对比");
            Ok(blob.content().to_vec())
        };
        let title = owner(path).and_then(|id| self.change_documents([Some(&after), before.as_ref()], BTreeSet::from([id]))
            .get(id).map(|doc| doc.title.clone())).unwrap_or_else(|| path.to_string());
        // The working tree stores pointers too, but an unstaged object may only
        // exist as the original file. Read that side from disk unless it is a placeholder.
        if path.split_once('/').is_some_and(|(dir, _)| dir == DRAWING) && path.ends_with(".excalidraw") {
            let source = |entry| -> Result<String> {
                Ok(Pointer::parse(&read(Some(entry))?)?.context("画板缺少 LFS 指针")?.drawing_source())
            };
            let previous = old.map(source).transpose()?;
            let current = if working.placeholders.contains(path) { new.map(source).transpose()? }
                else { new.map(|_| path.to_string()) };
            return Ok(ChangePreview { from_index, title, lines: vec![], source: None, formatted: None, binary: true, drawing: Some([previous, current]) });
        }
        let old = read(old)?; let new = read(new)?;
        let binary = is_asset_path(path) || old.contains(&0) || new.contains(&0)
            || std::str::from_utf8(&old).is_err() || std::str::from_utf8(&new).is_err();
        if binary { return Ok(ChangePreview { from_index, title, lines: vec![], source: None, formatted: None, binary, drawing: None }); }
        let old = std::str::from_utf8(&old)?; let new = std::str::from_utf8(&new)?;
        let xml = path.ends_with(".xml");
        let (lines, source, formatted) = if xml {
            let formatted = diff::formatted_with(old, new, |previous, block, key| {
                let tree = if previous { before.as_ref() } else { Some(&after) };
                drawing_sources(block, &mut |source| {
                    // A save can change only the LFS object, leaving even the dimensions unchanged.
                    let pointer = tree.and_then(|t| self.drawing_pointer(t, source));
                    key.push('\0');
                    if let Some(p) = &pointer { key.push_str(&p.oid); }
                    if previous || working.placeholders.contains(source) {
                        // Never substitute today's file for a missing historical object.
                        *source = pointer.map(|p| p.drawing_source()).unwrap_or_default();
                    }
                });
            })?;
            let lines = if formatted.is_some() { vec![] } else {
                diff::git_lines(&diff::readable(old, false), &diff::readable(new, false), true)?
            };
            let mut source = diff::git_lines(old, new, false)?;
            if old != new && source.is_empty() && !diff::same_xml_document(old.as_bytes(), new.as_bytes()) {
                source = diff::git_lines(old, new, true)?;
            }
            (lines, Some(source), formatted)
        } else { (diff::git_lines(old, new, path.ends_with(".md"))?, None, None) };
        Ok(ChangePreview { from_index, title, lines, source, formatted, binary, drawing: None })
    }
}

fn drawing_sources(block: &mut Block, f: &mut impl FnMut(&mut String)) {
    match &mut block.kind {
        BlockKind::Drawing(d) => {
            f(&mut d.source);
            if !d.preview.is_empty() { f(&mut d.preview); }
        }
        BlockKind::Table(t) => for cell in t.rows.iter_mut().flatten() {
            for child in &mut cell.blocks { drawing_sources(child, f); }
        },
        _ => {}
    }
    for child in &mut block.children { drawing_sources(child, f); }
}
