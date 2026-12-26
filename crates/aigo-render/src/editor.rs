//! Phase 5 visual OSD editor state machine with full undo/redo history.

use aigo_telemetry::METRIC_CATALOG;

use crate::text_render::FONT_FAMILIES;
use crate::theme::{BackgroundSpec, OsdWidget, ThemeManifest, WidgetKind};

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
            w.x = (w.x + dx).clamp(0, self.theme.width as i32 - 8);
            w.y = (w.y + dy).clamp(0, self.theme.height as i32 - 8);
            self.dirty = true;
            return true;
        }
        false
    }

    /// Pushes one undo snapshot right before a smooth mouse drag begins.
    pub fn begin_drag_snapshot(&mut self) {
        if self.selected_id.is_some() {
            self.push_undo();
        }
    }

    /// Moves the selected widget during active drag without spamming undo history.
    pub fn set_selected_pos_live(&mut self, x: i32, y: i32) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        let max_x = self.theme.width as i32;
        let max_y = self.theme.height as i32;
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            let nx = x.clamp(0, (max_x - w.w as i32).max(0));
            let ny = y.clamp(0, (max_y - w.h as i32).max(0));
            if w.x != nx || w.y != ny {
                w.x = nx;
                w.y = ny;
                self.dirty = true;
                return true;
            }
        }
        false
    }

    pub fn center_selected_x(&mut self) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        self.push_undo();
        let tw = self.theme.width as i32;
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            w.x = ((tw - w.w as i32) / 2).max(0);
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn resize_selected(&mut self, dw: i32, dh: i32) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        self.push_undo();
        let max_w = self.theme.width as u32;
        let max_h = self.theme.height as u32;
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            w.w = (w.w as i32 + dw).clamp(24, max_w as i32) as u32;
            w.h = (w.h as i32 + dh).clamp(16, max_h as i32) as u32;
            self.dirty = true;
            return true;
        }
        false
    }

    fn next_unique_id(&self, base: &str) -> String {
        let mut idx = 1usize;
        loop {
            let candidate = format!("{base}_{idx}");
            if !self.theme.widgets.iter().any(|w| w.id == candidate) {
                return candidate;
            }
            idx += 1;
        }
    }

    fn top_z(&self) -> i32 {
        self.theme.widgets.iter().map(|w| w.z_index).max().unwrap_or(0) + 1
    }

    pub fn add_metric_widget(&mut self, key: &str, prefix: &str, color: [u8; 3]) {
        let id = self.next_unique_id("metric");
        let z = self.top_z();
        let offset = ((self.theme.widgets.len() as i32) % 5) * 18;
        self.add_widget(OsdWidget {
            id,
            x: 28 + offset,
            y: 44 + offset,
            w: 180,
            h: 32,
            visible: true,
            z_index: z,
            font_family: String::new(),
            bold: true,
            kind: WidgetKind::Metric {
                key: key.to_string(),
                prefix: prefix.to_string(),
                suffix: String::new(),
                font_size: 20,
                color,
            },
        });
    }

    pub fn add_arc_widget(&mut self, key: &str, label: &str, color: [u8; 3]) {
        let id = self.next_unique_id("arc");
        let z = self.top_z();
        self.add_widget(OsdWidget {
            id,
            x: 94,
            y: 94,
            w: 132,
            h: 132,
            visible: true,
            z_index: z,
            font_family: String::new(),
            bold: true,
            kind: WidgetKind::ArcGauge {
                key: key.to_string(),
                label: label.to_string(),
                color,
                track_color: [26, 42, 62],
                thickness: 10,
            },
        });
    }

    pub fn add_bar_widget(&mut self, key: &str, color: [u8; 3]) {
        let id = self.next_unique_id("bar");
        let z = self.top_z();
        self.add_widget(OsdWidget {
            id,
            x: 24,
            y: 256,
            w: 272,
            h: 14,
            visible: true,
            z_index: z,
            font_family: String::new(),
            bold: true,
            kind: WidgetKind::ProgressBar {
                key: key.to_string(),
                fill_color: color,
                track_color: [28, 38, 58],
                border_radius: 7,
            },
        });
    }

    pub fn add_clock_widget(&mut self, color: [u8; 3]) {
        let id = self.next_unique_id("clock");
        let z = self.top_z();
        self.add_widget(OsdWidget {
            id,
            x: 72,
            y: 24,
            w: 176,
            h: 44,
            visible: true,
            z_index: z,
            font_family: String::new(),
            bold: true,
            kind: WidgetKind::Clock {
                show_seconds: true,
                font_size: 32,
                color,
            },
        });
    }

    pub fn clear_widgets(&mut self) {
        self.push_undo();
        self.theme.widgets.clear();
        self.selected_id = None;
        self.dirty = true;
    }

    pub fn cycle_selected_metric(&mut self, delta: isize) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        if METRIC_CATALOG.is_empty() {
            return false;
        }
        self.push_undo();
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            let cur_key = match &w.kind {
                WidgetKind::Metric { key, .. }
                | WidgetKind::ProgressBar { key, .. }
                | WidgetKind::ArcGauge { key, .. }
                | WidgetKind::Sparkline { key, .. } => key.as_str(),
                _ => {
                    let _ = self.undo_stack.pop();
                    return false;
                }
            };
            let cur_idx = METRIC_CATALOG
                .iter()
                .position(|(k, _, _)| *k == cur_key)
                .unwrap_or(0) as isize;
            let len = METRIC_CATALOG.len() as isize;
            let next_idx = ((cur_idx + delta).rem_euclid(len)) as usize;
            let (new_key, _zh, new_prefix) = METRIC_CATALOG[next_idx];
            match &mut w.kind {
                WidgetKind::Metric { key, prefix, .. } => {
                    *key = new_key.to_string();
                    *prefix = new_prefix.to_string();
                }
                WidgetKind::ArcGauge { key, label, .. } => {
                    *key = new_key.to_string();
                    *label = new_prefix.trim().to_string();
                }
                WidgetKind::ProgressBar { key, .. } | WidgetKind::Sparkline { key, .. } => {
                    *key = new_key.to_string();
                }
                _ => {}
            }
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn cycle_selected_font(&mut self, delta: isize) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        self.push_undo();
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            let cur_key = if w.font_family.is_empty() {
                "default"
            } else {
                w.font_family.as_str()
            };
            let cur_idx = FONT_FAMILIES
                .iter()
                .position(|(k, _)| *k == cur_key)
                .unwrap_or(0) as isize;
            let len = FONT_FAMILIES.len() as isize;
            let next_idx = ((cur_idx + delta).rem_euclid(len)) as usize;
            w.font_family = FONT_FAMILIES[next_idx].0.to_string();
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn set_selected_font(&mut self, family: &str) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        self.push_undo();
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            w.font_family = family.to_string();
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn adjust_selected_font_size(&mut self, delta: i16) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        self.push_undo();
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            let changed = match &mut w.kind {
                WidgetKind::Label { font_size, .. }
                | WidgetKind::Metric { font_size, .. }
                | WidgetKind::Clock { font_size, .. } => {
                    let cur = if *font_size <= 8 {
                        crate::text_render::normalize_font_px(*font_size) as i16
                    } else {
                        *font_size as i16
                    };
                    *font_size = (cur + delta).clamp(10, 80) as u16;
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

    pub fn toggle_selected_bold(&mut self) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        self.push_undo();
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            w.bold = !w.bold;
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn set_background_solid(&mut self, rgb: [u8; 3]) {
        self.push_undo();
        self.theme.background = BackgroundSpec::Solid { rgb };
        self.dirty = true;
    }

    /// Returns `(1-based index, total widgets)` for the currently selected widget.
    pub fn selected_index_info(&self) -> Option<(usize, usize)> {
        let id = self.selected_id.as_deref()?;
        let pos = self.theme.widgets.iter().position(|w| w.id == id)?;
        Some((pos + 1, self.theme.widgets.len()))
    }

    /// Cycles selection through all widgets in the theme (including hidden/background items).
    pub fn select_next_widget(&mut self, delta: isize) -> bool {
        let len = self.theme.widgets.len();
        if len == 0 {
            self.selected_id = None;
            return false;
        }
        let next_idx = match self
            .selected_id
            .as_deref()
            .and_then(|id| self.theme.widgets.iter().position(|w| w.id == id))
        {
            Some(cur) => ((cur as isize + delta).rem_euclid(len as isize)) as usize,
            None => 0,
        };
        self.selected_id = Some(self.theme.widgets[next_idx].id.clone());
        true
    }

    /// Duplicates the currently selected widget slightly offset so users can build layouts fast.
    pub fn duplicate_selected(&mut self) -> bool {
        let Some(orig) = self.selected_widget().cloned() else {
            return false;
        };
        let mut copy = orig;
        copy.id = self.next_unique_id("copy");
        copy.x = (copy.x + 10).clamp(0, self.theme.width as i32 - 8);
        copy.y = (copy.y + 10).clamp(0, self.theme.height as i32 - 8);
        copy.z_index = self.top_z();
        self.add_widget(copy);
        true
    }

    /// Toggles visibility of the currently selected widget.
    pub fn toggle_selected_visible(&mut self) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        self.push_undo();
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            w.visible = !w.visible;
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn add_sparkline_widget(&mut self, key: &str, color: [u8; 3]) {
        let id = self.next_unique_id("spark");
        let z = self.top_z();
        self.add_widget(OsdWidget {
            id,
            x: 24,
            y: 266,
            w: 272,
            h: 36,
            visible: true,
            z_index: z,
            font_family: String::new(),
            bold: true,
            kind: WidgetKind::Sparkline {
                key: key.to_string(),
                color,
                fill_alpha: 75,
            },
        });
    }

    pub fn add_rect_widget(&mut self, color: [u8; 3]) {
        let id = self.next_unique_id("card");
        self.add_widget(OsdWidget {
            id,
            x: 16,
            y: 16,
            w: 288,
            h: 88,
            visible: true,
            z_index: 0,
            font_family: String::new(),
            bold: true,
            kind: WidgetKind::Rect {
                color,
                alpha: 140,
                border_color: Some([0, 200, 255]),
                border_radius: 14,
            },
        });
    }

    /// Adjusts the context-sensitive style parameter of the selected widget:
    /// - Text/Metric/Clock: `font_size` (`10..=80`)
    /// - ArcGauge: `thickness` (`4..=24`)
    /// - Rect: `alpha` (`20..=255`, step `delta * 10`)
    /// - ProgressBar: `border_radius` (`0..=16`)
    pub fn adjust_selected_style_param(&mut self, delta: i16) -> bool {
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
        self.push_undo();
        if let Some(w) = self.theme.widgets.iter_mut().find(|w| w.id == id) {
            let changed = match &mut w.kind {
                WidgetKind::Label { font_size, .. }
                | WidgetKind::Metric { font_size, .. }
                | WidgetKind::Clock { font_size, .. } => {
                    let cur = if *font_size <= 8 {
                        crate::text_render::normalize_font_px(*font_size) as i16
                    } else {
                        *font_size as i16
                    };
                    *font_size = (cur + delta).clamp(10, 80) as u16;
                    true
                }
                WidgetKind::ArcGauge { thickness, .. } => {
                    let step = if delta > 0 { 2 } else { -2 };
                    *thickness = (*thickness as i16 + step).clamp(4, 24) as u16;
                    true
                }
                WidgetKind::Rect { alpha, .. } => {
                    let step = if delta > 0 { 20 } else { -20 };
                    *alpha = (*alpha as i16 + step).clamp(20, 255) as u8;
                    true
                }
                WidgetKind::ProgressBar { border_radius, .. } => {
                    let step = if delta > 0 { 2 } else { -2 };
                    *border_radius = (*border_radius as i16 + step).clamp(0, 16) as u16;
                    true
                }
                WidgetKind::Sparkline { fill_alpha, .. } => {
                    let step = if delta > 0 { 20 } else { -20 };
                    *fill_alpha = (*fill_alpha as i16 + step).clamp(20, 255) as u8;
                    true
                }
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
