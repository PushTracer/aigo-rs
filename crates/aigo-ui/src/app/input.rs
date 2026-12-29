use super::*;
impl DesktopPainter {
    pub(super) fn key(
        &mut self,
        key: mirui::input::event::input::PhysicalKey,
        mods: mirui::input::event::input::KeyModifiers,
    ) -> bool {
        use mirui::input::event::input::PhysicalKey::*;
        if self.rename_media.is_some() {
            self.force_redraw = true;
            match key {
                Escape => self.rename_media = None,
                Backspace => {
                    if let Some((_, v)) = &mut self.rename_media {
                        v.pop();
                    }
                }
                Enter | NumpadEnter => {
                    if let Some((id, v)) = self.rename_media.take() {
                        if !v.trim().is_empty() {
                            let _ = self.cmd_tx.send(UiCommand::RenameMedia(id, v));
                        }
                    }
                }
                _ => return false,
            }
            return true;
        }
        if self.shared.lock().unwrap().route != AppRoute::ThemeEditor {
            return false;
        }
        if self.field.is_some() {
            self.force_redraw = true;
            match key {
                Escape => self.field = None,
                Backspace => {
                    if let Some((_, v)) = &mut self.field {
                        v.pop();
                    }
                }
                Enter | NumpadEnter => {
                    if let Some((index, value)) = self.field.take() {
                        let mut invalid = false;
                        self.apply_editor_update(|s| {
                            let binding = s
                                .editor
                                .selected_widget()
                                .filter(|w| {
                                    index == 4
                                        && metrics::searchable(&w.kind)
                                        && !value.trim().is_empty()
                                })
                                .and_then(|w| metrics::results(&value, &w.kind).first().copied());
                            if matches!(index, 5 | 6) && s.mirx_active_name.is_some() {
                                return false;
                            }
                            let changed = s.editor.edit_field(index, binding.unwrap_or(&value));
                            if !changed {
                                invalid = true;
                                s.last_save_notice = Some(crate::i18n::StudioNotice::InvalidEdit);
                                s.bump();
                            }
                            if changed
                                && matches!(
                                    s.last_save_notice,
                                    Some(crate::i18n::StudioNotice::InvalidEdit)
                                )
                            {
                                s.last_save_notice = None;
                            }
                            changed
                        });
                        if invalid && matches!(index, 5 | 6) {
                            self.field = Some((index, value));
                        }
                    }
                }
                _ => return false,
            }
            return true;
        }
        let d = if mods.shift { 10 } else { 1 };
        match key {
            KeyC if mods.control => {
                self.clip = self.shared.lock().unwrap().editor.copy_selection();
            }
            KeyV if mods.control => {
                let items = self.clip.clone();
                self.apply_editor_update(move |s| s.editor.paste_selection(items));
            }
            KeyG if mods.control => self.apply_editor_update(|s| s.editor.toggle_group()),
            KeyZ if mods.control => self.apply_editor_update(|s| s.editor.undo()),
            KeyY if mods.control => self.apply_editor_update(|s| s.editor.redo()),
            ArrowLeft => self.apply_editor_update(|s| s.editor.move_selected(-d, 0)),
            ArrowRight => self.apply_editor_update(|s| s.editor.move_selected(d, 0)),
            ArrowUp => self.apply_editor_update(|s| s.editor.move_selected(0, -d)),
            ArrowDown => self.apply_editor_update(|s| s.editor.move_selected(0, d)),
            Delete => self.apply_editor_update(|s| s.editor.delete_selected()),
            _ => return false,
        }
        true
    }

    pub(super) fn apply_editor_update<F: FnOnce(&mut UiSharedState) -> bool>(&mut self, f: F) {
        let theme_opt = if let Ok(mut st) = self.shared.lock() {
            if f(&mut st) {
                st.bump();
                Some(st.editor.theme().clone())
            } else {
                None
            }
        } else {
            None
        };
        if let Some(t) = theme_opt {
            let _ = self.cmd_tx.send(UiCommand::ApplyTheme(t));
        }
    }

    pub(super) fn apply_slider_ratio(&mut self, kind: SliderKind, ratio: f32, force_send: bool) {
        let r = ratio.clamp(0.0, 1.0);
        match kind {
            SliderKind::Brightness => {
                let val = (r * 100.0).round().clamp(5.0, 100.0) as u8;
                if let Ok(mut st) = self.shared.lock() {
                    if st.config.brightness != val || force_send {
                        st.config.brightness = val;
                        st.bump();
                        let _ = self.cmd_tx.send(UiCommand::SetBrightness(val));
                    }
                }
            }
            SliderKind::MediaZoom => {
                let zoom = ((0.5 + r * 2.5) * 20.0).round() / 20.0; // 0.05x steps, 0.5..=3.0
                if let Ok(mut st) = self.shared.lock() {
                    if (st.media_crop.zoom - zoom).abs() >= 0.01 || force_send {
                        st.media_crop.zoom = zoom;
                        let crop = st.media_crop.clone();
                        st.bump();
                        let _ = self.cmd_tx.send(UiCommand::UpdateMediaCrop(crop));
                    }
                }
            }
            SliderKind::WidgetStyleParam => {
                let theme_opt = if let Ok(mut st) = self.shared.lock() {
                    let mut changed = false;
                    if let Some(sel_id) = st.editor.selected_id().map(str::to_string) {
                        let mut cloned = st.editor.theme().clone();
                        if let Some(w) = cloned.widgets.iter_mut().find(|w| w.id == sel_id) {
                            match &mut w.kind {
                                WidgetKind::Label { font_size, .. }
                                | WidgetKind::Metric { font_size, .. }
                                | WidgetKind::Clock { font_size, .. } => {
                                    let nv = (10.0 + r * 62.0).round() as u16;
                                    if *font_size != nv {
                                        *font_size = nv;
                                        changed = true;
                                    }
                                }
                                WidgetKind::ArcGauge { thickness, .. } => {
                                    let nv = (4.0 + r * 20.0).round() as u16;
                                    if *thickness != nv {
                                        *thickness = nv;
                                        changed = true;
                                    }
                                }
                                WidgetKind::Rect { alpha, .. } => {
                                    let nv = (20.0 + r * 235.0).round() as u8;
                                    if *alpha != nv {
                                        *alpha = nv;
                                        changed = true;
                                    }
                                }
                                WidgetKind::ProgressBar { border_radius, .. } => {
                                    let nv = (r * 16.0).round() as u16;
                                    if *border_radius != nv {
                                        *border_radius = nv;
                                        changed = true;
                                    }
                                }
                                WidgetKind::Sparkline { fill_alpha, .. } => {
                                    let nv = (20.0 + r * 235.0).round() as u8;
                                    if *fill_alpha != nv {
                                        *fill_alpha = nv;
                                        changed = true;
                                    }
                                }
                            }
                        }
                        if changed {
                            st.editor.set_theme(cloned.clone());
                            st.editor.select_id(Some(sel_id));
                            st.bump();
                        }
                        if changed || force_send {
                            Some(cloned)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(t) = theme_opt {
                    let _ = self.cmd_tx.send(UiCommand::ApplyTheme(t));
                }
            }
        }
    }

    pub(super) fn handle_wheel(&mut self, dy: f32, px: i32, py: i32) {
        if self.last_route == AppRoute::ThemeEditor && self.drag.is_none() && self.marquee.is_none()
        {
            if let Some((x, y)) = self.last_preview_pos {
                self.force_redraw |= self.viewport.zoom(dy, px - x, py - y);
            }
            return;
        }
        let Some((rx, ry, rw, rh)) = self.media_preview_rect else {
            return;
        };
        if px < rx || px >= rx + rw || py < ry || py >= ry + rh {
            return;
        }
        let step = if dy > 0.0 { 0.1 } else { -0.1 };
        if let Ok(mut st) = self.shared.lock() {
            let next = ((st.media_crop.zoom + step).clamp(0.5, 3.0) * 20.0).round() / 20.0;
            st.media_crop.zoom = next;
            let crop = st.media_crop.clone();
            st.bump();
            let _ = self.cmd_tx.send(UiCommand::UpdateMediaCrop(crop));
        }
    }

    pub(super) fn handle_pointer_move(&mut self, px: i32, py: i32) {
        let prev_hover_zone = self.hover.and_then(|(hx, hy)| {
            self.zones.iter().rposition(|z| {
                z.hoverable && hx >= z.x && hx < z.x + z.w && hy >= z.y && hy < z.y + z.h
            })
        });
        let cur_hover_zone = self.zones.iter().rposition(|z| {
            z.hoverable && px >= z.x && px < z.x + z.w && py >= z.y && py < z.y + z.h
        });
        self.hover = Some((px, py));
        if prev_hover_zone != cur_hover_zone && self.drag.is_none() {
            self.force_redraw = true;
        }

        if let Some((_, _, ex, ey)) = &mut self.marquee {
            *ex = px;
            *ey = py;
            self.force_redraw = true;
            return;
        }
        let Some(ref mut drag) = self.drag else {
            return;
        };
        match drag {
            ActiveDrag::Widget {
                ox,
                oy,
                grab_dx,
                grab_dy,
                last_send,
            } => {
                let (mut nx, mut ny) = self.viewport.point(px - *ox, py - *oy);
                nx -= *grab_dx;
                ny -= *grab_dy;
                let send = last_send.elapsed() >= Duration::from_millis(32);
                if send {
                    *last_send = Instant::now();
                }
                let theme_opt = if let Ok(mut st) = self.shared.lock() {
                    if self.guides {
                        if let Some(sel) = st.editor.selected_widget() {
                            nx = snap_edge(nx, sel.w as i32, st.editor.theme().width as i32);
                            ny = snap_edge(ny, sel.h as i32, st.editor.theme().height as i32);
                        }
                    }
                    if st.editor.set_selected_pos_live(nx, ny) {
                        st.bump();
                        if send {
                            Some(st.editor.theme().clone())
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(t) = theme_opt {
                    let _ = self.cmd_tx.send(UiCommand::ApplyTheme(t));
                }
            }
            ActiveDrag::MediaPan {
                start_px,
                start_py,
                orig_ox,
                orig_oy,
                last_send,
            } => {
                let dx = (px - *start_px) as f32 / 140.0;
                let dy = (py - *start_py) as f32 / 140.0;
                let nox = (*orig_ox + dx).clamp(-1.0, 1.0);
                let noy = (*orig_oy + dy).clamp(-1.0, 1.0);
                let send = last_send.elapsed() >= Duration::from_millis(32);
                if send {
                    *last_send = Instant::now();
                }
                if let Ok(mut st) = self.shared.lock() {
                    st.media_crop.offset_x = nox;
                    st.media_crop.offset_y = noy;
                    let crop = st.media_crop.clone();
                    st.bump();
                    if send {
                        let _ = self.cmd_tx.send(UiCommand::UpdateMediaCrop(crop));
                    }
                }
            }
            ActiveDrag::Slider {
                kind,
                x,
                w,
                last_send,
            } => {
                let k = *kind;
                let ratio = ((px - *x) as f32 / (*w).max(1) as f32).clamp(0.0, 1.0);
                let send = last_send.elapsed() >= Duration::from_millis(32);
                if send {
                    *last_send = Instant::now();
                    self.apply_slider_ratio(k, ratio, false);
                }
            }
        }
    }

    pub(super) fn handle_pointer_up(&mut self) {
        if let Some((x, y, ex, ey)) = self.marquee.take() {
            if let Some((px, py)) = self.last_preview_pos {
                let mut st = self.shared.lock().unwrap();
                let (x, y) = self.viewport.point(x - px, y - py);
                let (ex, ey) = self.viewport.point(ex - px, ey - py);
                st.editor.select_rect(x, y, ex, ey);
                st.bump();
            }
            self.force_redraw = true;
            return;
        }
        let Some(drag) = self.drag.take() else {
            return;
        };
        match drag {
            ActiveDrag::Widget { .. } => {
                if let Ok(st) = self.shared.lock() {
                    let _ = self
                        .cmd_tx
                        .send(UiCommand::ApplyTheme(st.editor.theme().clone()));
                }
            }
            ActiveDrag::MediaPan { .. } => {
                if let Ok(st) = self.shared.lock() {
                    let _ = self
                        .cmd_tx
                        .send(UiCommand::UpdateMediaCrop(st.media_crop.clone()));
                }
                self.force_redraw = true;
            }
            ActiveDrag::Slider { .. } => {
                self.force_redraw = true;
            }
        }
    }

    pub(super) fn handle_click(&mut self, px: i32, py: i32) {
        if self.rename_media.take().is_some() || self.field.take().is_some() {
            self.force_redraw = true;
        }
        let matched = self
            .zones
            .iter()
            .rev()
            .find(|z| px >= z.x && px < z.x + z.w && py >= z.y && py < z.y + z.h)
            .map(|z| z.action.clone());

        let Some(action) = matched else {
            return;
        };

        match action {
            HitAction::LibraryPage(list, page) => {
                self.library_pages[list] = page;
                self.force_redraw = true;
            }
            HitAction::MediaFilter => {
                self.library_pages[0] = 0;
                self.media_filter = (self.media_filter + 1) % 5;
                self.force_redraw = true;
            }
            HitAction::RenameMedia(id) => {
                self.rename_media = Some((id, String::new()));
                self.force_redraw = true;
            }
            HitAction::BindMetric(key) => self.apply_editor_update(|s| s.editor.edit_field(4, key)),
            HitAction::ToggleSmoothing => self.apply_editor_update(|s| {
                s.editor
                    .edit_selected(|w| w.options.smooth = !w.options.smooth)
            }),
            HitAction::EditField(index) => {
                self.editor_tab = EditorSubTab::Style;
                self.field = Some((index, String::new()));
                self.force_redraw = true;
            }
            HitAction::Snap => {
                self.guides = !self.guides;
                self.force_redraw = true;
            }
            HitAction::Pause => {
                let mut st = self.shared.lock().unwrap();
                st.pause_stream = !st.pause_stream;
                st.bump();
            }
            HitAction::Lock => self.apply_editor_update(|st| st.editor.toggle_selection_lock()),
            HitAction::Variant => self.apply_editor_update(|st| {
                st.editor
                    .edit_selected(|w| w.options.variant = (w.options.variant + 1) % 3)
            }),
            HitAction::Route(r) => {
                self.drag = None;
                if let Ok(mut st) = self.shared.lock() {
                    st.route = r;
                    st.bump();
                }
            }
            HitAction::Send(cmd) => {
                let _ = self.cmd_tx.send(cmd);
            }
            HitAction::EditorTab(t) => {
                self.editor_tab = t;
                self.force_redraw = true;
            }
            HitAction::SensorSources => {
                self.sys_show_sources = true;
                self.sys_show_specs = false;
                self.force_redraw = true;
            }
            HitAction::SysSubTab(specs) => {
                self.sys_show_sources = false;
                self.sys_show_specs = specs;
                self.force_redraw = true;
            }
            HitAction::SettingsSubTab(diag) => {
                self.settings_show_diag = diag;
                self.force_redraw = true;
            }
            HitAction::Slider { kind, x, w } => {
                let ratio = ((px - x) as f32 / w.max(1) as f32).clamp(0.0, 1.0);
                self.drag = Some(ActiveDrag::Slider {
                    kind,
                    x,
                    w,
                    last_send: Instant::now(),
                });
                self.apply_slider_ratio(kind, ratio, true);
            }
            HitAction::MediaPan => {
                if let Ok(st) = self.shared.lock() {
                    self.drag = Some(ActiveDrag::MediaPan {
                        start_px: px,
                        start_py: py,
                        orig_ox: st.media_crop.offset_x,
                        orig_oy: st.media_crop.offset_y,
                        last_send: Instant::now() - Duration::from_millis(50),
                    });
                    self.force_redraw = true;
                }
            }
            HitAction::FitCanvas => {
                self.viewport.fit();
                self.force_redraw = true;
            }
            HitAction::CanvasDrag { ox, oy } => {
                if let Ok(mut st) = self.shared.lock() {
                    let (lx, ly) = self.viewport.point(px - ox, py - oy);
                    if st.editor.select_at(lx, ly).is_none() {
                        self.marquee = Some((px, py, px, py));
                    }
                    if let Some(sel) = st.editor.selected_widget().cloned() {
                        st.editor.begin_drag_snapshot();
                        self.drag = Some(ActiveDrag::Widget {
                            ox,
                            oy,
                            grab_dx: lx - sel.x,
                            grab_dy: ly - sel.y,
                            last_send: Instant::now() - Duration::from_millis(50),
                        });
                    } else {
                        self.drag = None;
                    }
                    st.bump();
                }
            }
            HitAction::SetMediaFit(fit) => {
                if let Ok(mut st) = self.shared.lock() {
                    st.media_crop.fit = fit;
                    let crop = st.media_crop.clone();
                    st.bump();
                    let _ = self.cmd_tx.send(UiCommand::UpdateMediaCrop(crop));
                }
            }
            HitAction::SetMediaRot(rot) => {
                if let Ok(mut st) = self.shared.lock() {
                    st.media_crop.rotation = rot;
                    let crop = st.media_crop.clone();
                    st.bump();
                    let _ = self.cmd_tx.send(UiCommand::UpdateMediaCrop(crop));
                }
            }
            HitAction::EditorMove(dx, dy) => {
                self.apply_editor_update(|st| st.editor.move_selected(dx, dy))
            }
            HitAction::EditorStep(step) => {
                self.nudge_step = step;
                self.force_redraw = true;
            }
            HitAction::EditorCenterX => {
                self.apply_editor_update(|st| st.editor.center_selected_x())
            }
            HitAction::EditorResize(dw, dh) => {
                self.apply_editor_update(|st| st.editor.resize_selected(dw, dh))
            }
            HitAction::EditorAddMetric => self.apply_editor_update(|st| {
                st.editor.add_metric_widget("gpu_freq", "CLK ", ACCENT);
                true
            }),
            HitAction::EditorAddArc => self.apply_editor_update(|st| {
                st.editor.add_arc_widget("cpu_usage", "CPU", GREEN);
                true
            }),
            HitAction::EditorAddBar => self.apply_editor_update(|st| {
                st.editor.add_bar_widget("gpu_usage", AMBER);
                true
            }),
            HitAction::EditorAddClock => self.apply_editor_update(|st| {
                st.editor.add_clock_widget(TEXT_PRI);
                true
            }),
            HitAction::EditorAddSpark => self.apply_editor_update(|st| {
                st.editor.add_sparkline_widget("cpu_usage", ACCENT);
                true
            }),
            HitAction::AddDecoration(id) => {
                self.apply_editor_update(|st| st.editor.add_decoration(id))
            }
            HitAction::EditorAddCard => self.apply_editor_update(|st| {
                st.editor.add_rect_widget(BG_CARD);
                true
            }),
            HitAction::EditorSelectNext(delta) => {
                if let Ok(mut st) = self.shared.lock() {
                    st.editor.select_next_widget(delta);
                    st.bump();
                }
            }
            HitAction::EditorDuplicate => {
                self.apply_editor_update(|st| st.editor.duplicate_selected())
            }
            HitAction::EditorToggleVisible => {
                self.apply_editor_update(|st| st.editor.toggle_selected_visible())
            }
            HitAction::EditorClear => self.apply_editor_update(|st| {
                st.editor.clear_widgets();
                true
            }),
            HitAction::EditorMetricCycle(delta) => {
                self.apply_editor_update(|st| st.editor.cycle_selected_metric(delta))
            }
            HitAction::EditorFontCycle(delta) => {
                self.apply_editor_update(|st| st.editor.cycle_selected_font(delta))
            }
            HitAction::EditorToggleBold => {
                self.apply_editor_update(|st| st.editor.toggle_selected_bold())
            }
            HitAction::EditorColor(col) => {
                self.apply_editor_update(|st| st.editor.set_selected_color(col))
            }
            HitAction::EditorBgColor(col) => self.apply_editor_update(|st| {
                st.editor.set_background_solid(col);
                st.active_media_label = None;
                true
            }),
            HitAction::EditorUndo => self.apply_editor_update(|st| st.editor.undo()),
            HitAction::EditorRedo => self.apply_editor_update(|st| st.editor.redo()),
            HitAction::EditorToggleOsd => self.apply_editor_update(|st| {
                let _ = st.editor.toggle_osd();
                true
            }),
            HitAction::EditorDelete => self.apply_editor_update(|st| st.editor.delete_selected()),
            HitAction::EditorLayer(delta) => self.apply_editor_update(|st| {
                if delta > 0 {
                    st.editor.bring_forward()
                } else {
                    st.editor.send_backward()
                }
            }),
            HitAction::EditorSave => {
                if let Ok(st) = self.shared.lock() {
                    let out = st
                        .config
                        .theme_dir
                        .join(format!("{}.json", st.editor.theme().id));
                    let _ = self.cmd_tx.send(UiCommand::SaveThemeJson(out));
                }
            }
        }
    }
}
