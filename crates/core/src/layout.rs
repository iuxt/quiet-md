//! Relative links and directory scans.

use super::*;

/// The folder part of a relative path ("" at the top).
pub(super) fn parent_rel(rel: &str) -> &str { rel.rsplit_once('/').map_or("", |(d, _)| d) }
/// A file name without its extension.
pub(super) fn stem_of(name: &str) -> &str { name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).map_or(name, |(s, _)| s) }
pub(super) fn join_rel(dir: &str, name: &str) -> String { if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") } }

/// `to` (relative to the library) as written in a file in folder `from`.
pub fn relative(from: &str, to: &str) -> String {
    let a: Vec<&str> = from.split('/').filter(|s| !s.is_empty()).collect();
    let b: Vec<&str> = to.split('/').filter(|s| !s.is_empty()).collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<&str> = std::iter::repeat_n("..", a.len() - common).collect();
    parts.extend(&b[common..]);
    parts.join("/")
}

/// A link written in a file in folder `from`, relative to the library;
/// `None` when it is not a relative path or leaves the library.
pub fn resolve(from: &str, href: &str) -> Option<String> {
    resolve_path(from, href.split(['#', '?']).next().unwrap_or(""))
}

pub(crate) fn resolve_path(from: &str, href: &str) -> Option<String> {
    if href.is_empty() || href.starts_with('/') || href.starts_with('\\') || href.contains("://") || href.starts_with('#') { return None; }
    let mut parts: Vec<&str> = from.split('/').filter(|s| !s.is_empty()).collect();
    for p in href.split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." => { parts.pop()?; }
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// What a scan found: the folders and documents, relative to the library.
#[derive(Default)]
pub(super) struct Scan {
    pub dirs: Vec<String>,
    pub docs: Vec<String>,
    /// iCloud placeholders (`.<name>.icloud`), by the path the file will have.
    pub pending: Vec<String>,
}

/// Walk the library: `.md` and `.xml` files and the folders holding them;
/// Skip hidden entries.
pub(super) fn scan(root: &Path) -> Scan {
    fn walk(root: &Path, rel: &str, out: &mut Scan) {
        let Ok(rd) = std::fs::read_dir(if rel.is_empty() { root.to_path_buf() } else { root.join(rel) }) else { return };
        for e in rd {
            let Ok(e) = e else { continue };
            let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
            if let Some(real) = name.strip_prefix('.').and_then(|n| n.strip_suffix(".icloud")) {
                if real.ends_with(".md") || real.ends_with(".xml") { out.pending.push(join_rel(rel, real)); }
                continue;
            }
            if name.starts_with('.') { continue; }
            let Ok(kind) = e.file_type() else { continue };
            // Symbolic links are not followed: a link to a parent would never end.
            let dir = kind.is_dir();
            let child = join_rel(rel, &name);
            if dir { out.dirs.push(child.clone()); walk(root, &child, out); }
            else if kind.is_file() && (name.ends_with(".md") || name.ends_with(".xml")) && !stem_of(&name).is_empty() { out.docs.push(child); }
        }
    }
    let mut out = Scan::default();
    walk(root, "", &mut out);
    out
}

/// Ask iCloud to download a placeholder, once per run.
pub(super) fn download(path: &Path) {
    static ASKED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let mut asked = ASKED.lock().unwrap();
    if asked.iter().any(|p| p == path) { return; }
    asked.push(path.to_path_buf());
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("/usr/bin/brctl").arg("download").arg(path).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
}

/// The iCloud placeholder that stands for `path` while it is not downloaded.
pub(super) fn placeholder(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    Some(path.with_file_name(format!(".{name}.icloud")))
}

/// Visit every inline object of a document, titles of tables' cells included.
pub(super) fn each_inline(doc: &mut Document, f: &mut dyn FnMut(&mut crate::model::Inline)) {
    fn walk(blocks: &mut [crate::model::Block], f: &mut dyn FnMut(&mut crate::model::Inline)) {
        for b in blocks {
            for r in &mut b.text.runs { if let Some(i) = r.marks.inline.as_mut() { f(i); } }
            walk(&mut b.children, f);
            if let crate::model::BlockKind::Table(t) = &mut b.kind {
                for row in &mut t.rows { for cell in row { walk(&mut cell.blocks, f); } }
            }
        }
    }
    walk(&mut doc.blocks, f);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths() {
        assert_eq!(relative("", "a.xml"), "a.xml");
        assert_eq!(relative("工作", "工作/周报.xml"), "周报.xml");
        assert_eq!(relative("工作/子", "随手记.md"), "../../随手记.md");
        assert_eq!(relative("工作/子", "工作/其他/b.xml"), "../其他/b.xml");
        for (from, to) in [("", "a/b.xml"), ("a/b", "a/c/d.xml"), ("x", "y.md")] {
            assert_eq!(resolve(from, &relative(from, to)).as_deref(), Some(to));
        }
        assert_eq!(resolve("", "../a.xml"), None);
        assert_eq!(resolve("a", "https://x/y"), None);
        assert_eq!(resolve("a", "./b/../c.xml#x"), Some("a/c.xml".into()));
    }
}
