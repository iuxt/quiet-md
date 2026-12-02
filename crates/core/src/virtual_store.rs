//! The shared document tree and trash, with fixed Notes/<UUID> files.
use super::*;
use crate::manifest::Deleted;

#[derive(serde::Serialize, serde::Deserialize)]
struct Adoption { source: String, destination: String, id: String }

impl Store {
    pub(super) fn manifest_title(&self, id: &str, doc: &mut Document) {
        if let Some(meta) = self.index.get(id).or_else(|| self.trash.get(id).map(|t| &t.meta)).filter(|m| !m.local()) && let Some(title) = &meta.name && doc.title.text != *title {
            doc.title = crate::model::RichText::plain(title);
        }
    }

    pub(super) fn read_manifest(root: &Path) -> Result<Manifest> {
        let path = crate::git::safe_path(root, FILE)?;
        std::fs::read(&path).map_err(anyhow::Error::from).and_then(|b| Manifest::parse(&b))
            .with_context(|| format!("无法载入文档库清单 {}", path.display()))
    }

    /// Publish converted metadata only after the backup and every new body are durable.
    pub(super) fn upgrade_manifest(root: &Path, path: &Path) -> Result<()> {
        let bytes = read_bounded(path, crate::manifest::MAX_BYTES as u64)?;
        let Some(upgrade) = Manifest::upgrade(&bytes)? else { return Ok(()) };
        let upgraded = serde_json::to_vec_pretty(&upgrade.manifest)?;
        Manifest::check_size(upgraded.len())?;
        let backup = crate::git::safe_path(root, ".quiet/manifest-v2.json")?;
        let retry = match std::fs::read(&backup) {
            Ok(previous) => {
                anyhow::ensure!(previous == bytes, "旧清单备份已存在且内容不同");
                true
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => return Err(error.into()),
        };
        let mut pending = vec![];
        for (relative, xml) in upgrade.bodies {
            let body = crate::git::safe_path(root, &relative)?;
            match body.symlink_metadata() {
                Ok(meta) => anyhow::ensure!(retry && meta.is_file() && meta.len() == xml.len() as u64
                    && std::fs::read(&body)? == xml.as_bytes(), "已存在相同 UUID 的文件，未覆盖：{relative}"),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => pending.push((body, xml)),
                Err(error) => return Err(error.into()),
            }
        }
        if !retry { write_atomic(&backup, &bytes)?; }
        if !pending.is_empty() {
            std::fs::create_dir_all(crate::git::safe_path(root, NOTES)?)?;
            for (body, xml) in pending { write_atomic(&body, xml.as_bytes())?; }
            #[cfg(unix)]
            std::fs::File::open(root)?.sync_all()?;
        }
        write_atomic(path, &upgraded)
    }

    pub(super) fn reload_virtual(&mut self) -> Result<()> {
        let path = crate::git::safe_path(&self.root, FILE)?;
        let reading = || format!("无法载入文档库清单 {}", path.display());
        let bytes = std::fs::read(&path).with_context(reading)?;
        let mut cache = self.manifest_cache.borrow_mut();
        // Other instances and external editors can change quiet.json. Compare the
        // current bytes under the write lock before reusing a validated manifest.
        let manifest = if let Some(cached) = cache.as_ref().filter(|cached| cached.bytes == bytes) {
            cached.manifest.clone()
        } else {
            let manifest = Arc::new(Manifest::parse(&bytes).with_context(reading)?);
            *cache = Some(ManifestCache { bytes, manifest: manifest.clone() });
            manifest
        };
        let local = self.read_local();
        let mut index = manifest.index();
        for (id, m) in &mut index { m.opened = local.opened.get(id).copied().unwrap_or(0); }
        for (id, meta) in local.files {
            anyhow::ensure!(!index.contains_key(&id), "本机文件与文档库 UUID 冲突");
            index.insert(id, meta);
        }
        std::fs::create_dir_all(crate::git::safe_path(&self.root, NOTES)?)?;
        self.index = index;
        self.trash = manifest.trash.iter().map(|t| (t.id.clone(), Trashed { meta: Manifest::deleted_meta(t), deleted: t.deleted, root: t.root.clone() })).collect();
        self.manifest = manifest;
        Ok(())
    }

    pub(super) fn virtual_manifest_for(&self, index: &HashMap<String, Meta>, trash: &HashMap<String, Trashed>) -> Manifest {
        let original = &self.manifest;
        let extras: HashMap<_, _> = original.notes.iter().map(|n| (&n.id, &n.extra))
            .chain(original.trash.iter().map(|t| (&t.id, &t.extra))).collect();
        let deleted = trash.iter().map(|(id, t)| Deleted {
            id: id.clone(), title: t.meta.name.clone().unwrap_or_default(),
            filename: Some(format!("{id}.{}", ext_of(&t.meta))), parent: t.meta.parent.clone(),
            created: t.meta.created, modified: t.meta.modified, deleted: t.deleted, root: t.root.clone(),
            options: crate::manifest::Options::of(&t.meta),
            extra: extras.get(id).map(|e| (*e).clone()).unwrap_or_default(),
        });
        original.update(index, deleted)
    }

    pub(super) fn save_virtual(&self) -> Result<()> {
        let manifest = Arc::new(self.virtual_manifest_for(&self.index, &self.trash));
        manifest.validate()?;
        self.write_virtual_manifest(&crate::git::safe_path(&self.root, FILE)?, manifest)?;
        self.save_local(&self.local_state())
    }

    fn write_virtual_manifest(&self, path: &Path, manifest: Arc<Manifest>) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(manifest.as_ref())?;
        Manifest::check_size(bytes.len())?;
        if !std::fs::read(path).is_ok_and(|old| old == bytes) { write_atomic(path, &bytes)?; }
        self.manifest_cache.replace(Some(ManifestCache { bytes, manifest }));
        Ok(())
    }

    pub(super) fn list_virtual(&mut self, locked: bool) -> Vec<Entry> {
        if locked && let Err(error) = self.adopt_virtual_notes() { self.warnings.push(format!("读取正文目录失败：{error}")); }
        let mut out = vec![]; let mut reparsed = false;
        let mut drawings = HashSet::new();
        let mut drawing_parents = HashSet::new();
        let mut ids: Vec<_> = self.index.keys().cloned().collect(); ids.sort();
        for id in ids {
            let meta = self.index[&id].clone();
            let path = self.path(&id);
            let stamp = std::fs::metadata(&path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
            let parsed = self.parsed.get(&id).filter(|c| stamp == Some((c.0, c.1))).map(|c| c.2.clone())
                .or_else(|| std::fs::read_to_string(&path).ok().and_then(|text| {
                    let parsed = if meta.markdown && (crate::markdown::is_excalidraw_path(&path) || crate::markdown::is_obsidian_drawing(&text)) {
                        Parsed { drawing: true, ..Default::default() }
                    } else {
                        let doc = self.parse_doc(&id, &text).ok()?;
                        Parsed { title: doc.title.text.clone(), icon: doc.icon.clone(), body: doc.plain_text().into(), reminders: doc.reminders(), links: doc.doc_links(), drawing: false }
                    };
                    if let Some((time, len)) = stamp { self.parsed.insert(id.clone(), (time, len, parsed.clone())); reparsed = true; }
                    Some(parsed)
                })).unwrap_or_default();
            if parsed.drawing {
                if let Some(parent) = meta.parent { drawing_parents.insert(parent); }
                drawings.insert(id);
                continue;
            }
            if meta.local() && stamp.is_none() { continue }
            let title = if meta.local() { self.markdown_title(&id) } else { meta.name.clone().unwrap_or(parsed.title) };
            out.push(Entry { id, meta, title, icon: parsed.icon, body: parsed.body, reminders: parsed.reminders, links: parsed.links });
        }
        let cached = self.parsed.len();
        let seen: HashSet<_> = out.iter().map(|e| e.id.as_str()).chain(drawings.iter().map(String::as_str)).collect();
        self.parsed.retain(|id, _| seen.contains(id.as_str()));
        if reparsed || self.parsed.len() != cached { let _ = self.save_parsed(); }
        let visible_parents: HashSet<_> = out.iter().filter_map(|e| e.meta.parent.clone()).collect();
        out.retain(|e| !drawing_parents.contains(&e.id) || !e.title.eq_ignore_ascii_case("Excalidraw")
            || !e.body.trim().is_empty() || visible_parents.contains(&e.id)
            || !self.load(&e.id).is_ok_and(|doc| doc.icon.is_none() && doc.cover.is_none() && doc.blocks.iter().all(|b| {
                matches!(b.kind, crate::model::BlockKind::Text) && b.text.is_empty() && b.children.is_empty()
            })));
        out
    }

    fn adopt_virtual_notes(&mut self) -> Result<()> {
        let journal = crate::git::safe_path(&self.root, ".quiet/adoption.json")?;
        if journal.exists() {
            let pending: Adoption = serde_json::from_slice(&std::fs::read(&journal)?)?;
            let source = crate::git::safe_path(&self.root, &pending.source)?;
            let destination = crate::git::safe_path(&self.root, &pending.destination)?;
            anyhow::ensure!(source.parent() == Some(self.root.join(NOTES).as_path()) && destination.parent() == source.parent(), "自动收录记录中的路径无效");
            let committed = self.index.get(&pending.id).or_else(|| self.trash.get(&pending.id).map(|t| &t.meta)).is_some_and(|m| m.rel == pending.destination);
            if !committed {
                if destination.exists() {
                    anyhow::ensure!(!source.exists(), "自动收录的原文件已存在，无法恢复：{}", source.display());
                    std::fs::rename(&destination, &source)?;
                    #[cfg(unix)]
                    std::fs::File::open(self.root.join(NOTES))?.sync_all()?;
                } else { anyhow::ensure!(source.exists(), "自动收录的正文文件不存在"); }
            }
            std::fs::remove_file(&journal)?;
        }
        let mut known: HashSet<_> = self.index.values().filter(|m| !m.local()).map(|m| m.rel.clone())
            .chain(self.manifest.trash.iter().filter_map(|t| t.body_rel())).collect();
        for entry in std::fs::read_dir(self.root.join(NOTES))? {
            let entry = entry?;
            anyhow::ensure!(!entry.file_type()?.is_symlink(), "正文文件不能使用符号链接");
            if !entry.file_type()?.is_file() { continue }
            let name = entry.file_name().into_string().map_err(|_| anyhow::anyhow!("正文文件名不是 UTF-8"))?;
            let markdown = match entry.path().extension().and_then(|s| s.to_str()) { Some("md") => true, Some("xml") => false, _ => continue };
            if known.contains(&format!("{NOTES}/{name}")) { continue }
            let stem = Path::new(&name).file_stem().unwrap().to_string_lossy().into_owned();
            let id = uuid::Uuid::parse_str(&stem).map(|u| u.to_string()).unwrap_or_else(|_| uuid::Uuid::new_v4().to_string());
            anyhow::ensure!(!self.index.contains_key(&id) && !self.trash.contains_key(&id), "正文 UUID 冲突，未覆盖：{id}");
            let text = std::fs::read_to_string(entry.path())?;
            if markdown && (crate::markdown::is_excalidraw_path(&entry.path()) || crate::markdown::is_obsidian_drawing(&text)) { continue }
            let title = if markdown { stem } else { docxml::parse(&text)?.title.text };
            let rel = format!("{NOTES}/{id}.{}", if markdown { "md" } else { "xml" });
            if rel != format!("{NOTES}/{name}") {
                let to = self.uuid_rel(NOTES, &id, if markdown { "md" } else { "xml" })?;
                let pending = Adoption { source: format!("{NOTES}/{name}"), destination: rel.clone(), id: id.clone() };
                std::fs::create_dir_all(journal.parent().context("自动收录记录目录不存在")?)?;
                write_atomic(&journal, &serde_json::to_vec(&pending)?)?;
                std::fs::rename(entry.path(), self.abs(&to))?;
                #[cfg(unix)]
                std::fs::File::open(self.root.join(NOTES))?.sync_all()?;
            }
            let t = now();
            let mut index = self.index.clone();
            known.insert(rel.clone());
            index.insert(id, Meta { created: t, modified: t, name: Some(title), rel, markdown, ..Default::default() });
            self.commit_virtual_metadata(index, self.trash.clone())?;
            if journal.exists() { std::fs::remove_file(&journal)?; }
        }
        Ok(())
    }

    pub(super) fn check_body(&self, meta: &Meta) -> Result<()> {
        anyhow::ensure!(crate::git::safe_path(&self.root, &meta.rel)?.is_file(), "正文文件不存在：{}", meta.rel);
        Ok(())
    }

    pub(super) fn trash_virtual(&mut self, items: &[(String, Option<String>)]) -> Result<()> {
        let mut index = self.index.clone(); let mut trash = self.trash.clone(); let mut before = vec![];
        let deleted = now();
        for (id, root) in items {
            let meta = index.remove(id).context("文档不存在")?;
            self.check_body(&meta)?;
            before.push((id.clone(), self.file_state(id)));
            anyhow::ensure!(!trash.contains_key(id), "回收站 UUID 冲突，未覆盖");
            trash.insert(id.clone(), Trashed { meta, deleted, root: root.clone() });
        }
        self.commit_virtual_metadata(index, trash)?;
        for (id, state) in before {
            self.forget_loaded(&id);
            crate::versions::move_to_trash(&self.history_base(), &id);
            self.record_file_change(&id, state);
        }
        Ok(())
    }

    pub(super) fn commit_virtual_metadata(&mut self, index: HashMap<String, Meta>, trash: HashMap<String, Trashed>) -> Result<()> {
        self.sync_batch_dirs()?;
        let after = Arc::new(self.virtual_manifest_for(&index, &trash)); after.validate()?;
        if let Err(error) = self.write_virtual_manifest(&crate::git::safe_path(&self.root, FILE)?, after.clone()) {
            let committed = std::fs::read(self.root.join(FILE)).is_ok_and(|b| Manifest::parse(&b).is_ok_and(|m| m == *after));
            if !committed { return Err(error) }
        }
        self.index = index; self.trash = trash; self.manifest = after;
        self.batch.index.set(false);
        if let Err(error) = self.save_local(&self.local_state()) { self.warnings.push(format!("无法保存本机状态：{error}")); }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn previously_imported_excalidraw_sources_remain_available_only_as_embeds() {
        let root = std::env::temp_dir().join(format!("quiet-embedded-drawing-{}", uuid::Uuid::new_v4()));
        let mut store = Store::open_at(root.clone()).unwrap();
        let folder = store.create_from_in(&Document { title: crate::model::RichText::plain("Excalidraw"), ..Default::default() }, None).unwrap();
        let source = crate::markdown::parse_file("source", "Sketch.excalidraw", None);
        let source_id = store.create_markdown_in(&source, "---\nexcalidraw-plugin: parsed\n---\n\n", Some(&folder)).unwrap();
        let note = crate::markdown::parse_file("![[Excalidraw/Sketch.excalidraw]]", "Note", None);
        let note_id = store.create_markdown(&note, "").unwrap();
        let manifest = std::fs::read(root.join(FILE)).unwrap();
        let source_path = store.path(&source_id);
        let before = std::fs::read(&source_path).unwrap();
        drop(store);
        for _ in 0..2 {
            let mut reopened = Store::open_at(root.clone()).unwrap();
            let listed = reopened.list();
            assert_eq!(listed.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), [note_id.as_str()]);
            assert!(reopened.load(&source_id).is_err());
            let loaded = reopened.load(&note_id).unwrap();
            assert!(matches!(&loaded.blocks[0].kind, crate::model::BlockKind::Drawing(d) if d.source == format!("Notes/{source_id}.md")));
        }
        assert_eq!(std::fs::read(&source_path).unwrap(), before);
        assert_eq!(std::fs::read(root.join(FILE)).unwrap(), manifest);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn interrupted_adoption_restores_original_markdown_title() {
        let root = std::env::temp_dir().join(format!("quiet-adoption-{}", uuid::Uuid::new_v4()));
        let mut store = Store::open_at(root.clone()).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let source = "Notes/Original title.md".to_string();
        let destination = format!("Notes/{id}.md");
        std::fs::write(root.join(&source), "Some text").unwrap();
        let journal = root.join(".quiet/adoption.json");
        std::fs::create_dir_all(journal.parent().unwrap()).unwrap();
        write_atomic(&journal, &serde_json::to_vec(&Adoption { source: source.clone(), destination: destination.clone(), id }).unwrap()).unwrap();
        std::fs::rename(root.join(&source), root.join(&destination)).unwrap();
        let entries = store.list();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].title, "Original title");
        assert!(!journal.exists());
        assert!(!root.join(source).exists());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn failed_adoption_manifest_write_keeps_markdown_title() {
        let root = std::env::temp_dir().join(format!("quiet-adoption-failure-{}", uuid::Uuid::new_v4()));
        let mut store = Store::open_at(root.clone()).unwrap();
        std::fs::write(root.join("Notes/Original title.md"), "Some text").unwrap();
        let manifest = root.join(FILE); let saved = root.join("saved-manifest.json");
        std::fs::rename(&manifest, &saved).unwrap(); std::fs::create_dir(&manifest).unwrap();
        assert!(store.adopt_virtual_notes().is_err());
        std::fs::remove_dir(&manifest).unwrap(); std::fs::rename(&saved, &manifest).unwrap();
        let entries = store.list();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].title, "Original title");
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn failed_manifest_publish_preserves_bodies_and_trash_state() {
        for restoring in [false, true] {
            let root = std::env::temp_dir().join(format!("quiet-trash-metadata-{}", uuid::Uuid::new_v4()));
            let mut store = Store::open_at(root.clone()).unwrap(); let id = store.create_from(&Document::default()).unwrap();
            let path = store.path(&id); let body = std::fs::read(&path).unwrap(); let stamp = std::fs::metadata(&path).unwrap().modified().unwrap();
            if restoring { store.delete(&id).unwrap(); }
            let file = root.join(FILE); let saved = root.join("saved-manifest.json");
            let bytes = std::fs::read(&file).unwrap();
            // Block the replacement after the store has read the current manifest.
            std::fs::rename(&file, &saved).unwrap(); std::fs::create_dir(&file).unwrap();
            let result = if restoring { store.restore_under_lock(&id).map(|_| ()) } else { store.trash_virtual(&[(id.clone(), None)]) };
            assert!(result.is_err()); assert_eq!(store.trash.contains_key(&id), restoring); assert_eq!(store.index.contains_key(&id), !restoring);
            assert_eq!(std::fs::read(&saved).unwrap(), bytes); assert!(file.is_dir());
            assert_eq!(std::fs::read(&path).unwrap(), body); assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), stamp);
            std::fs::remove_dir(&file).unwrap(); std::fs::rename(&saved, &file).unwrap();
            let mut reopened = Store::open_at(root.clone()).unwrap();
            assert_eq!(reopened.list_trash().len(), usize::from(restoring)); assert_eq!(reopened.list().len(), usize::from(!restoring));
            std::fs::remove_dir_all(root).unwrap();
        }
    }
}
