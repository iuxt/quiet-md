//! Dropping onto the sidebar's 我的文档: files from the Finder are imported
//! under the document at the pointer (between rows: the indicated slot; elsewhere:
//! the top).
use crate::app::Workspace;
use crate::settings::tr;
use gpui::*;
use std::path::PathBuf;

/// Where a drop on the sidebar lands: in `parent` (None: the top of 我的文档),
/// before `before` when it opens a slot between rows (index, depth), or last
/// under a document row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SidebarDropAt { pub parent: Option<String>, pub slot: Option<(usize, usize)>, pub before: Option<String> }

impl SidebarDropAt {
    /// The top of 我的文档 with no tree shown to open a slot in.
    pub(crate) fn top() -> Self { Self { parent: None, slot: None, before: None } }
}

fn importable(p: &std::path::Path) -> bool {
    p.is_dir() || crate::transfer::is_markdown_path(p) || p.extension().is_some_and(|x| x.eq_ignore_ascii_case("xml"))
}

impl Workspace {
    /// Something dragged over the sidebar at `at`: where it would land
    /// (a root drop has no parent).
    pub(crate) fn sidebar_drop_at(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let target = if self.view == crate::app::View::Settings || self.view == crate::app::View::Trash { None } else { self.sidebar_target(at) };
        if target != self.sidebar_drop {
            if let Some(f) = target.as_ref().filter(|t| t.slot.is_none()).and_then(|t| t.parent.as_ref()) { self.folder_drag.kick(f, 3.2); }
            self.sidebar_drop = target;
            cx.notify();
        }
        // Over the sidebar, the page's own drop veil steps back.
        if self.sidebar_drop.is_some() && let Some(d) = self.home.file_drop.as_mut() { d.leave(); cx.notify(); }
        self.sidebar_drop.is_some()
    }

    /// Files from the Finder let go over the sidebar.
    pub(crate) fn sidebar_files_dropped(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(target) = self.sidebar_drop.take() else { return };
        let (dirs, files): (Vec<_>, Vec<_>) = paths.into_iter().filter(|p| importable(p)).partition(|p| p.is_dir());
        if dirs.is_empty() && files.is_empty() {
            self.show_toast_kind(crate::ui::ToastKind::Error, tr("这些文件不能导入：支持 Markdown、DocxXML 文件和文件夹", "These files can't be imported: Markdown, DocxXML files and folders are supported"), cx);
            cx.notify();
            return;
        }
        self.ask_import(dirs.into_iter().chain(files).collect(), target, cx);
    }

    /// 是否导入: asked before anything from outside comes into the library.
    fn ask_import(&mut self, paths: Vec<PathBuf>, target: SidebarDropAt, cx: &mut Context<Self>) {
        self.row_menu = None;
        self.confirm = Some(crate::app::Confirm::Import { paths, target });
        cx.notify();
    }

    /// The place a drop goes, for the dialog and the toast.
    pub(crate) fn drop_place(&self, target: &SidebarDropAt) -> String {
        target.parent.as_ref().and_then(|t| self.entries.iter().find(|e| &e.id == t)).map(|e| crate::settings::display_title(&e.title))
            .unwrap_or_else(|| tr("我的文档", "My documents").to_string())
    }

    /// 导入 confirmed: bring it in where it was dropped.
    pub(crate) fn import_dropped(&mut self, paths: Vec<PathBuf>, target: SidebarDropAt, window: &mut Window, cx: &mut Context<Self>) {
        let parent = target.parent.clone();
        self.landed_in(parent.as_deref());
        // Into the slot it showed: what came in at this level goes before the row below it.
        self.import_paths_then(&paths, parent, false, Some(Box::new(move |w, ids| w.place_dropped(ids, &target))), window, cx);
        cx.notify();
    }

    /// Put what a drop brought in into the slot it showed (drop on a document row: keep the imported order).
    fn place_dropped(&mut self, ids: &[String], target: &SidebarDropAt) {
        let journal = self.store.track_file_changes();
        if target.slot.is_some() {
            for id in ids { let _ = self.store.with(|s| s.move_in_tree(id, target.parent.as_deref(), target.before.as_deref())); }
        }
        self.entries = self.store.list();
        self.sort();
        // Part of the import: undo checks every place it recorded.
        self.amend_file_record(ids, journal.take());
    }

    /// The receiving document expands and bounces.
    fn landed_in(&mut self, folder: Option<&str>) {
        if let Some(f) = folder { self.expanded.insert(f.to_string()); self.folder_drag.kick(f, 4.5); }
        self.folded[1] = false;
    }

    /// Nothing is being dragged any more: forget the drop target.
    pub(crate) fn settle_sidebar_drop(&mut self, cx: &App) {
        if self.sidebar_drop.is_some() && !cx.has_active_drag() && !crate::devtools::file_drag() { self.sidebar_drop = None; }
    }

    /// The 我的文档 heading while a drop would land at the top.
    pub(crate) fn sidebar_drop_top(&self) -> bool { self.sidebar_drop.as_ref().is_some_and(|t| t.parent.is_none() && t.slot.is_none()) }

    /// The sidebar list's external file drop handlers.
    pub(crate) fn sidebar_drop_zone(&self, list: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        list.on_drag_move(cx.listener(|w, ev: &DragMoveEvent<ExternalPaths>, _, cx| {
                let at = ev.event.position;
                if ev.bounds.contains(&at) { w.sidebar_drop_at(at, cx); } else if w.sidebar_drop.take().is_some() { cx.notify(); }
            }))
            // Where it is let go decides, not the last move heard.
            .on_drop(cx.listener(|w, paths: &ExternalPaths, window, cx| { w.sidebar_drop_at(window.mouse_position(), cx); w.sidebar_files_dropped(paths.paths().to_vec(), cx) }))
    }
}
