use std::collections::HashSet;
use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::model::{NoteItem, Workspace};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusPane {
    Tree,
    Preview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingKey {
    None,
    G,
    CtrlW,
}

#[derive(Debug, Clone)]
pub struct VisibleNode {
    pub file_idx: usize,
    pub item_id: usize,
    pub depth: usize,
    pub has_children: bool,
    pub is_expanded: bool,
}

#[derive(Debug, Clone)]
pub enum AppAction {
    None,
    Quit,
    OpenEditor { file: PathBuf, line: usize },
    Reload,
}

pub struct AppState {
    pub workspace: Workspace,
    pub editor: String,
    pub expanded: HashSet<(usize, usize)>,
    pub visible: Vec<VisibleNode>,
    pub selected: usize,
    pub preview_scroll: u16,
    pub focus: FocusPane,
    pub pending_key: PendingKey,
    pub show_help: bool,
    pub search_mode: bool,
    pub search_input: String,
    pub active_search: String,
    pub status_message: Option<String>,
}

impl AppState {
    pub fn new(workspace: Workspace, editor: String) -> Self {
        let mut state = Self {
            workspace,
            editor,
            expanded: HashSet::new(),
            visible: Vec::new(),
            selected: 0,
            preview_scroll: 0,
            focus: FocusPane::Tree,
            pending_key: PendingKey::None,
            show_help: false,
            search_mode: false,
            search_input: String::new(),
            active_search: String::new(),
            status_message: None,
        };
        state.expand_default_two_levels();
        state.rebuild_visible();
        state
    }

    /// Expands level-1 nodes so the top 2 levels of notes are visible by default.
    pub fn expand_default_two_levels(&mut self) {
        self.expanded.clear();
        for (file_idx, file) in self.workspace.files.iter().enumerate() {
            for item in &file.items {
                if item.level == 1 && !item.children.is_empty() {
                    self.expanded.insert((file_idx, item.id));
                }
            }
        }
    }

    pub fn expand_all(&mut self) {
        for (file_idx, file) in self.workspace.files.iter().enumerate() {
            for item in &file.items {
                if !item.children.is_empty() {
                    self.expanded.insert((file_idx, item.id));
                }
            }
        }
        self.rebuild_visible();
    }

    pub fn reload_workspace(&mut self, workspace: Workspace) {
        let prev_key = self
            .selected_node()
            .map(|n| (self.workspace.files[n.file_idx].path.clone(), self.workspace.files[n.file_idx].items[n.item_id].title.clone()));

        self.workspace = workspace;
        // Keep valid expansions; if nothing expanded yet, restore default 2-level expansion.
        self.expanded.retain(|&(fi, id)| {
            self.workspace
                .files
                .get(fi)
                .and_then(|f| f.items.get(id))
                .is_some()
        });
        if self.expanded.is_empty() {
            self.expand_default_two_levels();
        }
        self.rebuild_visible();

        if let Some((prev_path, prev_title)) = prev_key {
            if let Some(pos) = self.visible.iter().position(|n| {
                let f = &self.workspace.files[n.file_idx];
                f.path == prev_path && f.items[n.item_id].title == prev_title
            }) {
                self.selected = pos;
            }
        }
        if self.selected >= self.visible.len() {
            self.selected = self.visible.len().saturating_sub(1);
        }
        self.preview_scroll = 0;
    }

    pub fn rebuild_visible(&mut self) {
        self.visible.clear();
        for file_idx in 0..self.workspace.files.len() {
            let roots = self.workspace.files[file_idx].roots.clone();
            for root_id in roots {
                self.push_visible_recursive(file_idx, root_id, 0);
            }
        }
        if self.selected >= self.visible.len() {
            self.selected = self.visible.len().saturating_sub(1);
        }
    }

    fn push_visible_recursive(&mut self, file_idx: usize, item_id: usize, depth: usize) {
        let item = &self.workspace.files[file_idx].items[item_id];
        let has_children = !item.children.is_empty();
        let is_expanded = self.expanded.contains(&(file_idx, item_id));
        let children = item.children.clone();

        self.visible.push(VisibleNode {
            file_idx,
            item_id,
            depth,
            has_children,
            is_expanded,
        });

        if has_children && is_expanded {
            for child_id in children {
                self.push_visible_recursive(file_idx, child_id, depth + 1);
            }
        }
    }

    pub fn selected_node(&self) -> Option<&VisibleNode> {
        self.visible.get(self.selected)
    }

    pub fn selected_item(&self) -> Option<&NoteItem> {
        let node = self.selected_node()?;
        self.workspace
            .files
            .get(node.file_idx)
            .and_then(|f| f.items.get(node.item_id))
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> AppAction {
        self.status_message = None;

        if self.search_mode {
            return self.handle_search_key(key);
        }

        if self.show_help {
            if matches!(
                key.code,
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') | KeyCode::Enter
            ) {
                self.show_help = false;
            }
            return AppAction::None;
        }

        // Ctrl-C always quits
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return AppAction::Quit;
        }

        // Handle multi-key Neovim chords first
        match self.pending_key {
            PendingKey::G => {
                self.pending_key = PendingKey::None;
                if key.code == KeyCode::Char('g') {
                    self.jump_top();
                    return AppAction::None;
                }
            }
            PendingKey::CtrlW => {
                self.pending_key = PendingKey::None;
                match key.code {
                    KeyCode::Char('w') => {
                        self.focus = match self.focus {
                            FocusPane::Tree => FocusPane::Preview,
                            FocusPane::Preview => FocusPane::Tree,
                        };
                        return AppAction::None;
                    }
                    KeyCode::Char('h') | KeyCode::Left => {
                        self.focus = FocusPane::Tree;
                        return AppAction::None;
                    }
                    KeyCode::Char('l') | KeyCode::Right => {
                        self.focus = FocusPane::Preview;
                        return AppAction::None;
                    }
                    _ => {}
                }
            }
            PendingKey::None => {}
        }

        // Ctrl-modified shortcuts
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('w') => {
                    self.pending_key = PendingKey::CtrlW;
                    return AppAction::None;
                }
                KeyCode::Char('d') => {
                    self.half_page_down();
                    return AppAction::None;
                }
                KeyCode::Char('u') => {
                    self.half_page_up();
                    return AppAction::None;
                }
                _ => return AppAction::None,
            }
        }

        match key.code {
            KeyCode::Char('q') => AppAction::Quit,
            KeyCode::Char('?') => {
                self.show_help = true;
                AppAction::None
            }
            KeyCode::Char('g') => {
                self.pending_key = PendingKey::G;
                AppAction::None
            }
            KeyCode::Char('o') => {
                self.expand_selected(false);
                AppAction::None
            }
            KeyCode::Char('c') => {
                self.collapse_selected(false);
                AppAction::None
            }
            KeyCode::Char('O') => {
                self.expand_all();
                AppAction::None
            }
            KeyCode::Char('C') => {
                self.expand_default_two_levels();
                self.rebuild_visible();
                AppAction::None
            }
            KeyCode::Char('G') => {
                self.jump_bottom();
                AppAction::None
            }
            KeyCode::Char('j') | KeyCode::Down => {
                self.move_down(1);
                AppAction::None
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.move_up(1);
                AppAction::None
            }
            KeyCode::Char('l') | KeyCode::Right => {
                if self.focus == FocusPane::Tree {
                    self.expand_selected(true);
                }
                AppAction::None
            }
            KeyCode::Char('h') | KeyCode::Left => {
                if self.focus == FocusPane::Tree {
                    self.collapse_selected(true);
                }
                AppAction::None
            }
            KeyCode::Char(' ') => {
                self.toggle_selected();
                AppAction::None
            }
            KeyCode::Tab => {
                self.focus = match self.focus {
                    FocusPane::Tree => FocusPane::Preview,
                    FocusPane::Preview => FocusPane::Tree,
                };
                AppAction::None
            }
            KeyCode::Char('/') => {
                self.search_mode = true;
                self.search_input.clear();
                AppAction::None
            }
            KeyCode::Char('n') => {
                self.jump_search(true);
                AppAction::None
            }
            KeyCode::Char('N') => {
                self.jump_search(false);
                AppAction::None
            }
            KeyCode::Char('r') => AppAction::Reload,
            KeyCode::Enter => {
                if let Some(item) = self.selected_item() {
                    AppAction::OpenEditor {
                        file: item.file.clone(),
                        line: item.line,
                    }
                } else {
                    AppAction::None
                }
            }
            _ => AppAction::None,
        }
    }

    fn handle_search_key(&mut self, key: KeyEvent) -> AppAction {
        match key.code {
            KeyCode::Esc => {
                self.search_mode = false;
                self.search_input.clear();
            }
            KeyCode::Enter => {
                self.search_mode = false;
                self.active_search = self.search_input.clone();
                if !self.active_search.is_empty() {
                    self.jump_search(true);
                }
            }
            KeyCode::Backspace => {
                self.search_input.pop();
            }
            KeyCode::Char(c) => {
                self.search_input.push(c);
            }
            _ => {}
        }
        AppAction::None
    }

    fn move_down(&mut self, amount: usize) {
        match self.focus {
            FocusPane::Tree => {
                if !self.visible.is_empty() {
                    let next = (self.selected + amount).min(self.visible.len() - 1);
                    if next != self.selected {
                        self.selected = next;
                        self.preview_scroll = 0;
                    }
                }
            }
            FocusPane::Preview => {
                self.preview_scroll = self.preview_scroll.saturating_add(amount as u16);
            }
        }
    }

    fn move_up(&mut self, amount: usize) {
        match self.focus {
            FocusPane::Tree => {
                let next = self.selected.saturating_sub(amount);
                if next != self.selected {
                    self.selected = next;
                    self.preview_scroll = 0;
                }
            }
            FocusPane::Preview => {
                self.preview_scroll = self.preview_scroll.saturating_sub(amount as u16);
            }
        }
    }

    fn half_page_down(&mut self) {
        self.move_down(10);
    }

    fn half_page_up(&mut self) {
        self.move_up(10);
    }

    fn jump_top(&mut self) {
        match self.focus {
            FocusPane::Tree => {
                self.selected = 0;
                self.preview_scroll = 0;
            }
            FocusPane::Preview => {
                self.preview_scroll = 0;
            }
        }
    }

    fn jump_bottom(&mut self) {
        match self.focus {
            FocusPane::Tree => {
                if !self.visible.is_empty() {
                    self.selected = self.visible.len() - 1;
                    self.preview_scroll = 0;
                }
            }
            FocusPane::Preview => {
                self.preview_scroll = self.preview_scroll.saturating_add(50);
            }
        }
    }

    fn toggle_selected(&mut self) {
        let Some(node) = self.selected_node().cloned() else {
            return;
        };
        if !node.has_children {
            return;
        }
        let key = (node.file_idx, node.item_id);
        if self.expanded.contains(&key) {
            self.expanded.remove(&key);
        } else {
            self.expanded.insert(key);
        }
        self.rebuild_visible();
    }

    fn expand_selected(&mut self, enter_child_if_open: bool) {
        let Some(node) = self.selected_node().cloned() else {
            return;
        };
        if !node.has_children {
            return;
        }
        let key = (node.file_idx, node.item_id);
        if !self.expanded.contains(&key) {
            self.expanded.insert(key);
            self.rebuild_visible();
        } else if enter_child_if_open && self.selected + 1 < self.visible.len() {
            self.selected += 1;
            self.preview_scroll = 0;
        }
    }

    fn collapse_selected(&mut self, jump_parent_if_closed: bool) {
        let Some(node) = self.selected_node().cloned() else {
            return;
        };
        let key = (node.file_idx, node.item_id);
        if node.has_children && self.expanded.contains(&key) {
            self.expanded.remove(&key);
            self.rebuild_visible();
        } else if jump_parent_if_closed {
            let parent = self.workspace.files[node.file_idx].items[node.item_id].parent;
            if let Some(pid) = parent {
                if let Some(pos) = self
                    .visible
                    .iter()
                    .position(|n| n.file_idx == node.file_idx && n.item_id == pid)
                {
                    self.selected = pos;
                    self.preview_scroll = 0;
                }
            }
        }
    }

    fn jump_search(&mut self, forward: bool) {
        if self.active_search.is_empty() || self.visible.is_empty() {
            return;
        }
        let needle = self.active_search.to_lowercase();
        let len = self.visible.len();
        for step in 1..=len {
            let idx = if forward {
                (self.selected + step) % len
            } else {
                (self.selected + len - step) % len
            };
            let node = &self.visible[idx];
            let item = &self.workspace.files[node.file_idx].items[node.item_id];
            let matched = item.title.to_lowercase().contains(&needle)
                || item.body.to_lowercase().contains(&needle)
                || item
                    .properties
                    .iter()
                    .any(|(k, v)| k.to_lowercase().contains(&needle) || v.to_lowercase().contains(&needle));
            if matched {
                self.selected = idx;
                self.preview_scroll = 0;
                return;
            }
        }
        self.status_message = Some(format!("Pattern not found: {}", self.active_search));
    }
}
