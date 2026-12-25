//! Phase 5 visual OSD editor state machine with full undo/redo history.

use crate::theme::{OsdWidget, ThemeManifest, WidgetKind};

const MAX_UNDO_DEPTH: usize = 50;

/// Stateful editor over a [`ThemeManifest`] supporting selection, drag/resize,
/// z-ordering, property edits, OSD layer toggle, and undo/redo.
#[derive(Debug, Clone)]
pub struct OsdEditorState {
    theme: ThemeManifest,
    selected_id: Option<String>,
    undo_stack: Vec<ThemeManifest>,
    redo_stack: Vec<ThemeManifest>,
    dirty: bool,
}

impl OsdEditorState {
    pub fn new(theme: ThemeManifest) -> Self {
        Self {
            theme,
            selected_id: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            dirty: false,
        }
    }

    pub fn theme(&self) -> &ThemeManifest {
        &self.theme
    }

    pub fn set_theme(&mut self, theme: ThemeManifest) {
        self.push_undo();
        self.theme = theme;
        self.selected_id = None;
        self.dirty = true;
    }

    pub fn selected_id(&self) -> Option<&str> {
        self.selected_id.as_deref()
    }

    pub fn selected_widget(&self) -> Option<&OsdWidget> {
        let id = self.selected_id.as_deref()?;
        self.theme.widgets.iter().find(|w| w.id == id)
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Hit-tests topmost visible widget at canvas point `(x, y)`.
    pub fn select_at(&mut self, x: i32, y: i32) -> Option<&str> {
        let hit = self
            .theme
            .widgets
            .iter()
            .filter(|w| w.visible)
            .filter(|w| x >= w.x && x < w.x + w.w as i32 && y >= w.y && y < w.y + w.h as i32)
            .max_by_key(|w| w.z_index)
            .map(|w| w.id.clone());
        self.selected_id = hit;
        self.selected_id.as_deref()
    }

    pub fn select_id(&mut self, id: Option<String>) {
        self.selected_id = id.filter(|target| self.theme.widgets.iter().any(|w| w.id == *target));
    }

    pub fn move_selected(&mut self, dx: i32, dy: i32) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        if dx == 0 && dy == 0 {
            return false;
        }
        self.push_undo();
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            w.x += dx;
            w.y += dy;
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn set_selected_bounds(&mut self, x: i32, y: i32, w: u32, h: u32) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        self.push_undo();
        if let Some(widget) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            widget.x = x;
            widget.y = y;
            widget.w = w.max(8);
            widget.h = h.max(8);
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn add_widget(&mut self, widget: OsdWidget) {
        self.push_undo();
        let new_id = widget.id.clone();
        self.theme.widgets.push(widget);
        self.selected_id = Some(new_id);
        self.dirty = true;
    }

    pub fn delete_selected(&mut self) -> bool {
        let Some(id) = self.selected_id.take() else {
            return false;
        };
        self.push_undo();
        let before = self.theme.widgets.len();
        self.theme.widgets.retain(|w| w.id != id);
        let removed = self.theme.widgets.len() != before;
        if removed {
            self.dirty = true;
        }
        removed
    }

    pub fn bring_forward(&mut self) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        self.push_undo();
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            w.z_index += 1;
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn send_backward(&mut self) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        self.push_undo();
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            w.z_index -= 1;
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn set_selected_metric_key(&mut self, key: String) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        self.push_undo();
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            let changed = match &mut w.kind {
                WidgetKind::Metric { key: k, .. }
                | WidgetKind::ProgressBar { key: k, .. }
                | WidgetKind::ArcGauge { key: k, .. }
                | WidgetKind::Sparkline { key: k, .. } => {
                    *k = key;
                    true
                }
                _ => false,
            };
            if changed {
                self.dirty = true;
            } else {
                let _ = self.undo_stack.pop();
            }
            return changed;
        }
        false
    }

    pub fn set_selected_color(&mut self, rgb: [u8; 3]) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        self.push_undo();
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            match &mut w.kind {
                WidgetKind::Label { color, .. }
                | WidgetKind::Metric { color, .. }
                | WidgetKind::ArcGauge { color, .. }
                | WidgetKind::Clock { color, .. }
                | WidgetKind::Sparkline { color, .. }
                | WidgetKind::Rect { color, .. } => *color = rgb,
                WidgetKind::ProgressBar { fill_color, .. } => *fill_color = rgb,
            }
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn toggle_osd(&mut self) -> bool {
        self.push_undo();
        self.theme.osd_enabled = !self.theme.osd_enabled;
        self.dirty = true;
        self.theme.osd_enabled
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        let curr = std::mem::replace(&mut self.theme, prev);
        self.redo_stack.push(curr);
        self.dirty = true;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        let curr = std::mem::replace(&mut self.theme, next);
        self.undo_stack.push(curr);
        self.dirty = true;
        true
    }

    fn push_undo(&mut self) {
        if self.undo_stack.len() >= MAX_UNDO_DEPTH {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(self.theme.clone());
        self.redo_stack.clear();
    }
}
