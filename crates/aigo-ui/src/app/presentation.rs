//! Synthetic frames only. No live sensors, screen capture or USB enumeration.
use super::*;
#[cfg(windows)]
use aigo_render::TemperatureAlert;
use aigo_render::{preset_cyber_telemetry, RenderEngine};
use aigo_telemetry::TelemetrySnapshot;
#[cfg(windows)]
use aigo_transport::{DeviceClient, MockBackend};
use mirui::surface::framebuf::FramebufSurface;

const VM: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../themes/mirx/aigo_vm_telemetry.mirx"
);

#[test]
fn patches_match_full_composition_across_dpi_routes_and_restore() {
    for (w, h, scale) in [
        (1120, 720, 1.),
        (1400, 900, 1.25),
        (1401, 901, 1.25),
        (1680, 1080, 1.5),
        (1960, 1260, 1.75),
        (2240, 1440, 2.),
    ] {
        let surface = FramebufSurface::builder(w, h, (|_, _| {}) as mirui::app::HeadlessFlush)
            .scale(Fixed::from_f32(scale))
            .headless(true)
            .build();
        let mut app = App::new(surface);
        let root = app.spawn_root().bg_color(Color::rgba(10, 13, 20, 255)).id();
        let shared = Arc::new(Mutex::new(UiSharedState::default()));
        let mut p = DesktopPainter::new(shared.clone(), mpsc::channel().0);
        p.sync_surface(w, h, 1120, 720, scale);
        let mut engine = RenderEngine::try_new(preset_cyber_telemetry(), vec![]).unwrap();
        engine.load_mirx_theme(VM.into()).unwrap();
        let layers = Layers::new(&mut app.world, root);
        app.world.mark_subtree_dirty(root);
        let mut initial = Vec::new();
        for i in 0..9 {
            if i == 3 {
                engine.unload_mirx();
            }
            if i == 7 {
                assert!(p.release_backing_for_tray());
                layers.release(&mut app.world);
                p.sync_surface(w, h, 1120, 720, scale);
                let _busy = shared.lock().unwrap();
                layers.paint(&mut app.world, &mut p);
            }
            let mut st = shared.lock().unwrap();
            st.route = match i {
                5 => AppRoute::Settings,
                6.. => AppRoute::Media,
                _ => AppRoute::Overview,
            };
            let snap = TelemetrySnapshot {
                clock_hms: format!("13:31:{:02}", 13 + i / 2),
                ..Default::default()
            };
            st.preview_rgb = Arc::new(
                engine
                    .render_frame(&snap, &[], TempUnit::Celsius)
                    .unwrap()
                    .rgb,
            );
            let patch = matches!(i, 1 | 2 | 4 | 8);
            if patch {
                st.bump_preview();
            } else {
                st.bump();
            }
            drop(st);
            p.last_preview_draw = Instant::now() - Duration::from_secs(1);
            layers.paint(&mut app.world, &mut p);
            assert_eq!(p.patch_pos.is_some(), patch);
            app.tick();
            let output = app.backend.pixels();
            if i == 0 {
                initial = output.to_vec();
            }
            if i == 1 {
                assert!(initial == output);
            }
            // Mirui truncates the logical surface to whole units. Only a
            // fractional right/bottom window gutter can lie outside it.
            let width = (1120. * scale) as usize;
            let height = (720. * scale) as usize;
            for y in 0..h as usize {
                let start = y * w as usize * 4;
                let end = start + if y < height { width * 4 } else { 0 };
                assert!(
                    output[start..end] == p.rgba[start..end],
                    "w={w} i={i} row={y}"
                );
                let tail = end..start + w as usize * 4;
                assert!(output[tail.clone()] == initial[tail]);
            }
        }
        if scale == 1.25 && w == 1400 {
            app.resize(1450, 950);
            p.sync_surface(1450, 950, 1160, 760, scale);
            {
                let _busy = shared.lock().unwrap();
                layers.paint(&mut app.world, &mut p);
            }
            layers.paint(&mut app.world, &mut p);
            app.tick();
            assert!(app.backend.pixels() == p.rgba);
            shared.lock().unwrap().bump_preview();
            p.last_preview_draw = Instant::now() - Duration::from_secs(1);
            layers.paint(&mut app.world, &mut p);
            app.tick();
            assert!(app.backend.pixels() == p.rgba);
        }
    }
}

#[cfg(windows)]
#[test]
#[ignore = "Explicit offline soak with an invisible Win32 window and Mock HID"]
fn isolated_windows_preview() {
    use winit::{
        application::ApplicationHandler,
        event_loop::{ActiveEventLoop, EventLoop},
        platform::windows::EventLoopBuilderExtWindows,
        window::{Window, WindowId},
    };
    struct Run;
    impl ApplicationHandler for Run {
        fn resumed(&mut self, events: &ActiveEventLoop) {
            let window = events
                .create_window(
                    Window::default_attributes()
                        .with_visible(false)
                        .with_active(false)
                        .with_inner_size(winit::dpi::PhysicalSize::new(1120, 720)),
                )
                .unwrap();
            assert_eq!(window.is_visible(), Some(false));
            soak(Arc::new(window));
            events.exit();
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: winit::event::WindowEvent) {
        }
    }
    EventLoop::builder()
        .with_any_thread(true)
        .build()
        .unwrap()
        .run_app(&mut Run)
        .unwrap();
}

#[cfg(windows)]
fn soak(window: Arc<winit::window::Window>) {
    use mirui::types::PhysicalRect;
    let context = softbuffer::Context::new(window.clone()).unwrap();
    let mut win = softbuffer::Surface::new(&context, window).unwrap();
    win.resize(1120u32.try_into().unwrap(), 720u32.try_into().unwrap())
        .unwrap();
    let damage = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let queue = damage.clone();
    let surface = FramebufSurface::builder(1120, 720, move |_: &[u8], rect: PhysicalRect| {
        queue.borrow_mut().push(rect)
    })
    .build();
    let mut app = App::new(surface);
    let root = app.spawn_root().bg_color(Color::rgba(10, 13, 20, 255)).id();
    let layers = Layers::new(&mut app.world, root);
    app.world.mark_subtree_dirty(root);
    let shared = Arc::new(Mutex::new(UiSharedState::default()));
    let mut p = DesktopPainter::new(shared.clone(), mpsc::channel().0);
    p.sync_surface(1120, 720, 1120, 720, 1.);
    let device = MockBackend::new();
    let client = DeviceClient::spawn_with_backend(device.clone(), Default::default()).unwrap();
    client.wait_ready(Duration::from_secs(3)).unwrap();
    let mut engine = RenderEngine::try_new(preset_cyber_telemetry(), vec![]).unwrap();
    let mut alert = TemperatureAlert::default();
    let (mut rgb, mut jpeg) = (vec![], vec![]);
    let (mut rises, mut clears, mut partial) = (0, 0, 0);
    let values = [84, 85, 85, 85, 83, 83, 83, 82, 82, 82, 0, 84];
    let cycles = std::env::var("AIGO_PROBE_CYCLES")
        .map_or(30, |v| v.parse::<usize>().unwrap().clamp(1, 300));
    let start = Instant::now();
    let frames = cycles * 48;
    let mut edges: [Option<Vec<u8>>; 4] = Default::default();
    for i in 0..frames {
        let step = i / 2 % 12;
        let vm = i / 24 % 2 == 0;
        if i % 24 == 0 {
            if vm {
                engine.load_mirx_theme(VM.into()).unwrap();
            } else {
                engine.unload_mirx();
            }
        }
        let t = values[step];
        let snap = TelemetrySnapshot {
            timestamp_ms: 1000 + 500 * (i / 2) as u64,
            clock_hms: format!("13:31:{:02}", (13 + i / 2) % 60),
            cpu_usage_pct: ((i / 2 * 11) % 101) as f32,
            cpu_temp_c: (t != 0).then_some(55.),
            gpu_temp_c: (t != 0).then_some(t as f32),
            gpu_usage_pct: Some(((i / 2 * 7) % 101) as f32),
            gpu_power_w: Some((i / 2 % 210) as f32),
            mem_usage_pct: ((i / 2 * 13) % 101) as f32,
            ..Default::default()
        };
        let was = alert.state() == Some(true);
        let hot = alert.sample(&snap, Some(85));
        assert_eq!(hot, (3..9).contains(&step));
        rises += usize::from(!was && hot);
        clears += usize::from(was && !hot);
        engine.set_temperature_warning(hot);
        let frame = engine
            .render_reusing(&snap, &[], TempUnit::Celsius, rgb, jpeg)
            .unwrap();
        assert!(
            frame.mirx_fallback_notice.is_none(),
            "{:?}",
            frame.mirx_fallback_notice
        );
        rgb = frame.rgb;
        let outline: Vec<_> = rgb
            .as_chunks::<3>()
            .0
            .iter()
            .enumerate()
            .filter(|(k, _)| !(16..304).contains(&(k % 320)) || !(16..304).contains(&(k / 320)))
            .flat_map(|(_, c)| c.iter().copied())
            .collect();
        assert!(
            edges[2 * usize::from(vm) + usize::from(hot)].get_or_insert_with(|| outline.clone())
                == &outline,
            "edge changed frame {i}"
        );
        for row in 0..5 {
            assert_eq!(
                rgb[row * 960..(row + 1) * 960]
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .all(|px| *px == [255, 76, 44]),
                hot && row < 4
            );
        }
        let reference = frame.jpeg.clone();
        jpeg = client.push_jpeg_recycling(frame.jpeg, (i % 60) as u8);
        let deadline = Instant::now() + Duration::from_secs(2);
        let payload = loop {
            if let Some(data) = device.state.lock().unwrap().received_frames.pop() {
                break data;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        };
        assert!(payload == reference);
        let decoded = image::load_from_memory(&payload).unwrap().into_rgb8();
        assert_eq!(decoded.dimensions(), (320, 320));
        let red = decoded
            .rows()
            .nth(1)
            .unwrap()
            .filter(|p| p[0] > 200 && p[1] < 125 && p[2] < 110)
            .count();
        assert_eq!(red > 310, hot);
        {
            let mut st = shared.lock().unwrap();
            st.preview_rgb = Arc::new(rgb);
            st.telemetry = snap;
            st.temperature_hot = alert.state();
            st.config.temperature_alert_c = Some(85);
            st.mirx_active_name = vm.then(|| "aigo_vm_telemetry.mirx".into());
            st.device_status = client.status();
            if i % 6 == 0 || step == 10 && i % 2 == 0 {
                st.bump();
            } else {
                st.bump_preview();
            }
        }
        p.last_preview_draw = Instant::now() - Duration::from_secs(1);
        layers.paint(&mut app.world, &mut p);
        partial += usize::from(p.patch_pos.is_some());
        app.tick();
        let pixels = app.backend.pixels();
        assert!(pixels == p.rgba, "composition mismatch {i}");
        rgb = Arc::try_unwrap(std::mem::take(&mut shared.lock().unwrap().preview_rgb)).unwrap();
        let (x, y) = p.last_preview_pos.unwrap();
        for (row, src) in rgb.as_chunks::<960>().0.iter().enumerate() {
            let off = ((y as usize + row) * 1120 + x as usize) * 4;
            assert!(pixels[off..off + 1280]
                .as_chunks::<4>()
                .0
                .iter()
                .zip(src.as_chunks::<3>().0.iter())
                .all(|(dst, src)| &dst[..3] == src));
        }
        // Only touch the hidden window's own DIB. Reuse the previous
        // buffer and update only the dirty rectangles returned by mirui.
        let mut back = win.buffer_mut().unwrap();
        if i > 0 {
            assert_eq!(back.age(), 1);
        }
        let mut rects = vec![];
        for r in damage.borrow_mut().drain(..) {
            for y in r.y()..r.y() + r.height() {
                let offset = y as usize * 1120 + r.x() as usize;
                for (idx, dst) in back[offset..offset + r.width() as usize]
                    .iter_mut()
                    .enumerate()
                {
                    *dst = pack(&pixels[(offset + idx) * 4..]);
                }
            }
            rects.push(softbuffer::Rect {
                x: r.x().into(),
                y: r.y().into(),
                width: u32::from(r.width()).try_into().unwrap(),
                height: u32::from(r.height()).try_into().unwrap(),
            });
        }
        assert!(!rects.is_empty());
        assert!(
            back.iter()
                .zip(pixels.as_chunks::<4>().0.iter())
                .all(|(&b, c)| b == pack(c)),
            "present mismatch {i}"
        );
        back.present_with_damage(&rects).unwrap();
        if matches!(i, 1 | 7 | 19 | 25 | 31 | 43) {
            if let Some(dir) = std::env::var_os("AIGO_TEST_SHOTS") {
                let dir = std::path::Path::new(&dir);
                image::save_buffer(
                    dir.join(format!("preview-{i}.png")),
                    pixels,
                    1120,
                    720,
                    image::ColorType::Rgba8,
                )
                .unwrap();
                std::fs::write(dir.join(format!("mock-{i}.jpg")), payload).unwrap();
            }
        }
        let due = start + Duration::from_secs_f64((i + 1) as f64 / 30.);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
    }
    let status = client.status();
    client.shutdown();
    println!("frames={frames} seconds={:.3} partial={partial} rises={rises} clears={clears} sent={} drops={}",start.elapsed().as_secs_f64(),status.frames_sent,status.frames_dropped);
    assert_eq!(
        (rises, clears, partial),
        (cycles * 2, cycles * 2, cycles * 38)
    );
    assert_eq!(
        (status.frames_sent, status.frames_dropped),
        (frames as u64, 0)
    );
}

#[cfg(windows)]
fn pack(c: &[u8]) -> u32 {
    u32::from_le_bytes([c[2], c[1], c[0], 0])
}
