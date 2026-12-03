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
    pub source: Option<SourceDiff>,
    pub formatted: Option<diff::FormattedDiff>,
    pub binary: bool,
    /// Baseline (HEAD or index) and working tree. A missing side was added or deleted.
    pub drawing: Option<[Option<String>; 2]>,
}

/// Keep the exact inputs of the formatted comparison until the user asks for XML.
pub struct SourceDiff { old: String, new: String }

impl SourceDiff {
    pub fn lines(&self) -> Result<Vec<DiffChange<String>>> {
        let lines = diff::git_lines(&self.old, &self.new, false)?;
        if lines.is_empty() && self.old != self.new && !diff::same_xml_document(self.old.as_bytes(), self.new.as_bytes()) {
            return diff::git_lines(&self.old, &self.new, true);
        }
        Ok(lines)
    }
}

fn managed_asset(path: &str) -> bool {
    is_asset_path(path) && path.split('/').skip(1).all(managed_asset_name)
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

    fn working_drawing(&self, source: &str) -> Result<Option<(Pointer, String)>> {
        if !managed_asset(source) { return Ok(None) }
        let file = safe_path(&self.root, source)?;
        if !file.try_exists()? { return Ok(None) }
        let bytes = crate::store::read_bounded(&file, crate::store::EXPORT_FILE_LIMIT)?;
        Ok(Some(match Pointer::parse(&bytes)? {
            Some(p) => { let uri = p.drawing_source(); (p, uri) },
            None => (Pointer::of(&bytes), source.to_string()),
        }))
    }

    pub fn change_preview(&self, path: &str) -> Result<ChangePreview> {
        self.change_preview_while(path, || true)
    }

    /// Stop between expensive steps when the selection changes.
    pub fn change_preview_while(&self, path: &str, current: impl Fn() -> bool) -> Result<ChangePreview> {
        ensure!(current(), "已取消预览");
        let file = safe_path(&self.root, path)?;
        let head = self.repo.head().ok().and_then(|h| h.peel_to_tree().ok());
        // Membership and titles come from the manifest. Never build a Git tree or
        // read unrelated bodies and LFS objects just to display one change.
        let bytes = crate::store::read_bounded(&safe_path(&self.root, MANIFEST)?, crate::manifest::MAX_BYTES as u64)?;
        let manifest = Manifest::parse(&bytes)?;
        let note = owner(path).and_then(|id| manifest.notes.iter().map(|n| (&n.id, &n.filename, &n.title))
            .chain(manifest.trash.iter().map(|n| (&n.id, &n.filename, &n.title))).find(|(key, _, _)| key.as_str() == id));
        let managed = path == MANIFEST || RULE_FILES.contains(&path) || managed_asset(path)
            || note.is_some_and(|(_, filename, _)| path.split_once('/') == Some((NOTES, filename.as_str())));
        let exists = managed && file.try_exists()? && file.is_file();
        // A staged addition can be permanently deleted before its first commit.
        let from_index = !exists && head.as_ref().is_none_or(|t| t.get_path(Path::new(path)).is_err());
        let before = if from_index { Some(self.index_tree()?) } else { head };
        let old = before.as_ref().and_then(|t| t.get_path(Path::new(path)).ok());
        ensure!(old.is_some() || exists, "这个文件不在 Git 管理的文档库中");
        let title = note.map(|(_, _, title)| title.clone()).or_else(|| {
            let id = owner(path)?;
            self.change_documents([before.as_ref()], BTreeSet::from([id])).get(id).map(|doc| doc.title.clone())
        }).unwrap_or_else(|| path.to_string());
        let mut preview = ChangePreview { from_index, title, lines: vec![], source: None, formatted: None, binary: true, drawing: None };
        if is_asset_path(path) {
            if path.split_once('/').is_some_and(|(dir, _)| dir == DRAWING) && path.ends_with(".excalidraw") {
                let previous = old.map(|entry| -> Result<String> {
                    let blob = self.repo.find_blob(entry.id())?;
                    Ok(Pointer::parse(blob.content())?.context("画板缺少 LFS 指针")?.drawing_source())
                }).transpose()?;
                let current = if exists {
                    Some(Pointer::placeholder(&file)?.map_or_else(|| path.to_string(), |p| p.drawing_source()))
                } else { None };
                preview.drawing = Some([previous, current]);
            }
            return Ok(preview)
        }
        let old = if let Some(entry) = old {
            let blob = self.repo.find_blob(entry.id())?;
            ensure!(blob.size() <= crate::store::EXPORT_FILE_LIMIT as usize, "文件过大，无法对比");
            blob.content().to_vec()
        } else { vec![] };
        let new = if path == MANIFEST { bytes } else if exists {
            crate::store::read_bounded(&file, crate::store::EXPORT_FILE_LIMIT)?
        } else { vec![] };
        ensure!(current(), "已取消预览");
        if old.contains(&0) || new.contains(&0) { return Ok(preview) }
        let (Ok(old), Ok(new)) = (String::from_utf8(old), String::from_utf8(new)) else { return Ok(preview) };
        preview.binary = false;
        if path.ends_with(".xml") {
            let mut drawings = BTreeMap::new();
            preview.formatted = diff::formatted_with(&old, &new, |previous, block, key| {
                ensure!(current(), "已取消预览");
                drawing_sources(block, &mut |source| {
                    use std::collections::btree_map::Entry;
                    // A save can change only the scene, leaving even the dimensions unchanged.
                    let (oid, resolved) = match drawings.entry((previous, source.clone())) {
                        Entry::Occupied(e) => e.into_mut(),
                        Entry::Vacant(e) => {
                            let drawing = if previous {
                                before.as_ref().and_then(|t| self.drawing_pointer(t, source)).map(|p| (p.oid.clone(), p.drawing_source()))
                            } else {
                                self.working_drawing(source)?.map(|(p, uri)| (p.oid, uri))
                            };
                            e.insert(drawing.unwrap_or_default())
                        }
                    };
                    key.push('\0'); key.push_str(oid);
                    source.clone_from(resolved);
                    Ok(())
                })
            })?;
            if preview.formatted.is_none() {
                preview.lines = diff::git_lines(&diff::readable(&old, false), &diff::readable(&new, false), true)?;
            }
            preview.source = Some(SourceDiff { old, new });
        } else {
            preview.lines = diff::git_lines(&old, &new, path.ends_with(".md"))?;
        }
        ensure!(current(), "已取消预览");
        Ok(preview)
    }
}

fn drawing_sources(block: &mut Block, f: &mut impl FnMut(&mut String) -> Result<()>) -> Result<()> {
    match &mut block.kind {
        BlockKind::Drawing(d) => {
            f(&mut d.source)?;
            if !d.preview.is_empty() { f(&mut d.preview)?; }
        }
        BlockKind::Table(t) => for cell in t.rows.iter_mut().flatten() {
            for child in &mut cell.blocks { drawing_sources(child, f)?; }
        },
        _ => {}
    }
    for child in &mut block.children { drawing_sources(child, f)?; }
    Ok(())
}
