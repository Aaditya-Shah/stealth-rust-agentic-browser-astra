//! Tab / group model. Pure data: no webview handling here (see `content.rs`).
//!
//! The serialized shapes (`TabInfo`, `GroupInfo`, `StateInfo`) match docs/PROTOCOL.md exactly.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use serde::Serialize;
use wry::WebView;

pub type TabId = u64;
pub type GroupId = u64;

pub const NEWTAB_URL: &str = "aster://newtab";
const CLOSED_STACK_MAX: usize = 25;

/// `Tab` as sent to the UI.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TabInfo {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub loading: bool,
    pub pinned: bool,
    pub group: Option<GroupId>,
    pub sleeping: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub blocked: u64,
    pub theme_color: Option<String>,
    pub zoom: f64,
    pub secure: bool,
    pub audible: bool,
    pub muted: bool,
}

/// `Group` as sent to the UI.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GroupInfo {
    pub id: GroupId,
    pub name: String,
    pub color: String,
    pub collapsed: bool,
    /// The workspace this group belongs to (feature #52).
    pub workspace: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryInfo {
    pub awake_tabs: usize,
    pub sleeping_tabs: usize,
}

/// `State` as sent to the UI. Borrows from the model to avoid cloning every tab.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StateInfo<'a> {
    pub tabs: Vec<&'a TabInfo>,
    pub groups: &'a [GroupInfo],
    pub active_id: Option<TabId>,
    pub active_workspace: Option<String>,
    pub focus_mode: bool,
    pub is_maximized: bool,
    pub platform: &'static str,
    pub memory: MemoryInfo,
}

/// One tab: protocol data + runtime data.
pub struct Tab {
    pub info: TabInfo,
    /// The content webview, when awake and showing a web page.
    pub webview: Option<WebView>,
    /// Incremented every time a webview is created/destroyed for this tab, so events queued by
    /// an old webview are recognised and dropped.
    pub generation: u32,
    pub last_active: Instant,
    /// The user changed zoom for this tab (default-zoom changes don't override it).
    pub custom_zoom: bool,
    pub reader_mode: bool,
    /// Host of the page shown (first party for the tracker blocker; shared with the webview's
    /// request handlers).
    pub page_host: Rc<RefCell<String>>,
    /// Internal page (e.g. aster://newtab) the tab showed before its first web page, so Back
    /// can return to it (internal pages have no engine history).
    pub prev_internal: Option<String>,
    /// What the tab showed before the navigation in flight, restored if that navigation turns
    /// out to be a download or is abandoned (the engine then stays on the previous page).
    pub pending_revert: Option<PageSnapshot>,
}

/// The page-derived part of a tab (address, title, icon, tint) at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct PageSnapshot {
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub theme_color: Option<String>,
}

impl Tab {
    pub fn new(id: TabId, url: &str, zoom: f64) -> Tab {
        Tab {
            info: TabInfo {
                id,
                url: url.to_string(),
                title: initial_title(url),
                favicon: None,
                loading: false,
                pinned: false,
                group: None,
                sleeping: false,
                can_go_back: false,
                can_go_forward: false,
                blocked: 0,
                theme_color: None,
                zoom,
                secure: is_secure(url),
                audible: false,
                muted: false,
            },
            webview: None,
            generation: 0,
            last_active: Instant::now(),
            custom_zoom: false,
            reader_mode: false,
            page_host: Rc::new(RefCell::new(host_of(url).unwrap_or_default())),
            prev_internal: None,
            pending_revert: None,
        }
    }

    pub fn id(&self) -> TabId {
        self.info.id
    }

    pub fn is_internal(&self) -> bool {
        is_internal_url(&self.info.url)
    }

    pub fn is_awake(&self) -> bool {
        self.webview.is_some()
    }

    /// Sets a new URL and resets page-derived metadata.
    pub fn set_url(&mut self, url: &str) {
        if self.info.url == url {
            return;
        }
        let origin_changed = origin_of(&self.info.url) != origin_of(url);
        *self.page_host.borrow_mut() = host_of(url).unwrap_or_default();
        self.info.url = url.to_string();
        self.info.secure = is_secure(url);
        if origin_changed {
            self.info.favicon = None;
            self.info.theme_color = None;
            self.info.title = initial_title(url);
        }
        if is_internal_url(url) {
            self.info.title = initial_title(url);
            self.info.loading = false;
            self.info.can_go_back = false;
            self.info.can_go_forward = false;
            self.info.blocked = 0;
            self.info.audible = false;
            self.info.favicon = None;
            self.info.theme_color = None;
        }
    }

    pub fn snapshot(&self) -> PageSnapshot {
        PageSnapshot {
            url: self.info.url.clone(),
            title: self.info.title.clone(),
            favicon: self.info.favicon.clone(),
            theme_color: self.info.theme_color.clone(),
        }
    }

    /// Shows `snap` again (the page it describes is still the one loaded in the engine).
    pub fn restore(&mut self, snap: PageSnapshot) {
        self.set_url(&snap.url);
        self.info.title = snap.title;
        self.info.favicon = snap.favicon;
        self.info.theme_color = snap.theme_color;
        self.info.loading = false;
    }

    /// Recomputes `sleeping` from the runtime state.
    pub fn refresh_sleeping(&mut self) {
        self.info.sleeping = !self.is_internal() && self.webview.is_none();
        if self.info.sleeping {
            self.info.loading = false;
            self.info.audible = false;
        }
    }
}

/// A recently closed tab, for reopenClosedTab.
#[derive(Debug, Clone)]
pub struct ClosedTab {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub group: Option<GroupId>,
    pub index: usize,
}

/// All tabs and groups of the window, in display order.
pub struct TabModel {
    pub tabs: Vec<Tab>,
    pub groups: Vec<GroupInfo>,
    pub active: Option<TabId>,
    pub closed: Vec<ClosedTab>,
    /// The id of the workspace whose tabs/groups are currently loaded (feature #52).
    pub workspace: Option<String>,
    next_tab_id: TabId,
    next_group_id: GroupId,
}

impl Default for TabModel {
    fn default() -> Self {
        Self::new()
    }
}

impl TabModel {
    pub fn new() -> Self {
        TabModel {
            tabs: Vec::new(),
            groups: Vec::new(),
            active: None,
            closed: Vec::new(),
            workspace: None,
            next_tab_id: 1,
            next_group_id: 1,
        }
    }

    pub fn alloc_tab_id(&mut self) -> TabId {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        id
    }

    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.info.id == id)
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.info.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.info.id == id)
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.active.and_then(|id| self.get(id))
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        let id = self.active?;
        self.get_mut(id)
    }

    /// The id of the workspace whose tabs/groups are currently loaded.
    pub fn workspace(&self) -> Option<&str> {
        self.workspace.as_deref()
    }

    /// Sets the current workspace id. Callers are responsible for saving/loading the
    /// workspace's tabs around a switch (session persistence).
    pub fn set_workspace(&mut self, id: &str) {
        self.workspace = Some(id.to_string());
    }

    /// Inserts a tab. Pinned tabs stay before unpinned ones. Returns the index.
    pub fn insert(&mut self, tab: Tab, index: Option<usize>) -> usize {
        let pinned_count = self.tabs.iter().filter(|t| t.info.pinned).count();
        let mut idx = index.unwrap_or(self.tabs.len()).min(self.tabs.len());
        if tab.info.pinned {
            idx = idx.min(pinned_count);
        } else {
            idx = idx.max(pinned_count);
        }
        self.tabs.insert(idx, tab);
        idx
    }

    /// Removes a tab, pushes it to the closed stack (web pages and internal pages alike, except
    /// blank new-tab pages) and picks the next active tab if needed. Returns the removed tab so
    /// the caller can drop its webview.
    pub fn remove(&mut self, id: TabId) -> Option<Tab> {
        let idx = self.index_of(id)?;
        let tab = self.tabs.remove(idx);
        if tab.info.url != NEWTAB_URL {
            self.closed.push(ClosedTab {
                url: tab.info.url.clone(),
                title: tab.info.title.clone(),
                pinned: tab.info.pinned,
                group: tab.info.group,
                index: idx,
            });
            if self.closed.len() > CLOSED_STACK_MAX {
                self.closed.remove(0);
            }
        }
        if self.active == Some(id) {
            // Prefer the tab that now sits at the same index (the right neighbour), else the left.
            let next = self
                .tabs
                .get(idx)
                .or_else(|| idx.checked_sub(1).and_then(|i| self.tabs.get(i)))
                .map(|t| t.info.id);
            self.active = next;
        }
        Some(tab)
    }

    /// Moves a tab to `index` (in the full array), keeping pinned tabs first.
    pub fn move_tab(&mut self, id: TabId, index: usize) -> bool {
        let Some(from) = self.index_of(id) else { return false };
        let tab = self.tabs.remove(from);
        self.insert(tab, Some(index));
        true
    }

    pub fn set_pinned(&mut self, id: TabId, pinned: bool) -> bool {
        let Some(from) = self.index_of(id) else { return false };
        if self.tabs[from].info.pinned == pinned {
            return false;
        }
        let mut tab = self.tabs.remove(from);
        tab.info.pinned = pinned;
        if pinned {
            // Pinned tabs live in their own strip, outside any group (the caller prunes the
            // group if it became empty).
            tab.info.group = None;
        }
        // Pinning moves to the end of the pinned block; unpinning to the start of the rest.
        let pinned_count = self.tabs.iter().filter(|t| t.info.pinned).count();
        self.insert(tab, Some(pinned_count));
        true
    }

    // ---- groups ----

    pub fn create_group(&mut self, name: String, color: String) -> GroupId {
        let id = self.next_group_id;
        self.next_group_id += 1;
        self.groups.push(GroupInfo {
            id,
            name,
            color,
            collapsed: false,
            workspace: self.workspace.clone(),
        });
        id
    }

    /// Restores a group with a known id (session restore).
    pub fn restore_group(&mut self, group: GroupInfo) {
        self.next_group_id = self.next_group_id.max(group.id + 1);
        self.groups.push(group);
    }

    pub fn group_mut(&mut self, id: GroupId) -> Option<&mut GroupInfo> {
        self.groups.iter_mut().find(|g| g.id == id)
    }

    pub fn has_group(&self, id: GroupId) -> bool {
        self.groups.iter().any(|g| g.id == id)
    }

    pub fn remove_group(&mut self, id: GroupId) -> bool {
        let before = self.groups.len();
        self.groups.retain(|g| g.id != id);
        for t in &mut self.tabs {
            if t.info.group == Some(id) {
                t.info.group = None;
            }
        }
        before != self.groups.len()
    }

    /// Drops groups that no longer contain any tab.
    pub fn prune_empty_groups(&mut self) {
        let tabs = &self.tabs;
        self.groups.retain(|g| tabs.iter().any(|t| t.info.group == Some(g.id)));
    }

    // ---- stats ----

    pub fn memory(&self) -> MemoryInfo {
        let awake = self.tabs.iter().filter(|t| t.webview.is_some()).count();
        let sleeping = self.tabs.iter().filter(|t| t.info.sleeping).count();
        MemoryInfo { awake_tabs: awake, sleeping_tabs: sleeping }
    }
}

pub fn is_internal_url(url: &str) -> bool {
    url.starts_with("aster:")
}

pub fn is_secure(url: &str) -> bool {
    url.starts_with("https://") || is_internal_url(url)
}

/// `scheme://host:port` of a URL, or the whole string for opaque URLs.
pub fn origin_of(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(u) => u.origin().ascii_serialization(),
        Err(_) => url.to_string(),
    }
}

pub fn host_of(url: &str) -> Option<String> {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
}

/// A readable title before the page reports one.
pub fn initial_title(url: &str) -> String {
    if let Some(page) = url.strip_prefix("aster://") {
        let page = page.split(['/', '?', '#']).next().unwrap_or("");
        return match page {
            "newtab" | "" => "New Tab".into(),
            "settings" => "Settings".into(),
            "history" => "History".into(),
            "bookmarks" => "Bookmarks".into(),
            "downloads" => "Downloads".into(),
            "extensions" => "Extensions".into(),
            "about" => "About Aster".into(),
            other => {
                let mut c = other.chars();
                match c.next() {
                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    None => "Aster".into(),
                }
            }
        };
    }
    host_of(url)
        .map(|h| h.strip_prefix("www.").map(str::to_string).unwrap_or(h))
        .unwrap_or_else(|| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model_with(urls: &[&str]) -> TabModel {
        let mut m = TabModel::new();
        for u in urls {
            let id = m.alloc_tab_id();
            m.insert(Tab::new(id, u, 1.0), None);
        }
        m.active = m.tabs.first().map(|t| t.id());
        m
    }

    #[test]
    fn remove_picks_neighbour_and_records_closed() {
        let mut m = model_with(&["https://a/", "https://b/", "https://c/"]);
        m.active = Some(2);
        m.remove(2);
        assert_eq!(m.active, Some(3));
        assert_eq!(m.closed.last().unwrap().url, "https://b/");
        m.active = Some(3);
        m.remove(3);
        assert_eq!(m.active, Some(1));
        for _ in 0..40 {
            let id = m.alloc_tab_id();
            m.insert(Tab::new(id, "https://x/", 1.0), None);
            m.remove(id);
        }
        assert_eq!(m.closed.len(), CLOSED_STACK_MAX);
    }

    #[test]
    fn pinned_tabs_stay_first() {
        let mut m = model_with(&["https://a/", "https://b/", "https://c/"]);
        m.set_pinned(3, true);
        assert_eq!(m.tabs[0].id(), 3);
        m.move_tab(3, 2);
        assert_eq!(m.tabs[0].id(), 3);
        m.move_tab(1, 0);
        assert_eq!(m.tabs[1].id(), 1);
        m.set_pinned(3, false);
        assert_eq!(m.tabs[0].id(), 3);
    }

    #[test]
    fn move_index_is_final_position_after_removal() {
        // The UI computes `index` in the tabs array without the moved tab.
        let mut m = model_with(&["https://a/", "https://b/", "https://c/", "https://d/"]);
        m.move_tab(1, 2);
        assert_eq!(m.tabs.iter().map(|t| t.id()).collect::<Vec<_>>(), [2, 3, 1, 4]);
        m.move_tab(4, 0);
        assert_eq!(m.tabs.iter().map(|t| t.id()).collect::<Vec<_>>(), [4, 2, 3, 1]);
        m.move_tab(4, 3);
        assert_eq!(m.tabs.iter().map(|t| t.id()).collect::<Vec<_>>(), [2, 3, 1, 4]);
    }

    #[test]
    fn pinning_leaves_the_group() {
        let mut m = model_with(&["https://a/", "https://b/"]);
        let g = m.create_group(String::new(), "blue".into());
        m.get_mut(2).unwrap().info.group = Some(g);
        // UI drop sequence: pinTab, then moveTab.
        m.set_pinned(2, true);
        assert_eq!(m.get(2).unwrap().info.group, None);
        m.move_tab(2, 0);
        assert_eq!(m.tabs[0].id(), 2);
        m.prune_empty_groups();
        assert!(!m.has_group(g));
    }

    #[test]
    fn titles_and_flags() {
        assert_eq!(initial_title("aster://newtab"), "New Tab");
        assert_eq!(initial_title("https://www.example.com/x"), "example.com");
        assert!(is_secure("https://a"));
        assert!(!is_secure("http://a"));
        let mut t = Tab::new(1, "https://a.com/x", 1.0);
        t.info.favicon = Some("https://a.com/f.ico".into());
        t.set_url("https://a.com/y");
        assert!(t.info.favicon.is_some());
        t.set_url("https://b.com/");
        assert!(t.info.favicon.is_none());
    }

    #[test]
    fn snapshot_restores_page_metadata() {
        let mut t = Tab::new(1, "https://a.com/", 1.0);
        t.info.title = "A".into();
        t.info.favicon = Some("https://a.com/f.ico".into());
        t.info.theme_color = Some("#123456".into());
        let snap = t.snapshot();
        t.set_url("https://b.com/file.zip");
        assert_eq!(t.info.title, "b.com");
        t.restore(snap.clone());
        assert_eq!(t.snapshot(), snap);
        assert!(!t.info.loading);
    }
}
