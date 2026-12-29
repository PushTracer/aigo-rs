//! Phase 5 visual OSD editor state machine with full undo/redo history.

use aigo_telemetry::METRIC_CATALOG;
use std::sync::Arc;

use crate::text_render::FONT_FAMILIES;
use crate::theme::{BackgroundSpec, OsdWidget, ThemeManifest, WidgetKind};

const MAX_UNDO_DEPTH: usize = 50;

/// Stateful editor over a [`ThemeManifest`] supporting selection, drag/resize,
/// z-ordering, property edits, OSD layer toggle, and undo/redo.
#[derive(Debug, Clone)]
pub struct OsdEditorState {
    theme: ThemeManifest,
    selected_id: Option<String>,
    multi: Vec<String>,
    undo_stack: Vec<Arc<ThemeManifest>>,
    redo_stack: Vec<Arc<ThemeManifest>>,
    dirty: bool,
}

impl OsdEditorState {
    pub fn new(theme: ThemeManifest) -> Self {
        Self {
            theme,
            selected_id: None,
            multi: vec![],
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
        self.multi.clear();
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
        self.multi.clear();
        self.selected_id = hit;
        self.selected_id.as_deref()
    }

    pub fn select_id(&mut self, id: Option<String>) {
        self.multi.clear();
        self.selected_id = id.filter(|target| self.theme.widgets.iter().any(|w| w.id == *target));
    }

    pub fn selected_ids(&self) -> Vec<String> {
        let Some(sel) = self.selected_widget() else {
            return vec![];
        };
        self.theme
            .widgets
            .iter()
            .filter(|w| {
                w.id == sel.id
                    || self.multi.contains(&w.id)
                    || (sel.options.group.is_some() && w.options.group == sel.options.group)
            })
            .map(|w| w.id.clone())
            .collect()
    }

    pub fn select_rect(&mut self, x: i32, y: i32, ex: i32, ey: i32) {
        self.multi = self
            .theme
            .widgets
            .iter()
            .filter(|w| {
                w.visible
                    && w.x >= x.min(ex)
                    && w.y >= y.min(ey)
                    && w.x + w.w as i32 <= x.max(ex)
                    && w.y + w.h as i32 <= y.max(ey)
            })
            .map(|w| w.id.clone())
            .collect();
        self.selected_id = self.multi.pop();
    }

    pub fn toggle_group(&mut self) -> bool {
        let ids = self.selected_ids();
        if ids.len() < 2 {
            return false;
        }
        let existing = self.selected_widget().and_then(|w| w.options.group);
        let id = (1..=257).find(|v| {
            self.theme
                .widgets
                .iter()
                .all(|w| w.options.group != Some(*v))
        });
        self.push_undo();
        for w in self
            .theme
            .widgets
            .iter_mut()
            .filter(|w| ids.contains(&w.id))
        {
            w.options.group = if existing.is_some() { None } else { id };
        }
        self.multi.clear();
        self.dirty = true;
        true
    }

    pub fn edit_selected(&mut self, edit: impl FnOnce(&mut OsdWidget)) -> bool {
        let Some(sel) = self.selected_widget() else {
            return false;
        };
        if sel.options.locked {
            return false;
        }
        let mut next = sel.clone();
        edit(&mut next);
        if next == *sel {
            return false;
        }
        let mut candidate = self.theme.clone();
        let idx = candidate
            .widgets
            .iter()
            .position(|w| w.id == sel.id)
            .unwrap();
        candidate.widgets[idx] = next;
        if candidate.validate().is_err() {
            return false;
        }
        self.push_undo();
        self.theme = candidate;
        self.dirty = true;
        true
    }

    pub fn paste(&mut self, item: OsdWidget) -> bool {
        self.paste_selection(vec![item])
    }

    pub fn copy_selection(&self) -> Vec<OsdWidget> {
        let ids = self.selected_ids();
        let mut widgets: Vec<_> = self
            .theme
            .widgets
            .iter()
            .filter(|w| ids.contains(&w.id))
            .cloned()
            .collect();
        widgets.sort_by_key(|w| w.z_index);
        widgets
    }

    /// Validate and commit a batch as one undo step. Never reuse a group id from
    /// the source, even when pasting a clipboard from another theme.
    pub fn paste_selection(&mut self, items: Vec<OsdWidget>) -> bool {
        if items.is_empty() || items.len() + self.theme.widgets.len() > 256 {
            return false;
        }
        let mut candidate = self.theme.clone();
        let mut selected = Vec::new();
        let mut groups = std::collections::HashMap::new();
        let mut next = 0u32;
        for (z, mut w) in (self.top_z()..).zip(items) {
            loop {
                w.id = format!("copy_{next}");
                next += 1;
                if !candidate.widgets.iter().any(|old| old.id == w.id) {
                    break;
                }
            }
            if let Some(old) = w.options.group {
                w.options.group = Some(*groups.entry(old).or_insert_with(|| {
                    (1..=257)
                        .find(|i| {
                            candidate
                                .widgets
                                .iter()
                                .all(|item| item.options.group != Some(*i))
                        })
                        .unwrap()
                }));
            }
            w.options.locked = false;
            w.x = w.x.saturating_add(8).min(self.theme.width as i32 - 8);
            w.y = w.y.saturating_add(8).min(self.theme.height as i32 - 8);
            w.z_index = z;
            selected.push(w.id.clone());
            candidate.widgets.push(w);
        }
        if candidate.validate().is_err() {
            return false;
        }
        self.push_undo();
        self.theme = candidate;
        self.selected_id = selected.pop();
        self.multi = selected;
        self.dirty = true;
        true
    }

    fn mutate_selection(
        &mut self,
        allow_locked: bool,
        mut change: impl FnMut(&mut OsdWidget),
    ) -> bool {
        let ids = self.selected_ids();
        let mut theme = self.theme.clone();
        for w in theme.widgets.iter_mut().filter(|w| ids.contains(&w.id)) {
            if w.options.locked && !allow_locked {
                return false;
            }
            change(w);
        }
        if theme == self.theme || theme.validate().is_err() {
            return false;
        }
        self.push_undo();
        self.theme = theme;
        self.dirty = true;
        true
    }

    pub fn toggle_selection_lock(&mut self) -> bool {
        let lock = !self.selected_widget().is_some_and(|w| w.options.locked);
        self.mutate_selection(true, |w| w.options.locked = lock)
    }
    fn translate(&mut self, dx: i32, dy: i32, snapshot: bool) -> bool {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return false;
        }
        let (mut x_min, mut x_max, mut y_min, mut y_max) = (i32::MIN, i32::MAX, i32::MIN, i32::MAX);
        for w in self.theme.widgets.iter().filter(|w| ids.contains(&w.id)) {
            if w.options.locked {
                return false;
            }
            x_min = x_min.max(-w.x);
            y_min = y_min.max(-w.y);
            x_max = x_max.min((self.theme.width as i32 - w.w as i32).max(0) - w.x);
            y_max = y_max.min((self.theme.height as i32 - w.h as i32).max(0) - w.y);
        }
        if x_min > x_max || y_min > y_max {
            return false;
        }
        let (dx, dy) = (dx.clamp(x_min, x_max), dy.clamp(y_min, y_max));
        if dx == 0 && dy == 0 {
            return false;
        }
        if snapshot {
            self.push_undo();
        }
        for w in self
            .theme
            .widgets
            .iter_mut()
            .filter(|w| ids.contains(&w.id))
        {
            w.x += dx;
            w.y += dy;
        }
        self.dirty = true;
        true
    }

    pub fn move_selected(&mut self, dx: i32, dy: i32) -> bool {
        self.translate(dx, dy, true)
    }

    /// Pushes one undo snapshot right before a smooth mouse drag begins.
    pub fn begin_drag_snapshot(&mut self) {
        if self.selected_id.is_some() {
            self.push_undo();
        }
    }

    /// Moves the selected widget during active drag without spamming undo history.
    pub fn set_selected_pos_live(&mut self, x: i32, y: i32) -> bool {
        let Some(w) = self.selected_widget() else {
            return false;
        };
        self.translate(x - w.x, y - w.y, false)
    }

    pub fn center_selected_x(&mut self) -> bool {
        if self.selected_widget().is_some_and(|w| w.options.locked) {
            return false;
        }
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
        if self.selected_widget().is_some_and(|w| w.options.locked) {
            return false;
        }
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
        self.theme
            .widgets
            .iter()
            .map(|w| w.z_index)
            .max()
            .unwrap_or(0)
            + 1
    }

    pub fn add_metric_widget(&mut self, key: &str, prefix: &str, color: [u8; 3]) {
        let id = self.next_unique_id("metric");
        let z = self.top_z();
        let offset = ((self.theme.widgets.len() as i32) % 5) * 18;
        self.add_widget(OsdWidget {
            options: Default::default(),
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
            options: Default::default(),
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
            options: Default::default(),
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
            options: Default::default(),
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
        self.multi.clear();
        self.selected_id = None;
        self.dirty = true;
    }

    pub fn cycle_selected_metric(&mut self, delta: isize) -> bool {
        if self.selected_widget().is_some_and(|w| w.options.locked) {
            return false;
        }
        let Some(id) = self.selected_id.clone() else {
            return false;
        };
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
            let mut next_idx = ((cur_idx + delta).rem_euclid(len)) as usize;
            if !matches!(w.kind, WidgetKind::Metric { .. }) {
                let step = if delta < 0 { -1 } else { 1 };
                while matches!(
                    METRIC_CATALOG[next_idx].0,
                    "clock_hm" | "clock_hms" | "date" | "uptime" | "gpu_pstate"
                ) {
                    next_idx = (next_idx as isize + step).rem_euclid(len) as usize;
                }
            }
            let (new_key, _zh, new_prefix) = METRIC_CATALOG[next_idx];
            if new_key != cur_key {
                // Units and scale belong to the previous binding.
                w.options.range = None;
                w.options.warn_at = None;
            }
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
        if self.selected_widget().is_some_and(|w| w.options.locked) {
            return false;
        }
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
            let next_idx = (cur_idx + delta).rem_euclid(len) as usize;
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
            self.multi.clear();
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
        self.paste_selection(self.copy_selection())
    }

    pub fn toggle_selected_visible(&mut self) -> bool {
        let visible = !self.selected_widget().is_some_and(|w| w.visible);
        self.mutate_selection(false, |w| w.visible = visible)
    }

    pub fn add_sparkline_widget(&mut self, key: &str, color: [u8; 3]) {
        let id = self.next_unique_id("spark");
        let z = self.top_z();
        self.add_widget(OsdWidget {
            options: Default::default(),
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

    pub fn add_decoration(&mut self, style: u8) -> bool {
        let mut base = OsdWidget {
            options: Default::default(),
            id: self.next_unique_id("decoration"),
            x: 16,
            y: 16,
            w: 256,
            h: 68,
            visible: true,
            z_index: self.top_z(),
            font_family: String::new(),
            bold: true,
            kind: WidgetKind::Rect {
                svg: None,
                color: [10, 13, 20],
                alpha: 220,
                border_color: None,
                border_radius: 12,
            },
        };
        match style {
            0 => {
                base.kind = WidgetKind::Label {
                    text: "AIGO-RS".into(),
                    font_size: 24,
                    color: [230, 242, 255],
                }
            }
            1 => {
                base.w = 48;
                base.h = 48;
                base.kind=WidgetKind::Rect{svg:Some(r#"<svg viewBox="0 0 24 24"><polyline points="1,12 6,12 10,3 14,21 18,12 23,12"/></svg>"#.into()),color:[0,210,255],alpha:255,border_color:None,border_radius:0};
            }
            2 => {
                if self.theme.widgets.iter().any(|w| {
                    w.options.variant == 1 && matches!(w.kind, WidgetKind::Rect { svg: None, .. })
                }) {
                    return false;
                }
                base.options.variant = 1;
                base.x = 0;
                base.y = 0;
                base.w = self.theme.width.into();
                base.h = self.theme.height.into();
            }
            3 => {
                base.options.group = Some(1);
                let mut metric = base.clone();
                metric.x += 12;
                metric.w -= 24;
                metric.kind = WidgetKind::Metric {
                    key: "cpu_usage".into(),
                    prefix: "CPU ".into(),
                    suffix: String::new(),
                    font_size: 22,
                    color: [0, 210, 255],
                };
                return self.paste_selection(vec![base, metric]);
            }
            _ => return false,
        }
        if self.theme.widgets.len() >= 256 {
            return false;
        }
        self.add_widget(base);
        true
    }

    pub fn add_rect_widget(&mut self, color: [u8; 3]) {
        let id = self.next_unique_id("card");
        self.add_widget(OsdWidget {
            options: Default::default(),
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
                svg: None,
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
        if self.selected_widget().is_none_or(|s| s.options.locked)
            || x < 0
            || y < 0
            || w < 8
            || h < 8
            || (x as u32).saturating_add(w) > self.theme.width as u32
            || (y as u32).saturating_add(h) > self.theme.height as u32
        {
            return false;
        }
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
        if self.theme.widgets.len() >= 256 {
            return;
        }
        self.multi.clear();
        self.push_undo();
        let new_id = widget.id.clone();
        self.theme.widgets.push(widget);
        self.selected_id = Some(new_id);
        self.dirty = true;
    }

    pub fn delete_selected(&mut self) -> bool {
        let ids = self.selected_ids();
        if ids.is_empty()
            || self
                .theme
                .widgets
                .iter()
                .any(|w| w.options.locked && ids.contains(&w.id))
        {
            return false;
        }
        self.push_undo();
        self.theme.widgets.retain(|w| !ids.contains(&w.id));
        self.selected_id = None;
        self.multi.clear();
        self.dirty = true;
        true
    }

    pub fn bring_forward(&mut self) -> bool {
        self.mutate_selection(false, |w| w.z_index += 1)
    }

    pub fn send_backward(&mut self) -> bool {
        self.mutate_selection(false, |w| w.z_index -= 1)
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
        let curr = std::mem::replace(&mut self.theme, Arc::unwrap_or_clone(prev));
        self.redo_stack.push(Arc::new(curr));
        self.dirty = true;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        let curr = std::mem::replace(&mut self.theme, Arc::unwrap_or_clone(next));
        self.undo_stack.push(Arc::new(curr));
        self.dirty = true;
        true
    }

    fn push_undo(&mut self) {
        if self.undo_stack.len() >= MAX_UNDO_DEPTH {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(Arc::new(self.theme.clone()));
        self.redo_stack.clear();
    }
}

impl OsdEditorState {
    pub fn edit_field(&mut self, index: usize, text: &str) -> bool {
        let Some(w) = self.selected_widget() else {
            return false;
        };
        if w.options.locked {
            return false;
        }
        if matches!(index, 5 | 6) && !w.kind.supports_range() {
            return false;
        }
        let text = if matches!(index, 5 | 6) {
            text.trim()
        } else {
            text
        };
        if index < 4 {
            let Ok(value) = text.trim().parse::<i32>() else {
                return false;
            };
            if !(0..=4096).contains(&value) {
                return false;
            }
            let mut fields = [w.x, w.y, w.w as i32, w.h as i32];
            fields[index] = value;
            return self.set_selected_bounds(
                fields[0],
                fields[1],
                fields[2] as u32,
                fields[3] as u32,
            );
        }
        if index == 4 {
            let bound_key = match &w.kind {
                WidgetKind::Metric { key, .. }
                | WidgetKind::ArcGauge { key, .. }
                | WidgetKind::ProgressBar { key, .. }
                | WidgetKind::Sparkline { key, .. } => Some(key),
                _ => None,
            };
            if let Some(current) = bound_key {
                let Some(next) = METRIC_CATALOG
                    .iter()
                    .position(|(k, n, _)| *k == text || *n == text)
                else {
                    return false;
                };
                let key = METRIC_CATALOG[next].0;
                if key == current
                    || (!matches!(w.kind, WidgetKind::Metric { .. })
                        && matches!(
                            key,
                            "clock_hm" | "clock_hms" | "date" | "uptime" | "gpu_pstate"
                        ))
                {
                    return false;
                }
                let cur = METRIC_CATALOG
                    .iter()
                    .position(|(k, _, _)| *k == current)
                    .unwrap_or(0);
                return self.cycle_selected_metric(next as isize - cur as isize);
            }
        }
        self.edit_selected(|w| match index {
            4 => match &mut w.kind {
                WidgetKind::Rect {
                    svg: Some(value), ..
                } => *value = text.to_string(),
                WidgetKind::Label { text: value, .. } => *value = text.chars().take(96).collect(),
                _ => (),
            },
            5 => {
                if text.is_empty() {
                    w.options.range = None;
                } else if let Some((a, b)) = text.split_once(',') {
                    if let (Ok(a), Ok(b)) = (a.trim().parse(), b.trim().parse()) {
                        w.options.range = Some([a, b]);
                    }
                }
            }
            6 => {
                if text.is_empty() {
                    w.options.warn_at = None
                } else if let Ok(p) = text.parse::<f32>() {
                    w.options.warn_at = Some(p / 100.)
                }
            }
            _ => (),
        })
    }
}

#[cfg(test)]
mod extended_editor_tests {
    use super::*;
    use crate::preset_cyber_telemetry;
    fn edit() -> OsdEditorState {
        let mut e = OsdEditorState::new(preset_cyber_telemetry());
        e.clear_widgets();
        e.add_metric_widget("cpu_usage", "CPU ", [1, 2, 3]);
        e.set_selected_bounds(10, 10, 80, 20);
        e
    }
    #[test]
    fn typed_bounds_and_undo() {
        let mut e = edit();
        assert!(e.edit_field(0, "60"));
        assert!(!e.edit_field(2, "400"));
        assert!(!e.edit_field(0, "-1"));
        assert!(e.undo());
        assert_eq!(e.selected_widget().unwrap().x, 10);
    }
    #[test]
    fn paste_unique() {
        let mut e = edit();
        let w = e.selected_widget().unwrap().clone();
        e.paste(w.clone());
        e.paste(w);
        assert_eq!(e.theme.widgets.len(), 3);
        assert!(e.theme.validate().is_ok());
    }
    #[test]
    fn group_drag_one_undo() {
        let mut e = edit();
        e.paste(e.selected_widget().unwrap().clone());
        e.select_rect(0, 0, 150, 150);
        assert!(e.toggle_group());
        assert_eq!(e.selected_ids().len(), 2);
        e.begin_drag_snapshot();
        e.set_selected_pos_live(20, 20);
        e.set_selected_pos_live(28, 28);
        assert_eq!(e.theme.widgets[0].x, 20);
        e.undo();
        assert_eq!(e.theme.widgets[0].x, 10);
    }
    #[test]
    fn lock_prevents_geometry_changes() {
        let mut e = edit();
        e.edit_selected(|w| w.options.locked = true);
        assert!(!e.move_selected(1, 1));
        assert!(!e.resize_selected(4, 4));
        assert!(!e.delete_selected());
        assert!(!e.edit_field(1, "70"));
    }
    #[test]
    fn ranges_validate() {
        let mut e = edit();
        assert!(!e.edit_field(5, "10,10"));
        assert!(!e.edit_field(5, "NaN,100"));
        assert!(e.edit_field(5, "0,3500"));
        assert!(e.edit_field(6, "90"));
        assert!(!e.edit_field(6, "120"));
        let options = e.selected_widget().unwrap().options;
        let snap = aigo_telemetry::TelemetrySnapshot {
            pump_rpm: Some(1750),
            ..Default::default()
        };
        assert_eq!(options.ratio(&snap, "pump_rpm"), Some(0.5));
        assert_eq!(options.tint(None, [1, 2, 3]), [1, 2, 3]);
        assert_ne!(options.tint(Some(1.), [1, 2, 3]), [1, 2, 3]);
    }
}

#[test]
fn group_copy_and_paste_is_a_single_undo_step() {
    let mut state = OsdEditorState::new(crate::preset_clean_clock());
    state.select_rect(-1, -1, 321, 321);
    let n = state.selected_ids().len();
    assert!(n > 1);
    assert!(state.toggle_group());
    let original = state.theme().clone();
    let group = state.selected_widget().unwrap().options.group;
    assert!(state.duplicate_selected());
    assert_eq!(state.selected_ids().len(), n);
    assert_ne!(state.selected_widget().unwrap().options.group, group);
    assert!(state.undo());
    assert_eq!(state.theme(), &original);
    assert!(state.redo());
    assert!(state.toggle_selection_lock());
    assert!(!state.delete_selected());
    assert!(!state.send_backward());
    assert!(state.toggle_selection_lock());
    assert!(state.toggle_selected_visible());
    assert!(state.copy_selection().iter().all(|item| !item.visible));
    assert!(state.delete_selected());
    assert_eq!(state.theme(), &original);
}
