use super::*;
macro_rules! localized_format {
    ($lang:expr,$cn:literal,$tw:literal,$en:literal $(,$arg:expr)* $(,)?)=>{
        match $lang {
            crate::Language::ZhCn=> format!($cn $(,$arg)*),
            crate::Language::ZhTw=> format!($tw $(,$arg)*),
            crate::Language::EnUs=> format!($en $(,$arg)*),
        }
    }
}

impl DesktopPainter {
    // ─── Tab 1: 冷头总览 (Overview + Screen Control unified) ──────────────────
    pub(super) fn draw_overview(&mut self, st: &UiSharedState, s: &UiStrings, cx: i32, cy: i32) {
        self.text(
            UiStrings::page(st.config.language, "冷头总览"),
            cx,
            cy,
            400,
            34,
            26.0,
            TEXT_PRI,
            true,
            false,
        );
        self.text(
            UiStrings::page(st.config.language, "实时画面镜像与屏幕快捷控制"),
            cx + 124,
            cy + 8,
            380,
            22,
            13.0,
            TEXT_MUTED,
            false,
            false,
        );

        let px = cx + 16;
        let py = cy + 68;
        self.draw_bezel_preview(st, px, py);

        // Live Stats Pill under Bezel
        self.card(cx, py + 362, 352, 74, 14.0);
        let media_lbl = st
            .mirx_active_name
            .as_deref()
            .or(st.active_media_label.as_deref())
            .unwrap_or(UiStrings::page(st.config.language, "默认仪表主题"));
        let alarm = st.temperature_hot == Some(true);
        self.text(
            if alarm {
                UiStrings::page(st.config.language, "高温 · 顶部警示中")
            } else {
                media_lbl
            },
            cx + 18,
            py + 374,
            316,
            22,
            13.5,
            if alarm { CORAL } else { TEXT_PRI },
            true,
            false,
        );
        let meta = localized_format!(
            st.config.language,
            "Render {:.1} · USB {:.1} FPS · 丢 {} · {:.1} KB",
            "Render {:.1} · USB {:.1} FPS · 丟 {} · {:.1} KB",
            "Render {:.1} · USB {:.1} FPS · Drop {} · {:.1} KB",
            st.live_fps,
            st.sent_fps,
            st.device_status.frames_dropped,
            (st.jpeg_bytes as f32 / 1024.0).max(0.0)
        );
        self.text(
            &meta,
            cx + 18,
            py + 402,
            316,
            20,
            11.5,
            TEXT_MUTED,
            false,
            false,
        );

        // Quick Power Controls under Bezel
        self.btn(
            (cx, py + 452, 168, 42),
            s.btn_resume,
            [20, 88, 56],
            HitAction::Send(UiCommand::SetPower(true)),
        );
        self.btn(
            (cx + 184, py + 452, 168, 42),
            s.btn_suspend,
            [92, 36, 44],
            HitAction::Send(UiCommand::SetPower(false)),
        );

        // Right Column: Theme Presets + Screen Settings
        let rx = cx + 382;
        let rw = 458;
        self.card(rx, cy + 52, rw, 152, 16.0);
        self.text(
            UiStrings::page(st.config.language, "内置仪表主题"),
            rx + 22,
            cy + 68,
            200,
            22,
            14.5,
            TEXT_PRI,
            true,
            false,
        );
        let presets = [
            (
                "cyber",
                UiStrings::page(st.config.language, "Cyber 仪表"),
                UiStrings::page(st.config.language, "双环 · 功耗曲线"),
                [18, 56, 86],
            ),
            (
                "minimal",
                UiStrings::page(st.config.language, "极简圆环"),
                UiStrings::page(st.config.language, "单环 · 温度焦点"),
                [16, 62, 58],
            ),
            (
                "clock",
                UiStrings::page(st.config.language, "大字时钟"),
                UiStrings::page(st.config.language, "时间 · 简洁摘要"),
                [42, 46, 88],
            ),
        ];
        for (i, (id, title, sub, col)) in presets.iter().enumerate() {
            let bx = rx + 20 + i as i32 * 142;
            let by = cy + 102;
            let active = st.mirx_active_name.is_none() && st.config.active_theme_id.contains(id);
            let hov = self.is_hovered(bx, by, 132, 80);
            self.fill_rr(
                bx,
                by,
                132,
                80,
                12.0,
                if hov { lighten(*col, 14) } else { *col },
            );
            if active {
                self.stroke_rr((bx, by, 132, 80), 12.0, ACCENT, 1.5);
            }
            self.text(title, bx + 10, by + 16, 112, 24, 14.0, TEXT_PRI, true, true);
            self.text(
                sub,
                bx + 10,
                by + 44,
                112,
                20,
                11.0,
                [205, 222, 242],
                false,
                true,
            );
            self.zones.push(HitZone {
                x: bx,
                y: by,
                w: 132,
                h: 80,
                action: HitAction::Send(UiCommand::ApplyPreset((*id).into())),
                hoverable: true,
            });
        }

        // Screen Control Card
        self.card(rx, cy + 222, rw, 294, 16.0);
        self.text(
            UiStrings::page(st.config.language, "冷头屏幕调节"),
            rx + 22,
            cy + 240,
            200,
            22,
            14.5,
            TEXT_PRI,
            true,
            false,
        );

        // Brightness Drag Slider
        self.text(
            UiStrings::page(st.config.language, "屏幕亮度"),
            rx + 22,
            cy + 276,
            100,
            20,
            13.0,
            TEXT_SEC,
            false,
            false,
        );
        self.text(
            &format!("{}%", st.config.brightness),
            rx + rw - 82,
            cy + 276,
            60,
            20,
            13.5,
            ACCENT,
            true,
            false,
        );
        self.draw_slider(
            rx + 22,
            cy + 306,
            rw - 44,
            st.config.brightness as f32 / 100.0,
            SliderKind::Brightness,
        );

        // Rotation Segmented Pill
        self.text(
            UiStrings::page(st.config.language, "画面旋转"),
            rx + 22,
            cy + 340,
            120,
            20,
            13.0,
            TEXT_SEC,
            false,
            false,
        );
        let rots = [(0u16, "0°"), (90, "90°"), (180, "180°"), (270, "270°")];
        self.draw_seg_row(
            rx + 22,
            cy + 366,
            rw - 44,
            34,
            &rots
                .iter()
                .map(|(d, l)| {
                    (
                        *l,
                        st.config.rotation == *d,
                        HitAction::Send(UiCommand::SetRotate(*d)),
                    )
                })
                .collect::<Vec<_>>(),
        );

        // Timeout Segmented Pill
        self.text(
            UiStrings::page(st.config.language, "息屏超时"),
            rx + 22,
            cy + 414,
            120,
            20,
            13.0,
            TEXT_SEC,
            false,
            false,
        );
        let tmos = [
            (30u32, UiStrings::page(st.config.language, "30 秒")),
            (60, UiStrings::page(st.config.language, "1 分钟")),
            (120, UiStrings::page(st.config.language, "2 分钟")),
            (300, UiStrings::page(st.config.language, "5 分钟")),
        ];
        self.draw_seg_row(
            rx + 22,
            cy + 440,
            rw - 44,
            34,
            &tmos
                .iter()
                .map(|(s_val, l)| {
                    (
                        *l,
                        st.config.timeout_secs == *s_val,
                        HitAction::Send(UiCommand::SetTimeout(*s_val)),
                    )
                })
                .collect::<Vec<_>>(),
        );

        // Sleep Display Toggle
        let sleep_lbl = if st.config.display_in_sleep {
            UiStrings::page(st.config.language, "休眠保持显示：开启")
        } else {
            UiStrings::page(st.config.language, "休眠保持显示：关闭")
        };
        self.btn(
            (rx + 22, cy + 482, 200, 24),
            sleep_lbl,
            if st.config.display_in_sleep {
                ACCENT_DARK
            } else {
                BG_CTRL
            },
            HitAction::Send(UiCommand::SetDisplayInSleep(!st.config.display_in_sleep)),
        );

        // Mini Live Telemetry Strip at bottom-right
        self.card(rx, cy + 534, rw, 84, 16.0);
        let unit = st.config.temp_unit;
        let strip = [
            ("CPU", st.telemetry.metric_by_key("cpu_usage", unit), ACCENT),
            (
                UiStrings::page(st.config.language, "GPU 温度"),
                st.telemetry.metric_by_key("gpu_temp", unit),
                GREEN,
            ),
            (
                UiStrings::page(st.config.language, "GPU 功耗"),
                st.telemetry.metric_by_key("gpu_power", unit),
                AMBER,
            ),
            (
                UiStrings::page(st.config.language, "内存"),
                st.telemetry.metric_by_key("mem_usage", unit),
                VIOLET,
            ),
        ];
        for (i, (k, v, c)) in strip.iter().enumerate() {
            let x = rx + 20 + i as i32 * 108;
            self.text(k, x, cy + 550, 96, 18, 11.5, TEXT_MUTED, false, true);
            self.text(v, x, cy + 572, 96, 30, 20.0, *c, true, true);
        }
    }

    // ─── Tab 2: 画面裁剪 (Interactive Pan / Wheel Zoom / Fit / Rotate) ─────────
    pub(super) fn draw_media(&mut self, st: &UiSharedState, cx: i32, cy: i32) {
        self.text(
            UiStrings::page(st.config.language, "画面裁剪与媒体投放"),
            cx,
            cy,
            460,
            34,
            26.0,
            TEXT_PRI,
            true,
            false,
        );
        self.text(
            UiStrings::page(st.config.language, "拖拽画面平移 · 滚轮缩放 · 视频自动循环"),
            cx + 264,
            cy + 8,
            420,
            22,
            13.0,
            TEXT_MUTED,
            false,
            false,
        );

        let px = cx + 16;
        let py = cy + 68;
        self.draw_bezel_preview(st, px, py);

        let (vx, vy, vw, vh) = self.viewport.bounds(px, py);
        if matches!(self.drag, Some(ActiveDrag::MediaPan { .. })) {
            for i in [1, 2] {
                self.fill_rect(vx + i * vw / 3, vy, 1, vh, [255; 3]);
                self.fill_rect(vx, vy + i * vh / 3, vw, 1, [255; 3]);
            }
        }
        self.zones.push(HitZone {
            x: vx,
            y: vy,
            w: vw,
            h: vh,
            action: HitAction::MediaPan,
            hoverable: false,
        });
        self.media_preview_rect = Some((vx, vy, vw, vh));

        // Live Crop Coordinates Readout
        self.card(cx, py + 362, 352, 68, 14.0);
        let c = &st.media_crop;
        self.text(
            &localized_format!(
                st.config.language,
                "缩放 {:.2}×  ·  偏移 X {:+.2}  Y {:+.2}",
                "縮放 {:.2}×  ·  偏移 X {:+.2}  Y {:+.2}",
                "Zoom {:.2}×  ·  X {:+.2}  Y {:+.2}",
                c.zoom,
                c.offset_x,
                c.offset_y
            ),
            cx + 16,
            py + 374,
            320,
            22,
            13.5,
            ACCENT,
            true,
            true,
        );
        self.text(
            UiStrings::page(
                st.config.language,
                "直接按住上方冷头画面拖动位置，滚轮无级缩放",
            ),
            cx + 16,
            py + 400,
            320,
            18,
            11.5,
            TEXT_MUTED,
            false,
            true,
        );

        // Video / GIF Selectable FPS Card
        self.card(cx, py + 444, 352, 110, 14.0);
        self.text(
            UiStrings::page(st.config.language, "视频 / 动图帧率"),
            cx + 16,
            py + 456,
            170,
            20,
            13.0,
            TEXT_PRI,
            true,
            false,
        );
        let target_fps = st.config.video_fps.clamp(5, 30);
        let fps_col = if st.live_fps >= target_fps as f32 * 0.85 {
            GREEN
        } else {
            ACCENT
        };
        self.text(
            &localized_format!(
                st.config.language,
                "实测 {:.1} FPS",
                "實測 {:.1} FPS",
                "Live {:.1} FPS",
                st.live_fps
            ),
            cx + 216,
            py + 456,
            120,
            20,
            12.0,
            fps_col,
            true,
            false,
        );
        let fps_opts = [(10u8, "10"), (15, "15"), (20, "20"), (24, "24"), (30, "30")];
        self.draw_seg_row(
            cx + 16,
            py + 484,
            320,
            32,
            &fps_opts
                .iter()
                .map(|(f, l)| {
                    (
                        *l,
                        st.config.video_fps == *f,
                        HitAction::Send(UiCommand::SetVideoFps(*f)),
                    )
                })
                .collect::<Vec<_>>(),
        );
        self.text(
            &localized_format!(
                st.config.language,
                "目标 {} FPS · 单帧 {:.1} KB · 渲染 {:.1} ms",
                "目標 {} FPS · 單幀 {:.1} KB · 渲染 {:.1} ms",
                "Target {} FPS · {:.1} KB · {:.1} ms",
                st.config.video_fps,
                st.jpeg_bytes as f32 / 1024.0,
                st.render_ms
            ),
            cx + 16,
            py + 524,
            320,
            20,
            11.2,
            TEXT_MUTED,
            false,
            true,
        );

        // Right Column: Import + Crop Controls + Media Library
        let rx = cx + 382;
        let rw = 458;
        self.card(rx, cy + 52, rw, 130, 16.0);
        self.text(
            UiStrings::page(st.config.language, "导入本地素材"),
            rx + 22,
            cy + 68,
            200,
            22,
            14.5,
            TEXT_PRI,
            true,
            false,
        );
        self.btn(
            (rx + 20, cy + 100, 200, 42),
            UiStrings::page(st.config.language, "选择图片 / GIF"),
            [0, 128, 174],
            HitAction::Send(UiCommand::PickImageOrGif),
        );
        self.btn(
            (rx + 236, cy + 100, 202, 42),
            UiStrings::page(st.config.language, "选择视频（自动循环）"),
            [76, 82, 178],
            HitAction::Send(UiCommand::PickVideo),
        );
        let lbl = st
            .media_notice
            .as_deref()
            .or(st.active_media_label.as_deref())
            .unwrap_or(UiStrings::page(
                st.config.language,
                "尚未选择图片或视频（支持 PNG/JPG/GIF/MP4/MOV/MKV/WMV）",
            ));
        self.text(
            &shelf_label(lbl, 56),
            rx + 22,
            cy + 150,
            (rw - 44) as u32,
            20,
            11.8,
            TEXT_SEC,
            false,
            false,
        );

        // Manual Zoom / Fit / Rotate Card
        self.card(rx, cy + 198, rw, 214, 16.0);
        self.text(
            UiStrings::page(st.config.language, "手动缩放与构图"),
            rx + 22,
            cy + 214,
            200,
            22,
            14.5,
            TEXT_PRI,
            true,
            false,
        );
        self.btn(
            (rx + rw - 114, cy + 212, 92, 26),
            UiStrings::page(st.config.language, "重置居中"),
            BG_CTRL,
            HitAction::Send(UiCommand::ResetMediaCrop),
        );

        self.text(
            UiStrings::page(st.config.language, "缩放比例"),
            rx + 22,
            cy + 248,
            100,
            20,
            12.5,
            TEXT_SEC,
            false,
            false,
        );
        self.text(
            &format!("{:.2}×", c.zoom),
            rx + rw - 76,
            cy + 248,
            54,
            20,
            13.0,
            ACCENT,
            true,
            false,
        );
        let zr = ((c.zoom - 0.5) / 2.5).clamp(0.0, 1.0);
        self.draw_slider(rx + 22, cy + 274, rw - 44, zr, SliderKind::MediaZoom);

        self.text(
            UiStrings::page(st.config.language, "适配模式"),
            rx + 22,
            cy + 304,
            80,
            20,
            12.5,
            TEXT_SEC,
            false,
            false,
        );
        let fits = [
            (
                UiStrings::page(st.config.language, "铺满 Cover"),
                c.fit == FitMode::Cover,
                HitAction::SetMediaFit(FitMode::Cover),
            ),
            (
                UiStrings::page(st.config.language, "完整 Contain"),
                c.fit == FitMode::Contain,
                HitAction::SetMediaFit(FitMode::Contain),
            ),
            (
                UiStrings::page(st.config.language, "拉伸 Stretch"),
                c.fit == FitMode::Stretch,
                HitAction::SetMediaFit(FitMode::Stretch),
            ),
        ];
        self.draw_seg_row(rx + 104, cy + 300, rw - 126, 28, &fits);

        self.text(
            UiStrings::page(st.config.language, "旋转角度"),
            rx + 22,
            cy + 340,
            80,
            20,
            12.5,
            TEXT_SEC,
            false,
            false,
        );
        let rots = [(0u16, "0°"), (90, "90°"), (180, "180°"), (270, "270°")];
        self.draw_seg_row(
            rx + 104,
            cy + 336,
            rw - 126,
            28,
            &rots
                .iter()
                .map(|(d, l)| (*l, c.rotation == *d, HitAction::SetMediaRot(*d)))
                .collect::<Vec<_>>(),
        );

        let osd_on = st.editor.theme().osd_enabled;
        self.btn(
            (rx + 22, cy + 374, 152, 28),
            if osd_on {
                UiStrings::page(st.config.language, "叠加数据：开启")
            } else {
                UiStrings::page(st.config.language, "叠加数据：关闭")
            },
            if osd_on { GREEN_BG } else { BG_CTRL },
            HitAction::Send(UiCommand::ToggleOsdOverlay),
        );
        self.btn(
            (rx + 186, cy + 374, 118, 28),
            UiStrings::page(st.config.language, "恢复默认背景"),
            [72, 38, 46],
            HitAction::Send(UiCommand::ClearMediaBackground),
        );
        let cap_lbl = if st.is_capturing {
            UiStrings::page(st.config.language, "停止抓屏")
        } else {
            UiStrings::page(st.config.language, "桌面区域捕捉")
        };
        self.btn(
            (rx + 316, cy + 374, 120, 28),
            cap_lbl,
            if st.is_capturing { CORAL_BG } else { BG_CTRL },
            HitAction::Send(if st.is_capturing {
                UiCommand::StopCapture
            } else {
                UiCommand::StartCapture(st.capture_region)
            }),
        );

        self.media_shelf(st, rx, cy + 428);
    }

    fn pager(&mut self, list: usize, total: usize, size: usize, x: i32, y: i32) -> usize {
        let pages = total.div_ceil(size).max(1);
        let page = self.library_pages[list].min(pages - 1);
        self.library_pages[list] = page;
        if pages > 1 {
            self.btn(
                (x, y, 26, 24),
                "<",
                BG_CTRL,
                HitAction::LibraryPage(list, (page + pages - 1) % pages),
            );
            self.text(
                &format!("{}/{}", page + 1, pages),
                x + 27,
                y,
                54,
                24,
                11.,
                TEXT_SEC,
                true,
                true,
            );
            self.btn(
                (x + 82, y, 26, 24),
                ">",
                BG_CTRL,
                HitAction::LibraryPage(list, (page + 1) % pages),
            );
        }
        page * size
    }

    fn media_shelf(&mut self, st: &UiSharedState, rx: i32, y: i32) {
        let lang = st.config.language;
        let rows = st
            .media_items
            .iter()
            .filter(|item| match self.media_filter {
                1 => item.favorite,
                2 => item.kind == MediaKind::Image,
                3 => item.kind == MediaKind::Gif,
                4 => item.kind == MediaKind::Video,
                _ => true,
            })
            .collect::<Vec<_>>();
        self.card(rx, y, 458, 224, 16.);
        let names = match lang {
            crate::Language::ZhCn => [
                "最近使用",
                "收藏",
                "图片",
                "GIF",
                "视频",
                "改名",
                "定位",
                "复制",
                "移除",
                "输入名称，回车保存",
            ],
            crate::Language::ZhTw => [
                "最近使用",
                "收藏",
                "圖片",
                "GIF",
                "影片",
                "改名",
                "定位",
                "複製",
                "移除",
                "輸入名稱，按 Enter",
            ],
            crate::Language::EnUs => [
                "Recent",
                "Favorites",
                "Images",
                "GIF",
                "Video",
                "Name",
                "Locate",
                "Copy",
                "Drop",
                "Type name + Enter",
            ],
        };
        self.text(
            &localized_format!(lang, "素材 ({})", "素材 ({})", "Media ({})", rows.len()),
            rx + 16,
            y + 9,
            94,
            24,
            13.,
            TEXT_PRI,
            true,
            false,
        );
        self.btn(
            (rx + 108, y + 9, 92, 24),
            &format!("{} >", names[self.media_filter]),
            ACCENT_DARK,
            HitAction::MediaFilter,
        );
        let offset = self.pager(0, rows.len(), 5, rx + 209, y + 9);
        if !st.is_capturing {
            let label = st.monitor_index.map_or_else(
                || "640×640".to_string(),
                |i| localized_format!(lang, "显示器 {}", "顯示器 {}", "Monitor {}", i + 1),
            );
            self.btn(
                (rx + 326, y + 9, 114, 24),
                &label,
                BG_CTRL,
                HitAction::Send(UiCommand::CycleMonitor),
            );
        }
        let visible = &rows[offset..rows.len().min(offset + 5)];
        if !visible
            .iter()
            .map(|item| &item.id)
            .eq(self.requested_thumbnails.iter())
        {
            self.requested_thumbnails = visible.iter().map(|item| item.id.clone()).collect();
            let _ = self.cmd_tx.send(UiCommand::MediaThumbnails(
                self.requested_thumbnails.clone(),
            ));
        }
        if rows.is_empty() {
            self.text(
                &localized_format!(
                    lang,
                    "此分类暂无素材",
                    "此分類暫無素材",
                    "No media in this category"
                ),
                rx + 16,
                y + 92,
                424,
                24,
                13.,
                TEXT_MUTED,
                false,
                true,
            );
        }
        for (i, item) in visible.iter().enumerate() {
            let ry = y + 40 + i as i32 * 34;
            let action = HitAction::Send(UiCommand::ApplyMediaItem(item.path.clone()));
            let hovered = self.is_hovered(rx + 14, ry, 188, 28);
            self.fill_rr(
                rx + 14,
                ry,
                188,
                28,
                7.,
                if hovered { BG_CTRL_HOVER } else { BG_CARD_ALT },
            );
            self.zones.push(HitZone {
                x: rx + 14,
                y: ry,
                w: 188,
                h: 28,
                action,
                hoverable: true,
            });
            if let Some(thumb) = st.media_thumbnails.get(&item.id) {
                self.blit_rgb(thumb, (48, 48), rx + 18, ry + 2, 24, 24);
            } else {
                let label = match item.kind {
                    MediaKind::Image => "IMG",
                    MediaKind::Gif => "GIF",
                    MediaKind::Video => "VID",
                };
                self.text(label, rx + 15, ry, 30, 28, 10., VIOLET, true, true);
            }
            let editing = self.rename_media.as_ref().filter(|(id, _)| id == &item.id);
            let label = editing.map_or(item.name.as_str(), |(_, v)| {
                if v.is_empty() {
                    names[9]
                } else {
                    v.as_str()
                }
            });
            self.text(
                &shelf_label(label, 19),
                rx + 48,
                ry,
                150,
                28,
                12.,
                if editing.is_some() { ACCENT } else { TEXT_PRI },
                false,
                false,
            );
            self.btn(
                (rx + 207, ry, 29, 28),
                if item.favorite { "★" } else { "☆" },
                if item.favorite { ACCENT_DARK } else { BG_CTRL },
                HitAction::Send(UiCommand::FavoriteMedia(item.id.clone())),
            );
            for (j, act) in [
                HitAction::RenameMedia(item.id.clone()),
                HitAction::Send(UiCommand::RelinkMedia(
                    item.id.clone(),
                    item.kind == MediaKind::Video,
                )),
                HitAction::Send(UiCommand::CopyMedia(item.id.clone())),
                HitAction::Send(UiCommand::DeleteMediaItem(item.id.clone())),
            ]
            .into_iter()
            .enumerate()
            {
                self.btn(
                    (rx + 241 + 51 * j as i32, ry, 47, 28),
                    names[5 + j],
                    if j == 3 { CORAL_BG } else { BG_CTRL },
                    act,
                );
            }
        }
    }

    // ─── Tab 3: 自由排版 (Clean 3-Tab Theme Studio) ───────────────────────────
    pub(super) fn draw_editor(&mut self, st: &UiSharedState, s: &UiStrings, cx: i32, cy: i32) {
        self.text(
            UiStrings::page(st.config.language, "自由排版工作室"),
            cx,
            cy,
            400,
            34,
            26.0,
            TEXT_PRI,
            true,
            false,
        );
        self.btn(
            (cx + 210, cy + 2, 180, 30),
            UiStrings::page(st.config.language, "文字 / 指标"),
            BG_CTRL,
            HitAction::EditField(4),
        );
        if let Some(w) = st.editor.selected_widget().filter(|w| {
            st.mirx_active_name.is_none() && !w.options.locked && w.kind.supports_range()
        }) {
            self.btn(
                (cx + 400, cy + 2, 210, 30),
                UiStrings::page(st.config.language, "量程 min,max"),
                BG_CTRL,
                HitAction::EditField(5),
            );
            let current = w
                .options
                .warn_at
                .map_or_else(|| "—".to_string(), |ratio| format!("{:.2}%", ratio * 100.));
            self.btn(
                (cx + 620, cy + 2, 218, 30),
                &format!(
                    "{}  {}",
                    UiStrings::page(st.config.language, "组件告警"),
                    current
                ),
                BG_CTRL,
                HitAction::EditField(6),
            );
        } else {
            let msg = if st.mirx_active_name.is_some() {
                "动态主题 · 温度告警见系统设置"
            } else {
                "选择未锁定的数值组件以设置量程和告警"
            };
            self.text(
                UiStrings::page(st.config.language, msg),
                cx + 400,
                cy + 2,
                438,
                30,
                12.5,
                TEXT_MUTED,
                false,
                false,
            );
        }

        // Left: Draggable Bezel Canvas
        let px = cx + 16;
        let py = cy + 68;
        self.draw_bezel_preview(st, px, py);
        let (x, y, w, h) = self.viewport.bounds(px, py);
        let theme = st.editor.theme();
        if st.mirx_active_name.is_none() && self.viewport.size == (theme.width, theme.height) {
            self.zones.push(HitZone {
                x,
                y,
                w,
                h,
                action: HitAction::CanvasDrag { ox: px, oy: py },
                hoverable: false,
            });
        }

        let sel_opt = st.editor.selected_widget().cloned();
        let sel_info = st.editor.selected_index_info();
        if st.mirx_active_name.is_none() {
            self.draw_editor_selection_overlay(&st.editor, px, py);
        }

        // Compact Layer Switcher & Quick Edit Strip below Canvas
        self.card(cx, py + 362, 352, 126, 14.0);
        let cur_lbl = match (&sel_opt, sel_info) {
            (Some(w), Some((i, n))) => format!("{i}/{n} · {}", w.id),
            _ => UiStrings::page(st.config.language, "未选中组件").to_string(),
        };
        self.btn(
            (cx + 14, py + 374, 62, 30),
            UiStrings::page(st.config.language, "< 上"),
            BG_CTRL,
            HitAction::EditorSelectNext(-1),
        );
        self.fill_rr(cx + 82, py + 374, 188, 30, 8.0, [15, 21, 32]);
        self.text(
            &cur_lbl,
            cx + 82,
            py + 374,
            188,
            30,
            12.5,
            ACCENT,
            true,
            true,
        );
        self.btn(
            (cx + 276, py + 374, 62, 30),
            UiStrings::page(st.config.language, "下 >"),
            BG_CTRL,
            HitAction::EditorSelectNext(1),
        );

        let vis_lbl = if sel_opt.as_ref().is_some_and(|w| !w.visible) {
            UiStrings::page(st.config.language, "显示")
        } else {
            UiStrings::page(st.config.language, "隐藏")
        };
        self.btn(
            (cx + 14, py + 412, 76, 28),
            UiStrings::page(st.config.language, "复制"),
            BG_CTRL,
            HitAction::EditorDuplicate,
        );
        self.btn(
            (cx + 96, py + 412, 76, 28),
            vis_lbl,
            BG_CTRL,
            HitAction::EditorToggleVisible,
        );
        self.btn(
            (cx + 178, py + 412, 76, 28),
            UiStrings::page(st.config.language, "删除"),
            [84, 34, 42],
            HitAction::EditorDelete,
        );
        self.btn(
            (cx + 260, py + 412, 78, 28),
            s.btn_osd_toggle,
            ACCENT_DARK,
            HitAction::EditorToggleOsd,
        );

        self.btn(
            (cx + 14, py + 448, 102, 28),
            s.btn_undo,
            BG_CTRL,
            HitAction::EditorUndo,
        );
        self.btn(
            (cx + 124, py + 448, 102, 28),
            s.btn_redo,
            BG_CTRL,
            HitAction::EditorRedo,
        );
        self.btn(
            (cx + 234, py + 448, 104, 28),
            if st.editor.is_dirty() {
                match st.config.language {
                    crate::Language::ZhCn => "* 保存主题",
                    crate::Language::ZhTw => "* 儲存主題",
                    crate::Language::EnUs => "* Save theme",
                }
            } else {
                UiStrings::page(st.config.language, "保存主题")
            },
            [20, 92, 58],
            HitAction::EditorSave,
        );

        let (wheel, fit) = match st.config.language {
            crate::Language::ZhCn => ("滚轮缩放", "适应画布"),
            crate::Language::ZhTw => ("滾輪縮放", "符合畫布"),
            crate::Language::EnUs => ("Wheel to zoom", "Fit canvas"),
        };
        self.text(
            &format!(
                "{} × {}   ·   {wheel}   {}×",
                theme.width,
                theme.height,
                self.viewport.magnification()
            ),
            cx + 14,
            py + 338,
            220,
            22,
            12.,
            TEXT_MUTED,
            false,
            false,
        );
        self.btn(
            (cx + 234, py + 338, 104, 22),
            fit,
            BG_CTRL,
            HitAction::FitCanvas,
        );

        if let Some(ref notice) = st.last_save_notice {
            let (msg, error) = notice.label(st.config.language);
            let tc = if error { CORAL } else { GREEN };
            self.text(&msg, cx + 6, py + 498, 340, 20, 12.0, tc, false, true);
        }

        self.btn(
            (cx + 8, py + 524, 76, 30),
            if self.guides {
                UiStrings::page(st.config.language, "吸附开")
            } else {
                UiStrings::page(st.config.language, "吸附")
            },
            BG_CTRL,
            HitAction::Snap,
        );
        self.btn(
            (cx + 92, py + 524, 76, 30),
            if st.pause_stream {
                UiStrings::page(st.config.language, "恢复推送")
            } else {
                UiStrings::page(st.config.language, "暂停推送")
            },
            BG_CTRL,
            HitAction::Pause,
        );
        self.btn(
            (cx + 176, py + 524, 76, 30),
            if sel_opt.as_ref().is_some_and(|w| w.options.locked) {
                UiStrings::page(st.config.language, "解锁")
            } else {
                UiStrings::page(st.config.language, "锁定")
            },
            BG_CTRL,
            HitAction::Lock,
        );
        self.btn(
            (cx + 260, py + 524, 80, 30),
            UiStrings::page(st.config.language, "切换样式"),
            BG_CTRL,
            HitAction::Variant,
        );
        // Right: Spacious 3-Tab Segmented Inspector
        let rx = cx + 382;
        let rw = 458;
        let tabs = [
            (
                UiStrings::page(st.config.language, "样式与数据"),
                self.editor_tab == EditorSubTab::Style,
                HitAction::EditorTab(EditorSubTab::Style),
            ),
            (
                UiStrings::page(st.config.language, "添加组件"),
                self.editor_tab == EditorSubTab::Add,
                HitAction::EditorTab(EditorSubTab::Add),
            ),
            (
                UiStrings::page(st.config.language, "主题管理"),
                self.editor_tab == EditorSubTab::Themes,
                HitAction::EditorTab(EditorSubTab::Themes),
            ),
        ];
        self.draw_seg_row(rx, cy + 52, rw, 36, &tabs);

        self.card(rx, cy + 102, rw, 536, 16.0);
        match self.editor_tab {
            EditorSubTab::Style => self.draw_editor_style(st, &sel_opt, rx, cy + 102, rw),
            EditorSubTab::Add => self.draw_editor_add(st, rx, cy + 102, rw),
            EditorSubTab::Themes => self.draw_editor_themes(st, rx, cy + 102, rw),
        }
    }

    pub(super) fn draw_editor_style(
        &mut self,
        st: &UiSharedState,
        sel_opt: &Option<aigo_render::OsdWidget>,
        rx: i32,
        ry: i32,
        rw: i32,
    ) {
        if let Some(sel) = sel_opt {
            if matches!(
                sel.kind,
                WidgetKind::ProgressBar { .. }
                    | WidgetKind::ArcGauge { .. }
                    | WidgetKind::Sparkline { .. }
            ) {
                let label = localized_format!(st.config.language, "平滑", "平滑", "Smooth");
                self.btn(
                    (rx + rw - 112, ry + 14, 90, 26),
                    &label,
                    if sel.options.smooth {
                        ACCENT_DARK
                    } else {
                        BG_CTRL
                    },
                    HitAction::ToggleSmoothing,
                );
            }
            if metrics::searchable(&sel.kind) {
                if let Some((4, query)) = self.field.clone() {
                    let matches = metrics::results(&query, &sel.kind);
                    self.text(
                        &localized_format!(
                            st.config.language,
                            "搜索指标 · {}",
                            "搜尋指標 · {}",
                            "Find metric · {}",
                            matches.len()
                        ),
                        rx + 22,
                        ry + 20,
                        210,
                        20,
                        13.,
                        TEXT_SEC,
                        true,
                        false,
                    );
                    self.fill_rr(rx + 22, ry + 52, rw - 44, 36, 8., BG_CTRL);
                    self.text(
                        &format!("{}|", shelf_label(&query, 42)),
                        rx + 34,
                        ry + 52,
                        390,
                        36,
                        14.,
                        ACCENT,
                        true,
                        false,
                    );
                    for (i, &key) in matches.iter().take(9).enumerate() {
                        self.btn(
                            (rx + 22, ry + 101 + i as i32 * 42, rw - 44, 34),
                            &format!("{}    ·    {key}", metrics::label(key, st.config.language)),
                            if i == 0 { ACCENT_DARK } else { BG_CTRL },
                            HitAction::BindMetric(key),
                        );
                    }
                    self.text(
                        &localized_format!(
                            st.config.language,
                            "输入名称或键名筛选。回车选首项，Esc 取消",
                            "輸入名稱或鍵名篩選。Enter 選擇首項，Esc 取消",
                            "Filter by name or key. Enter selects first. Esc cancels."
                        ),
                        rx + 22,
                        ry + 486,
                        410,
                        28,
                        12.,
                        TEXT_MUTED,
                        false,
                        true,
                    );
                    return;
                }
                self.zones.push(HitZone {
                    x: rx + 100,
                    y: ry + 48,
                    w: rw - 200,
                    h: 34,
                    action: HitAction::EditField(4),
                    hoverable: true,
                });
            }
        }
        // Metric Binding
        self.text(
            UiStrings::page(st.config.language, "绑定硬件指标"),
            rx + 22,
            ry + 20,
            200,
            20,
            13.0,
            TEXT_SEC,
            true,
            false,
        );
        let metric_name = sel_opt
            .as_ref()
            .map(|w| match &w.kind {
                WidgetKind::Metric { key, .. }
                | WidgetKind::ProgressBar { key, .. }
                | WidgetKind::ArcGauge { key, .. }
                | WidgetKind::Sparkline { key, .. } => metrics::label(key, st.config.language),
                WidgetKind::Clock { .. } => UiStrings::page(st.config.language, "实时时钟"),
                WidgetKind::Label { .. } => UiStrings::page(st.config.language, "固定文字"),
                WidgetKind::Rect { .. } => UiStrings::page(st.config.language, "背景卡片框"),
            })
            .unwrap_or(UiStrings::page(st.config.language, "请先选中组件"));
        self.btn(
            (rx + 22, ry + 48, 70, 34),
            UiStrings::page(st.config.language, "< 上项"),
            BG_CTRL,
            HitAction::EditorMetricCycle(-1),
        );
        self.fill_rr(rx + 100, ry + 48, rw - 200, 34, 9.0, [14, 19, 30]);
        self.text(
            metric_name,
            rx + 100,
            ry + 48,
            (rw - 200) as u32,
            34,
            14.0,
            ACCENT,
            true,
            true,
        );
        self.btn(
            (rx + rw - 92, ry + 48, 70, 34),
            UiStrings::page(st.config.language, "下项 >"),
            BG_CTRL,
            HitAction::EditorMetricCycle(1),
        );

        // Font Family
        self.text(
            UiStrings::page(st.config.language, "字体与字重"),
            rx + 22,
            ry + 102,
            200,
            20,
            13.0,
            TEXT_SEC,
            true,
            false,
        );
        let font_lbl = sel_opt
            .as_ref()
            .map(|w| font_family_label(&w.font_family))
            .unwrap_or(UiStrings::page(st.config.language, "微软雅黑 / Segoe"));
        let is_bold = sel_opt.as_ref().map(|w| w.bold).unwrap_or(true);
        self.btn(
            (rx + 22, ry + 130, 62, 34),
            "<",
            BG_CTRL,
            HitAction::EditorFontCycle(-1),
        );
        self.fill_rr(rx + 92, ry + 130, 204, 34, 9.0, [14, 19, 30]);
        self.text(
            font_lbl,
            rx + 92,
            ry + 130,
            204,
            34,
            13.0,
            TEXT_PRI,
            true,
            true,
        );
        self.btn(
            (rx + 304, ry + 130, 62, 34),
            ">",
            BG_CTRL,
            HitAction::EditorFontCycle(1),
        );
        self.btn(
            (rx + 374, ry + 130, 62, 34),
            if is_bold {
                UiStrings::page(st.config.language, "粗体")
            } else {
                UiStrings::page(st.config.language, "常规")
            },
            if is_bold { ACCENT_DARK } else { BG_CTRL },
            HitAction::EditorToggleBold,
        );

        // Context-Sensitive Style Slider
        let (p_label, p_val, p_ratio) = sel_opt
            .as_ref()
            .map(|w| match &w.kind {
                WidgetKind::Label { font_size, .. }
                | WidgetKind::Metric { font_size, .. }
                | WidgetKind::Clock { font_size, .. } => {
                    let px = normalize_font_px(*font_size);
                    (
                        UiStrings::page(st.config.language, "文字字号"),
                        format!("{} px", px as u16),
                        ((px - 10.0) / 62.0).clamp(0.0, 1.0),
                    )
                }
                WidgetKind::ArcGauge { thickness, .. } => (
                    UiStrings::page(st.config.language, "圆环粗细"),
                    format!("{thickness} px"),
                    ((*thickness as f32 - 4.0) / 20.0).clamp(0.0, 1.0),
                ),
                WidgetKind::Rect { alpha, .. } => (
                    UiStrings::page(st.config.language, "不透明度"),
                    format!("{alpha}"),
                    ((*alpha as f32 - 20.0) / 235.0).clamp(0.0, 1.0),
                ),
                WidgetKind::ProgressBar { border_radius, .. } => (
                    UiStrings::page(st.config.language, "进度圆角"),
                    format!("R {border_radius}"),
                    (*border_radius as f32 / 16.0).clamp(0.0, 1.0),
                ),
                WidgetKind::Sparkline { fill_alpha, .. } => (
                    UiStrings::page(st.config.language, "底色透明"),
                    format!("{fill_alpha}"),
                    ((*fill_alpha as f32 - 20.0) / 235.0).clamp(0.0, 1.0),
                ),
            })
            .unwrap_or((
                UiStrings::page(st.config.language, "样式参数"),
                "--".to_string(),
                0.0,
            ));
        self.text(
            p_label,
            rx + 22,
            ry + 184,
            120,
            20,
            13.0,
            TEXT_SEC,
            true,
            false,
        );
        self.text(
            &p_val,
            rx + rw - 82,
            ry + 184,
            60,
            20,
            13.0,
            ACCENT,
            true,
            false,
        );
        self.draw_slider(
            rx + 22,
            ry + 212,
            rw - 44,
            p_ratio,
            SliderKind::WidgetStyleParam,
        );

        // 10 Circular Color Dots with Active White Ring
        self.text(
            UiStrings::page(st.config.language, "组件配色"),
            rx + 22,
            ry + 250,
            200,
            20,
            13.0,
            TEXT_SEC,
            true,
            false,
        );
        let active_col = sel_opt.as_ref().map(|w| match &w.kind {
            WidgetKind::Label { color, .. }
            | WidgetKind::Metric { color, .. }
            | WidgetKind::ArcGauge { color, .. }
            | WidgetKind::Clock { color, .. }
            | WidgetKind::Sparkline { color, .. }
            | WidgetKind::Rect { color, .. } => *color,
            WidgetKind::ProgressBar { fill_color, .. } => *fill_color,
        });
        for (i, &col) in COLOR_PALETTE.iter().enumerate() {
            let cx_d = rx + 24 + i as i32 * 41;
            let cy_d = ry + 278;
            if active_col == Some(col) {
                self.stroke_rr((cx_d - 3, cy_d - 3, 34, 34), 17.0, TEXT_PRI, 2.0);
            }
            self.fill_rr(cx_d, cy_d, 28, 28, 14.0, col);
            self.zones.push(HitZone {
                x: cx_d - 2,
                y: cy_d - 2,
                w: 32,
                h: 32,
                action: HitAction::EditorColor(col),
                hoverable: true,
            });
        }

        // Precision Position / Alignment / Size Controls
        let step = self.nudge_step;
        self.text(
            UiStrings::page(st.config.language, "位置微调与尺寸"),
            rx + 22,
            ry + 328,
            200,
            20,
            13.0,
            TEXT_SEC,
            true,
            false,
        );
        self.btn(
            (rx + 22, ry + 356, 76, 34),
            UiStrings::page(st.config.language, "← 左"),
            BG_CTRL,
            HitAction::EditorMove(-step, 0),
        );
        self.btn(
            (rx + 106, ry + 356, 76, 34),
            UiStrings::page(st.config.language, "右 →"),
            BG_CTRL,
            HitAction::EditorMove(step, 0),
        );
        self.btn(
            (rx + 190, ry + 356, 76, 34),
            UiStrings::page(st.config.language, "↑ 上"),
            BG_CTRL,
            HitAction::EditorMove(0, -step),
        );
        self.btn(
            (rx + 274, ry + 356, 76, 34),
            UiStrings::page(st.config.language, "下 ↓"),
            BG_CTRL,
            HitAction::EditorMove(0, step),
        );
        self.btn(
            (rx + 358, ry + 356, 78, 34),
            UiStrings::page(st.config.language, "水平居中"),
            ACCENT_DARK,
            HitAction::EditorCenterX,
        );

        let steps = [(1, "1px"), (4, "4px"), (10, "10px")];
        self.draw_seg_row(
            rx + 22,
            ry + 402,
            244,
            30,
            &steps
                .iter()
                .map(|(v, l)| (*l, step == *v, HitAction::EditorStep(*v)))
                .collect::<Vec<_>>(),
        );
        self.btn(
            (rx + 278, ry + 402, 76, 30),
            UiStrings::page(st.config.language, "上移层"),
            BG_CTRL,
            HitAction::EditorLayer(1),
        );
        self.btn(
            (rx + 362, ry + 402, 74, 30),
            UiStrings::page(st.config.language, "下移层"),
            BG_CTRL,
            HitAction::EditorLayer(-1),
        );

        self.btn(
            (rx + 22, ry + 448, 98, 32),
            UiStrings::page(st.config.language, "宽度 -"),
            BG_CTRL,
            HitAction::EditorResize(-12, 0),
        );
        self.btn(
            (rx + 128, ry + 448, 98, 32),
            UiStrings::page(st.config.language, "宽度 +"),
            BG_CTRL,
            HitAction::EditorResize(12, 0),
        );
        self.btn(
            (rx + 234, ry + 448, 98, 32),
            UiStrings::page(st.config.language, "高度 -"),
            BG_CTRL,
            HitAction::EditorResize(0, -10),
        );
        self.btn(
            (rx + 340, ry + 448, 96, 32),
            UiStrings::page(st.config.language, "高度 +"),
            BG_CTRL,
            HitAction::EditorResize(0, 10),
        );
        if let Some(sel) = sel_opt {
            if let Some((field, value)) = self.field.clone() {
                self.fill_rr(rx + 22, ry + 489, rw - 44, 32, 8., BG_CTRL);
                self.text(
                    &format!(
                        "{}   {}|  Enter",
                        [
                            "X",
                            "Y",
                            "W",
                            "H",
                            "Text / key",
                            "Min,max",
                            "0–100% (empty = off)"
                        ][field],
                        shelf_label(&value, if field == 6 { 12 } else { 32 })
                    ),
                    rx + 30,
                    ry + 489,
                    (rw - 60) as u32,
                    32,
                    14.,
                    ACCENT,
                    true,
                    false,
                );
            } else {
                for (i, (label, v)) in [
                    ("X", sel.x),
                    ("Y", sel.y),
                    ("W", sel.w as i32),
                    ("H", sel.h as i32),
                ]
                .iter()
                .enumerate()
                {
                    self.btn(
                        (rx + 22 + i as i32 * 105, ry + 489, 98, 32),
                        &format!("{label}  {v}"),
                        BG_CTRL,
                        HitAction::EditField(i),
                    );
                }
            }
        }
    }

    pub(super) fn draw_editor_add(&mut self, st: &UiSharedState, rx: i32, ry: i32, rw: i32) {
        self.text(
            UiStrings::page(st.config.language, "点击卡片向冷头画布添加新组件"),
            rx + 22,
            ry + 22,
            360,
            22,
            14.0,
            TEXT_PRI,
            true,
            false,
        );
        let cards = [
            (
                UiStrings::page(st.config.language, "+ 数值指标"),
                UiStrings::page(st.config.language, "CPU/GPU 频率、温度、功耗等"),
                [20, 62, 92],
                HitAction::EditorAddMetric,
            ),
            (
                UiStrings::page(st.config.language, "+ 圆形仪表"),
                UiStrings::page(st.config.language, "带弧形进度与大字数值"),
                [18, 70, 58],
                HitAction::EditorAddArc,
            ),
            (
                UiStrings::page(st.config.language, "+ 进度条"),
                UiStrings::page(st.config.language, "内存 / 显存 / 负载条"),
                [58, 52, 98],
                HitAction::EditorAddBar,
            ),
            (
                UiStrings::page(st.config.language, "+ 实时时钟"),
                UiStrings::page(st.config.language, "HH:MM:SS 大字时间"),
                [38, 52, 86],
                HitAction::EditorAddClock,
            ),
            (
                UiStrings::page(st.config.language, "+ 趋势曲线"),
                UiStrings::page(st.config.language, "实时负载波动折线"),
                [24, 62, 88],
                HitAction::EditorAddSpark,
            ),
            (
                UiStrings::page(st.config.language, "+ 半透明底板"),
                UiStrings::page(st.config.language, "衬托文字提升视频可读性"),
                [36, 44, 62],
                HitAction::EditorAddCard,
            ),
        ];
        for (i, (title, desc, col, act)) in cards.iter().enumerate() {
            let x = rx + 22 + (i as i32 % 2) * 214;
            let y = ry + 62 + (i as i32 / 2) * 96;
            let hov = self.is_hovered(x, y, 200, 82);
            self.fill_rr(
                x,
                y,
                200,
                82,
                12.0,
                if hov { lighten(*col, 12) } else { *col },
            );
            self.stroke_rr((x, y, 200, 82), 12.0, BORDER_SUBTLE, 1.0);
            self.text(title, x + 16, y + 18, 168, 24, 15.0, TEXT_PRI, true, false);
            self.text(
                desc,
                x + 16,
                y + 48,
                168,
                20,
                11.5,
                [205, 220, 240],
                false,
                false,
            );
            self.zones.push(HitZone {
                x,
                y,
                w: 200,
                h: 82,
                action: act.clone(),
                hoverable: true,
            });
        }

        let labels = match st.config.language {
            crate::Language::ZhCn => ["+ 文字", "+ SVG", "+ 圆形遮罩", "+ 组合卡片"],
            crate::Language::ZhTw => ["+ 文字", "+ SVG", "+ 圓形遮罩", "+ 組合卡片"],
            crate::Language::EnUs => ["+ Text", "+ SVG", "+ Mask", "+ Card"],
        };
        for (i, label) in labels.iter().enumerate() {
            self.btn(
                (rx + 22 + i as i32 * 106, ry + 352, 96, 34),
                label,
                BG_CTRL,
                HitAction::AddDecoration(i as u8),
            );
        }
        self.btn(
            (rx + 22, ry + 402, 132, 38),
            UiStrings::page(st.config.language, "图片 / GIF"),
            [0, 118, 166],
            HitAction::Send(UiCommand::PickImageOrGif),
        );
        self.btn(
            (rx + 164, ry + 402, 132, 38),
            UiStrings::page(st.config.language, "视频自动循环"),
            [72, 78, 168],
            HitAction::Send(UiCommand::PickVideo),
        );
        self.btn(
            (rx + 306, ry + 402, 130, 38),
            UiStrings::page(st.config.language, "清空全部组件"),
            [92, 36, 44],
            HitAction::EditorClear,
        );

        self.btn(
            (rx + 22, ry + 454, 98, 34),
            UiStrings::page(st.config.language, "纯黑"),
            [0, 0, 0],
            HitAction::EditorBgColor([0, 0, 0]),
        );
        self.stroke_rr((rx + 22, ry + 454, 98, 34), 10.0, BORDER_SUBTLE, 1.0);
        self.btn(
            (rx + 130, ry + 454, 98, 34),
            UiStrings::page(st.config.language, "深海蓝"),
            [10, 18, 32],
            HitAction::EditorBgColor([10, 18, 32]),
        );
        self.stroke_rr((rx + 130, ry + 454, 98, 34), 10.0, BORDER_SUBTLE, 1.0);
        self.btn(
            (rx + 238, ry + 454, 98, 34),
            UiStrings::page(st.config.language, "石墨灰"),
            [24, 28, 38],
            HitAction::EditorBgColor([24, 28, 38]),
        );
        self.btn(
            (rx + 346, ry + 454, rw - 368, 34),
            UiStrings::page(st.config.language, "青暗"),
            [6, 24, 34],
            HitAction::EditorBgColor([6, 24, 34]),
        );
    }

    pub(super) fn draw_editor_themes(&mut self, st: &UiSharedState, rx: i32, ry: i32, rw: i32) {
        self.text(
            UiStrings::page(st.config.language, "主题文件管理"),
            rx + 22,
            ry + 20,
            200,
            22,
            14.5,
            TEXT_PRI,
            true,
            false,
        );
        self.btn(
            (rx + rw - 112, ry + 18, 90, 28),
            UiStrings::page(st.config.language, "打开目录"),
            BG_CTRL,
            HitAction::Send(UiCommand::OpenThemesFolder),
        );

        let dir_txt = shorten_path_tail(&st.config.theme_dir.to_string_lossy(), 44);
        self.fill_rr(rx + 22, ry + 54, rw - 44, 30, 8.0, [14, 19, 30]);
        self.text(
            &dir_txt,
            rx + 32,
            ry + 54,
            (rw - 64) as u32,
            30,
            11.5,
            TEXT_SEC,
            false,
            false,
        );

        self.btn(
            (rx + 22, ry + 98, 100, 36),
            UiStrings::page(st.config.language, "保存覆盖"),
            [20, 96, 60],
            HitAction::EditorSave,
        );
        self.btn(
            (rx + 130, ry + 98, 106, 36),
            UiStrings::page(st.config.language, "另存新主题"),
            [18, 86, 124],
            HitAction::Send(UiCommand::SaveThemeAsNew),
        );
        self.btn(
            (rx + 244, ry + 98, 92, 36),
            UiStrings::page(st.config.language, "导出 JSON"),
            BG_CTRL,
            HitAction::Send(UiCommand::ExportThemeDialog),
        );
        self.btn(
            (rx + 344, ry + 98, 92, 36),
            UiStrings::page(st.config.language, "导入 JSON"),
            BG_CTRL,
            HitAction::Send(UiCommand::ImportThemeDialog),
        );

        self.text(
            &localized_format!(
                st.config.language,
                "已保存主题（{}）",
                "已儲存主題（{}）",
                "Saved themes ({})",
                st.saved_themes.len()
            ),
            rx + 22,
            ry + 150,
            240,
            20,
            13.0,
            TEXT_SEC,
            true,
            false,
        );
        if st.saved_themes.is_empty() {
            self.text(
                UiStrings::page(
                    st.config.language,
                    "暂无已保存主题，点击“另存新主题”即可生成 JSON 文件。",
                ),
                rx + 22,
                ry + 190,
                (rw - 44) as u32,
                24,
                12.2,
                TEXT_MUTED,
                false,
                true,
            );
        } else {
            let start = self.pager(1, st.saved_themes.len(), 4, rx + rw - 130, ry + 146);
            for (i, (label, path)) in st.saved_themes.iter().skip(start).take(4).enumerate() {
                let iy = ry + 178 + i as i32 * 36;
                let active = st.mirx_active_name.is_none() && st.editor.theme().id == *label;
                let hov = self.is_hovered(rx + 22, iy, rw - 102, 30);
                self.fill_rr(
                    rx + 22,
                    iy,
                    rw - 102,
                    30,
                    8.0,
                    if active {
                        ACCENT_DARK
                    } else if hov {
                        BG_CTRL_HOVER
                    } else {
                        BG_CARD_ALT
                    },
                );
                let extension = if path.ends_with("layout.json")
                    && path
                        .parent()
                        .is_some_and(|p| p.extension().is_some_and(|ext| ext == "aigo"))
                {
                    "aigo"
                } else {
                    "json"
                };
                self.text(
                    &shelf_label(&format!("{label}.{extension}"), 39),
                    rx + 34,
                    iy,
                    (rw - 126) as u32,
                    30,
                    12.5,
                    if active { ACCENT } else { TEXT_PRI },
                    active,
                    false,
                );
                self.zones.push(HitZone {
                    x: rx + 22,
                    y: iy,
                    w: rw - 102,
                    h: 30,
                    action: HitAction::Send(UiCommand::LoadSavedTheme(path.clone())),
                    hoverable: true,
                });
                self.btn(
                    (rx + rw - 72, iy, 50, 30),
                    UiStrings::page(st.config.language, "删"),
                    [82, 34, 42],
                    HitAction::Send(UiCommand::DeleteSavedTheme(path.clone())),
                );
            }
        }

        // Track B: Dynamic .mirx VM Modules
        self.fill_rect(rx + 22, ry + 332, rw - 44, 1, BORDER_CARD);
        self.text(
            &format!(
                ".mirx {} · R{} T{} N{} · {:.1} ms",
                st.mirx_themes.len(),
                st.vm_stats.0,
                st.vm_stats.1,
                st.vm_stats.2,
                st.render_ms
            ),
            rx + 22,
            ry + 344,
            240,
            22,
            13.0,
            VIOLET,
            true,
            false,
        );
        if st.mirx_active_name.is_some() {
            self.btn(
                (rx + rw - 160, ry + 341, 62, 26),
                UiStrings::page(st.config.language, "退出"),
                [82, 34, 42],
                HitAction::Send(UiCommand::UnloadMirx),
            );
        }
        self.btn(
            (rx + rw - 92, ry + 341, 70, 26),
            UiStrings::page(st.config.language, "热重载"),
            [62, 48, 112],
            HitAction::Send(UiCommand::ReloadMirx),
        );

        if st.mirx_themes.is_empty() {
            self.text(
                UiStrings::page(
                    st.config.language,
                    "未发现 .mirx 模块（可放入 themes/mirx/ 目录自动识别）",
                ),
                rx + 22,
                ry + 388,
                (rw - 44) as u32,
                24,
                11.8,
                TEXT_MUTED,
                false,
                true,
            );
        } else {
            let start = self.pager(2, st.mirx_themes.len(), 3, rx + rw - 130, ry + 493);
            for (i, entry) in st.mirx_themes.iter().skip(start).take(3).enumerate() {
                let my = ry + 378 + i as i32 * 38;
                let fname = format!("{}.mirx", entry.name);
                let active = st.mirx_active_name.is_some()
                    && st.config.active_mirx_path.as_ref() == Some(&entry.path);
                let hov = self.is_hovered(rx + 22, my, rw - 44, 32);
                self.fill_rr(
                    rx + 22,
                    my,
                    rw - 44,
                    32,
                    8.0,
                    if active {
                        [48, 38, 92]
                    } else if hov {
                        BG_CTRL_HOVER
                    } else {
                        BG_CARD_ALT
                    },
                );
                if active {
                    self.stroke_rr((rx + 22, my, rw - 44, 32), 8.0, VIOLET, 1.0);
                }
                self.text(
                    &shelf_label(&fname, 35),
                    rx + 34,
                    my,
                    (rw - 160) as u32,
                    32,
                    12.6,
                    if active { VIOLET } else { TEXT_PRI },
                    active,
                    false,
                );
                let badge = if active && st.vm_paused {
                    UiStrings::page(st.config.language, "已暂停")
                } else if active {
                    UiStrings::page(st.config.language, "运行中")
                } else {
                    UiStrings::page(st.config.language, "点击加载")
                };
                self.text(
                    badge,
                    rx + rw - 112,
                    my,
                    80,
                    32,
                    11.2,
                    if active && st.vm_paused {
                        CORAL
                    } else if active {
                        GREEN
                    } else {
                        TEXT_MUTED
                    },
                    active,
                    true,
                );
                self.zones.push(HitZone {
                    x: rx + 22,
                    y: my,
                    w: rw - 44,
                    h: 32,
                    action: HitAction::Send(UiCommand::LoadMirx(entry.path.clone())),
                    hoverable: true,
                });
            }
        }
        if let Some(ref err) = st.mirx_error {
            let short_err = shelf_label(err, 28);
            self.text(
                &short_err,
                rx + 22,
                ry + 500,
                (rw - 160) as u32,
                20,
                11.2,
                CORAL,
                false,
                false,
            );
        }
    }

    // ─── Tab 4: 硬件监控 (Grouped Live Data w/ Mini Bars | Specs) ────────────
    pub(super) fn draw_sysinfo(&mut self, st: &UiSharedState, cx: i32, cy: i32) {
        self.text(
            UiStrings::page(st.config.language, "硬件监控"),
            cx,
            cy,
            240,
            34,
            26.0,
            TEXT_PRI,
            true,
            false,
        );
        let tabs = [
            (
                UiStrings::page(st.config.language, "实时数据"),
                !self.sys_show_specs && !self.sys_show_sources,
                HitAction::SysSubTab(false),
            ),
            (
                UiStrings::page(st.config.language, "硬件规格详单"),
                self.sys_show_specs,
                HitAction::SysSubTab(true),
            ),
            (
                match st.config.language {
                    crate::Language::EnUs => "Sources",
                    crate::Language::ZhCn => "传感器来源",
                    crate::Language::ZhTw => "感測器來源",
                },
                self.sys_show_sources,
                HitAction::SensorSources,
            ),
        ];
        self.draw_seg_row(cx + 402, cy + 2, 438, 34, &tabs);
        if self.sys_show_sources {
            self.draw_sensor_sources(st, cx, cy);
            return;
        }
        if self.sys_show_specs {
            self.card(cx, cy + 54, 840, 480, 16.0);
            if st.adapters.len() > 1 && st.adapters.iter().all(|(id, _)| !id.is_empty()) {
                let current = st
                    .adapters
                    .iter()
                    .position(|(id, _)| Some(id) == st.config.gpu_id.as_ref())
                    .unwrap_or_default();
                let next = (current + 1) % st.adapters.len();
                let label = match st.config.language {
                    crate::Language::EnUs => "GPU after restart",
                    crate::Language::ZhCn => "重启后使用显卡",
                    crate::Language::ZhTw => "重新啟動後使用顯示卡",
                };
                self.btn(
                    (cx + 24, cy + 544, 792, 38),
                    &format!("{label}  #{}  {}    ›", current + 1, st.adapters[current].1),
                    BG_CTRL,
                    HitAction::Send(UiCommand::SelectGpu(st.adapters[next].0.clone())),
                );
            }
            let rows = [
                (
                    UiStrings::page(st.config.language, "处理器 (CPU)"),
                    localized_format!(
                        st.config.language,
                        "{} ({} 逻辑核心)",
                        "{} ({} 邏輯核心)",
                        "{} ({} threads)",
                        st.spec.cpu_brand,
                        st.spec.cpu_cores
                    ),
                ),
                (
                    UiStrings::page(st.config.language, "独立显卡 (GPU)"),
                    if st.telemetry.gpu_name.is_empty() {
                        st.spec.gpu_name.clone()
                    } else {
                        st.telemetry.gpu_name.clone()
                    },
                ),
                (
                    UiStrings::page(st.config.language, "驱动 / 显存"),
                    format!("{}  ·  {} MB", st.spec.gpu_driver, st.spec.gpu_vram_mb),
                ),
                (
                    UiStrings::page(st.config.language, "系统内存"),
                    format!(
                        "{} MB ({:.1} GB)",
                        st.spec.mem_total_mb,
                        st.spec.mem_total_mb as f32 / 1024.0
                    ),
                ),
                (
                    UiStrings::page(st.config.language, "主板型号"),
                    format!(
                        "{} {}",
                        st.spec.motherboard_vendor, st.spec.motherboard_product
                    ),
                ),
                (
                    UiStrings::page(st.config.language, "BIOS 版本"),
                    st.spec.bios_version.clone(),
                ),
                (
                    UiStrings::page(st.config.language, "操作系统"),
                    format!("{} (Build {})", st.spec.os_name, st.spec.os_build),
                ),
                (
                    UiStrings::page(st.config.language, "存储设备"),
                    st.spec.disks.join("  |  "),
                ),
            ];
            for (i, (k, v)) in rows.iter().enumerate() {
                let y = cy + 84 + i as i32 * 52;
                self.text(k, cx + 28, y, 160, 30, 13.5, TEXT_MUTED, false, false);
                self.text(v, cx + 196, y, 616, 30, 14.5, TEXT_PRI, true, false);
                if i < rows.len() - 1 {
                    self.fill_rect(cx + 28, y + 40, 784, 1, [30, 40, 58]);
                }
            }
            return;
        }

        let unit = st.config.temp_unit;
        type Section<'a> = (&'a str, [(&'a str, &'a str, [u8; 3]); 4]);
        let sections: [Section; 3] = [
            (
                UiStrings::page(st.config.language, "处理器 · CPU"),
                [
                    (
                        UiStrings::page(st.config.language, "CPU 占用"),
                        "cpu_usage",
                        ACCENT,
                    ),
                    (
                        UiStrings::page(st.config.language, "CPU 频率"),
                        "cpu_freq",
                        [92, 200, 255],
                    ),
                    (
                        UiStrings::page(st.config.language, "CPU 温度*"),
                        "cpu_temp",
                        AMBER,
                    ),
                    (
                        UiStrings::page(st.config.language, "CPU 功耗*"),
                        "cpu_power",
                        [255, 160, 92],
                    ),
                ],
            ),
            (
                UiStrings::page(st.config.language, "显卡 · GPU"),
                [
                    (
                        UiStrings::page(st.config.language, "GPU 温度"),
                        "gpu_temp",
                        GREEN,
                    ),
                    (
                        UiStrings::page(st.config.language, "GPU 负载"),
                        "gpu_usage",
                        [80, 232, 178],
                    ),
                    (
                        UiStrings::page(st.config.language, "GPU 功耗"),
                        "gpu_power",
                        AMBER,
                    ),
                    (
                        UiStrings::page(st.config.language, "核心频率"),
                        "gpu_freq",
                        ACCENT,
                    ),
                ],
            ),
            (
                UiStrings::page(st.config.language, "显存 / 内存 / 网络"),
                [
                    (
                        UiStrings::page(st.config.language, "显存用量"),
                        "gpu_mem",
                        VIOLET,
                    ),
                    (
                        UiStrings::page(st.config.language, "内存占用"),
                        "mem_usage",
                        [122, 166, 255],
                    ),
                    (
                        UiStrings::page(st.config.language, "网络下行"),
                        "net_rx",
                        [96, 208, 255],
                    ),
                    (
                        UiStrings::page(st.config.language, "网络上行"),
                        "net_tx",
                        [255, 142, 112],
                    ),
                ],
            ),
        ];

        for (s_idx, (heading, items)) in sections.iter().enumerate() {
            let sy = cy + 56 + s_idx as i32 * 160;
            self.text(heading, cx + 4, sy, 300, 22, 13.5, TEXT_SEC, true, false);
            for (i, (lbl, key, col)) in items.iter().enumerate() {
                let x = cx + i as i32 * 213;
                let y = sy + 28;
                self.card(x, y, 200, 112, 14.0);
                self.text(lbl, x + 16, y + 14, 168, 20, 12.5, TEXT_MUTED, false, false);
                let val = st.telemetry.metric_by_key(key, unit);
                let fsz = if val.len() >= 9 { 21.0 } else { 28.0 };
                self.text(&val, x + 16, y + 40, 168, 38, fsz, *col, true, false);
                // Mini sleek progress bar inside each card
                let ratio = st.telemetry.metric_ratio_by_key(key);
                self.fill_rr(x + 16, y + 90, 168, 6, 3.0, [26, 36, 54]);
                let fw = (168.0 * ratio).round() as i32;
                if fw >= 3 {
                    self.fill_rr(x + 16, y + 90, fw, 6, 3.0, *col);
                }
            }
        }

        // Sensor Bridge Status Banner
        self.card(cx, cy + 544, 839, 76, 14.0);
        let extra = localized_format!(
            st.config.language,
            "已运行 {}  ·  显存频率 {}  ·  GPU 风扇 {}  ·  档位 {}  ·  水泵* {}  ·  磁盘 {}",
            "已運行 {}  ·  顯存頻率 {}  ·  GPU 風扇 {}  ·  檔位 {}  ·  水泵* {}  ·  磁盤 {}",
            "Up {} · VRAM {} · Fan {} · State {} · Pump* {} · Disk {}",
            st.telemetry.metric_by_key("uptime", unit),
            st.telemetry.metric_by_key("gpu_mem_freq", unit),
            st.telemetry.metric_by_key("gpu_fan", unit),
            st.telemetry.metric_by_key("gpu_pstate", unit),
            st.telemetry.metric_by_key("pump_rpm", unit),
            st.telemetry.metric_by_key("disk_usage", unit),
        );
        self.text(
            &extra,
            cx + 20,
            cy + 558,
            800,
            22,
            13.0,
            TEXT_PRI,
            false,
            false,
        );
        let (b_msg, b_col) = match st.telemetry.sensor_source.as_deref() {
            Some(src) => (localized_format!(st.config.language, "传感器桥接已连接：{src}（严格只读，永不写入风扇/水泵控制器）","傳感器橋接已連接：{src}（嚴格只讀，永不寫入風扇/水泵控制器）","Read-only source · {src}"), GREEN),
            None => (UiStrings::page(st.config.language,"未检测到 CPU 温度源：开启 HWiNFO64 / AIDA64 / MSI Afterburner / LibreHardwareMonitor 共享内存或 Web 服务即可自动读取").to_string(), AMBER),
        };
        self.text(
            &b_msg,
            cx + 20,
            cy + 586,
            800,
            20,
            11.8,
            b_col,
            false,
            false,
        );
    }

    // ─── Tab 5: 系统与诊断 (Settings | Diagnostics & Memory Breakdown) ────────
    pub(super) fn draw_settings(&mut self, st: &UiSharedState, cx: i32, cy: i32) {
        let l = UiStrings::preferences(st.config.language);
        let toggle = |i: usize, b: bool| format!("{}  {}", l[i], l[if b { 10 } else { 11 }]);
        self.text(l[0], cx, cy, 240, 34, 26.0, TEXT_PRI, true, false);
        let tabs = [
            (
                l[1],
                !self.settings_show_diag,
                HitAction::SettingsSubTab(false),
            ),
            (
                l[2],
                self.settings_show_diag,
                HitAction::SettingsSubTab(true),
            ),
        ];
        self.draw_seg_row(cx + 560, cy + 2, 280, 34, &tabs);

        if !self.settings_show_diag {
            self.card(cx, cy + 54, 840, 268, 16.0);
            self.text(l[3], cx + 24, cy + 72, 200, 22, 14.5, TEXT_PRI, true, false);
            self.btn(
                (cx + 24, cy + 108, 250, 42),
                &format!("{}  {}", l[4], st.config.language.label()),
                BG_CTRL,
                HitAction::Send(UiCommand::SetLanguage(st.config.language.next())),
            );
            let next_unit = match st.config.temp_unit {
                TempUnit::Celsius => TempUnit::Fahrenheit,
                TempUnit::Fahrenheit => TempUnit::Celsius,
            };
            self.btn(
                (cx + 292, cy + 108, 250, 42),
                &format!("{}  {}", l[5], st.config.temp_unit.suffix()),
                BG_CTRL,
                HitAction::Send(UiCommand::SetTempUnit(next_unit)),
            );
            let next_rate = match st.config.sample_rate {
                SampleRate::Low => SampleRate::Mid,
                SampleRate::Mid => SampleRate::High,
                SampleRate::High => SampleRate::Low,
            };
            self.btn(
                (cx + 560, cy + 108, 256, 42),
                &format!("{}  {}", l[6], st.config.sample_rate.as_str()),
                BG_CTRL,
                HitAction::Send(UiCommand::SetSampleRate(next_rate)),
            );

            self.btn(
                (cx + 24, cy + 170, 250, 42),
                &toggle(7, st.config.sleep_on_lock),
                if st.config.sleep_on_lock {
                    GREEN_BG
                } else {
                    BG_CTRL
                },
                HitAction::Send(UiCommand::ToggleSleepOnLock),
            );
            self.btn(
                (cx + 292, cy + 170, 250, 42),
                &toggle(8, st.config.autostart),
                if st.config.autostart {
                    GREEN_BG
                } else {
                    BG_CTRL
                },
                HitAction::Send(UiCommand::ToggleAutostart),
            );
            self.btn(
                (cx + 560, cy + 170, 256, 42),
                &toggle(9, st.config.minimize_to_tray),
                if st.config.minimize_to_tray {
                    GREEN_BG
                } else {
                    BG_CTRL
                },
                HitAction::Send(UiCommand::ToggleMinimizeToTray),
            );

            self.text(
                l[12],
                cx + 218,
                cy + 72,
                598,
                22,
                12.2,
                TEXT_MUTED,
                false,
                false,
            );
            let limit = st.config.temperature_alert_c;
            let title = UiStrings::page(st.config.language, "温度告警");
            self.btn(
                (cx + 24, cy + 223, 250, 36),
                &format!("{}  {}", title, l[if limit.is_some() { 10 } else { 11 }]),
                if st.temperature_hot == Some(true) {
                    CORAL_BG
                } else if limit.is_some() {
                    GREEN_BG
                } else {
                    BG_CTRL
                },
                HitAction::Send(UiCommand::ToggleTemperatureAlert),
            );
            if let Some(c) = limit {
                let unit = st.config.temp_unit;
                self.text(
                    &format!("{:.0} {}", unit.convert_from_c(c.into()), unit.suffix()),
                    cx + 348,
                    cy + 223,
                    138,
                    36,
                    15.,
                    TEXT_PRI,
                    true,
                    true,
                );
                for (x, delta, label) in [(292, -1, "−"), (494, 1, "+")] {
                    if (40..=115).contains(&(i16::from(c) + i16::from(delta))) {
                        self.btn(
                            (cx + x, cy + 223, 48, 36),
                            label,
                            BG_CTRL,
                            HitAction::Send(UiCommand::AdjustTemperatureAlert(delta)),
                        );
                    }
                }
                let (msg, color) = match st.temperature_hot {
                    Some(true) => ("高温 · 顶部警示中", CORAL),
                    Some(false) => ("监测中 · 连续 3 次触发", TEXT_SEC),
                    None => ("等待温度数据", AMBER),
                };
                self.text(
                    UiStrings::page(st.config.language, msg),
                    cx + 560,
                    cy + 223,
                    256,
                    36,
                    13.,
                    color,
                    true,
                    false,
                );
            } else {
                self.text(
                    UiStrings::page(
                        st.config.language,
                        "CPU 或 GPU 持续高温时，在画面顶部显示警示条",
                    ),
                    cx + 292,
                    cy + 223,
                    524,
                    36,
                    13.,
                    TEXT_SEC,
                    false,
                    false,
                );
            }
            self.btn(
                (cx + 24, cy + 266, 180, 38),
                l[13],
                [20, 96, 60],
                HitAction::Send(UiCommand::SaveConfig),
            );
            if !st.config.scenes.is_empty() {
                let label = match st.config.language {
                    crate::Language::EnUs => "Schedules",
                    crate::Language::ZhTw => "自動場景",
                    crate::Language::ZhCn => "自动场景",
                };
                self.btn(
                    (cx + 292, cy + 266, 250, 38),
                    &format!(
                        "{}  {}",
                        label,
                        l[if st.config.scenes_enabled { 10 } else { 11 }]
                    ),
                    BG_CTRL,
                    HitAction::Send(UiCommand::SetScenes(!st.config.scenes_enabled)),
                );
            }
            use crate::state::UpdateResult;
            let t = UiStrings::updates(st.config.language);
            let u = &st.update;
            let auto = st.config.auto_check_updates;
            let busy = u.manual || u.busy;
            let status = if busy {
                t[3].to_owned()
            } else {
                match &u.result {
                    UpdateResult::Never => t[9].into(),
                    UpdateResult::Current => t[4].into(),
                    UpdateResult::Available(v) => format!("{} {v}", t[5]),
                    UpdateResult::Limited => t[12].into(),
                    UpdateResult::Failed => t[7].into(),
                    UpdateResult::BrowserError => {
                        "https://github.com/PushTracer/aigo-rs/releases/latest".into()
                    }
                }
            };
            self.card(cx, cy + 342, 840, 224, 16.0);
            self.text(
                &format!("{}   v{}", t[0], env!("CARGO_PKG_VERSION")),
                cx + 24,
                cy + 360,
                780,
                24,
                16.,
                TEXT_PRI,
                true,
                false,
            );
            self.text(
                if auto { t[10] } else { t[8] },
                cx + 24,
                cy + 393,
                780,
                22,
                13.,
                TEXT_MUTED,
                false,
                false,
            );
            self.btn(
                (cx + 24, cy + 430, 250, 40),
                &format!("{}   {}", t[1], if auto { "ON" } else { "OFF" }),
                if auto { GREEN_BG } else { BG_CTRL },
                HitAction::Send(UiCommand::SetAutoCheckUpdates(!auto)),
            );
            if !busy {
                self.btn(
                    (cx + 292, cy + 430, 250, 40),
                    t[2],
                    BG_CTRL,
                    HitAction::Send(UiCommand::CheckUpdatesNow),
                );
            }
            self.btn(
                (cx + 560, cy + 430, 256, 40),
                t[6],
                BG_CTRL,
                HitAction::Send(UiCommand::OpenReleasePage),
            );
            self.text(
                &status,
                cx + 24,
                cy + 488,
                485,
                24,
                14.,
                ACCENT,
                true,
                false,
            );
            if !u.last_success.is_empty() {
                self.text(
                    &format!("{}  {}", t[11], u.last_success),
                    cx + 514,
                    cy + 488,
                    302,
                    24,
                    13.,
                    TEXT_MUTED,
                    false,
                    false,
                );
            }
            if st.unsaved {
                self.text(t[13], cx + 24, cy + 524, 792, 24, 13., AMBER, true, false);
            }
            return;
        }

        // Diagnostics & Side-by-Side CPU + Memory Resource Cards
        let ui_buf_mb = self.rgba.len() as f32 / (1024.0 * 1024.0);
        let preview_mb = st.preview_rgb.len() as f32 / (1024.0 * 1024.0);
        let priv_mb = st.telemetry.process_private_mb;
        let ws_mb = st.telemetry.process_rss_mb;

        // Left Card: CPU Usage & Minimized Power-Saving Status
        let lw = 412;
        self.card(cx, cy + 54, lw, 264, 16.0);
        self.text(
            UiStrings::page(st.config.language, "CPU 占用与后台节能"),
            cx + 20,
            cy + 68,
            260,
            22,
            14.5,
            TEXT_PRI,
            true,
            false,
        );

        let proc_cpu = st.telemetry.process_cpu_pct;
        let proc_cpu_col = if proc_cpu < 3.0 {
            GREEN
        } else if proc_cpu >= 8.0 {
            AMBER
        } else {
            ACCENT
        };
        // Two KPI tiles
        self.fill_rr(cx + 20, cy + 98, 180, 54, 10.0, [14, 20, 32]);
        self.text(
            UiStrings::page(st.config.language, "本程序 CPU"),
            cx + 32,
            cy + 104,
            100,
            16,
            11.2,
            TEXT_MUTED,
            false,
            false,
        );
        self.text(
            &format!("{proc_cpu:.1}%"),
            cx + 32,
            cy + 120,
            156,
            26,
            20.5,
            proc_cpu_col,
            true,
            false,
        );

        self.fill_rr(cx + 212, cy + 98, 180, 54, 10.0, [14, 20, 32]);
        self.text(
            UiStrings::page(st.config.language, "系统总 CPU"),
            cx + 224,
            cy + 104,
            100,
            16,
            11.2,
            TEXT_MUTED,
            false,
            false,
        );
        self.text(
            &format!("{:.1}%", st.telemetry.cpu_usage_pct),
            cx + 224,
            cy + 120,
            156,
            26,
            20.5,
            VIOLET,
            true,
            false,
        );

        let single_core_pct = (st.render_ms as f32 * st.live_fps / 10.0).clamp(0.0, 100.0);
        let usb_ms = st.device_status.last_frame_ms as f32;
        let cpu_bars = [
            (
                UiStrings::page(st.config.language, "渲染 / 解码单核负载"),
                single_core_pct,
                100.0,
                format!("{single_core_pct:.1}%"),
                ACCENT,
            ),
            (
                UiStrings::page(st.config.language, "USB 推流单帧耗时"),
                usb_ms,
                30.0,
                format!("{usb_ms:.1} ms"),
                AMBER,
            ),
        ];
        for (i, (label, val, max_v, txt, col)) in cpu_bars.iter().enumerate() {
            let y = cy + 166 + i as i32 * 38;
            self.text(label, cx + 20, y, 240, 16, 11.8, TEXT_SEC, false, false);
            self.text(txt, cx + 306, y, 86, 16, 12.0, *col, true, false);
            self.fill_rr(cx + 20, y + 20, 372, 7, 3.5, [26, 36, 54]);
            let fw = ((val / max_v).clamp(0.02, 1.0) * 372.0).round() as i32;
            self.fill_rr(cx + 20, y + 20, fw, 7, 3.5, *col);
        }

        // Minimized On-Demand Sensor Summary Pill
        self.fill_rr(cx + 20, cy + 244, 372, 58, 9.0, [14, 20, 32]);
        let active_n = st.theme_telemetry_mask.active_sensor_count();
        self.text(
            &localized_format!(
                st.config.language,
                "最小化按需采集（{} 项传感器活跃）",
                "最小化按需采集（{} 項傳感器活躍）",
                "Tray mode · {} active sensors",
                active_n
            ),
            cx + 32,
            cy + 252,
            348,
            18,
            11.8,
            if active_n == 0 { GREEN } else { ACCENT },
            true,
            false,
        );
        let desc = shorten_path_tail(&st.theme_telemetry_mask.describe_active_zh(), 34);
        self.text(
            &desc,
            cx + 32,
            cy + 274,
            348,
            18,
            11.2,
            TEXT_SEC,
            false,
            false,
        );

        // Right Card: Real-Time Memory Breakdown
        let rx = cx + 428;
        let rw = 412;
        self.card(rx, cy + 54, rw, 264, 16.0);
        self.text(
            UiStrings::page(st.config.language, "实时内存占用"),
            rx + 20,
            cy + 68,
            150,
            22,
            14.5,
            TEXT_PRI,
            true,
            false,
        );
        self.text(
            &localized_format!(
                st.config.language,
                "专用 {priv_mb:.1}M · 工作集 {ws_mb:.1}M",
                "專用 {priv_mb:.1}M · 工作集 {ws_mb:.1}M",
                "Private {priv_mb:.1}M · Working set {ws_mb:.1}M"
            ),
            rx + 178,
            cy + 71,
            214,
            18,
            11.5,
            ACCENT,
            false,
            false,
        );

        let labels = match st.config.language {
            crate::Language::ZhCn => ["窗口绘制缓冲", "预览 RGB", "进程专用内存", "进程工作集"],
            crate::Language::ZhTw => ["視窗繪製緩衝", "預覽 RGB", "行程專用記憶體", "行程工作集"],
            crate::Language::EnUs => [
                "Window paint buffer",
                "Preview RGB",
                "Private memory",
                "Working set",
            ],
        };
        let bars = [
            (labels[0], ui_buf_mb, 32.0, ACCENT),
            (labels[1], preview_mb, 8.0, GREEN),
            (labels[2], priv_mb, 256.0, AMBER),
            (labels[3], ws_mb, 256.0, VIOLET),
        ];
        for (i, (label, mb, max_mb, col)) in bars.iter().enumerate() {
            let y = cy + 106 + i as i32 * 48;
            self.text(label, rx + 20, y, 276, 18, 12.0, TEXT_SEC, false, false);
            self.text(
                &format!("{mb:.1} MB"),
                rx + 318,
                y,
                74,
                18,
                12.2,
                *col,
                true,
                false,
            );
            self.fill_rr(rx + 20, y + 22, 372, 8, 4.0, [26, 36, 54]);
            let fw = ((mb / max_mb).clamp(0.02, 1.0) * 372.0).round() as i32;
            self.fill_rr(rx + 20, y + 22, fw, 8, 4.0, *col);
        }

        // Bottom Card: Device Connection & Logs
        self.card(cx, cy + 334, 840, 286, 16.0);
        let d = &st.device_status;
        self.text(
            &localized_format!(
                st.config.language,
                "设备状态：{}  ·  实时推流：{}  ·  重连：{} 次",
                "設備狀態：{}  ·  實時推流：{}  ·  重連：{} 次",
                "Device {} · Streaming {} · Reconnects {}",
                d.state.as_str(),
                d.realtime_enabled,
                d.reconnect_count
            ),
            cx + 24,
            cy + 352,
            480,
            24,
            14.0,
            ACCENT,
            true,
            false,
        );
        self.btn(
            (cx + 528, cy + 348, 138, 32),
            UiStrings::page(st.config.language, "握手探活"),
            BG_CTRL,
            HitAction::Send(UiCommand::ProbeDevice),
        );
        self.btn(
            (cx + 678, cy + 348, 138, 32),
            UiStrings::page(st.config.language, "启用实时模式"),
            [20, 88, 56],
            HitAction::Send(UiCommand::SetRealtime(true)),
        );

        self.fill_rr(cx + 22, cy + 392, 796, 212, 10.0, [13, 17, 26]);
        let [decode, compose, encode] = st.frame_stages_ms;
        let timing=localized_format!(st.config.language,
            "帧耗时 ms    解码 {decode:.2}    合成 {compose:.2}    JPEG {encode:.2}    排队 {:.2}    USB {:.2}",
            "幀耗時 ms    解碼 {decode:.2}    合成 {compose:.2}    JPEG {encode:.2}    排隊 {:.2}    USB {:.2}",
            "Frame ms    Decode {decode:.2}    Compose {compose:.2}    JPEG {encode:.2}    Queue {:.2}    USB {:.2}",
            d.last_queue_ms,d.last_frame_ms);
        self.text(
            &timing,
            cx + 34,
            cy + 402,
            772,
            19,
            12.0,
            ACCENT,
            false,
            false,
        );
        for (i, line) in st.logs.iter().rev().take(8).enumerate() {
            self.text(
                line,
                cx + 34,
                cy + 423 + i as i32 * 21,
                772,
                19,
                12.0,
                TEXT_SEC,
                false,
                false,
            );
        }
    }
}

fn shelf_label(text: &str, limit: usize) -> String {
    let mut used = 0;
    for (i, c) in text.char_indices() {
        used += if c.is_ascii() { 1 } else { 2 };
        if used > limit {
            return format!("{}…", &text[..i]);
        }
    }
    text.into()
}
