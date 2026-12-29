use super::*;
/// Builds a real, executable, reactive `320×320` `.mirx` telemetry theme package
/// demonstrating `mirvm 0.65` models, live formatting, and `mirui 0.65` layout widgets.
pub fn build_demo_telemetry_mirx(title: &str) -> Result<Vec<u8>, String> {
    build_demo(title, |code, _| code)
}

fn build_demo(
    title: &str,
    clock_effect: impl FnOnce(Vec<Inst>, u16) -> Vec<Inst>,
) -> Result<Vec<u8>, String> {
    let mut b = ModuleBuilder::new().with_capabilities(
        CapabilityMask::UI_TREE
            .union(CapabilityMask::MODELS)
            .union(CapabilityMask::HOST_WRITE),
    );
    b.set_module_name("aigo_vm_telemetry");

    // Observed Telemetry model synced automatically each frame by MirxThemeManager.
    b.add_model(
        "AigoTelemetryV1",
        false,
        &[
            ("cpu_usage", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)), // 0
            ("gpu_temp", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)),  // 1
            ("gpu_usage", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)), // 2
            ("gpu_power", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)), // 3
            ("mem_usage", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)), // 4
            ("clock_hour", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)), // 5
            ("clock_min", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)), // 6
            ("clock_sec", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)), // 7
            ("frame_tick", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)), // 8
        ],
    );

    let mirui_desc = mirui::api::Mirui::description();
    let m_dep = b.add_native_dependency(
        mirui_desc.namespace,
        mirui_desc.version,
        mirui_desc.fingerprint,
    );
    let lang_dep = b.add_native_dependency(mirvm::lang::NAMESPACE, 0, 0);
    let fmt_i32 = b.add_native_import(
        lang_dep,
        mirvm::lang::intrinsic_id("fmt::i32").ok_or("missing fmt::i32")?,
        6,
        0,
    );
    let apply_text_id = mirui_desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::Fn { item, .. } if item.name == "apply_text_str" => Some(id),
            _ => None,
        })
        .ok_or("missing mirui::apply_text_str")?;
    let apply_text = b.add_native_import(m_dep, apply_text_id, 2, 1);

    let spawn_col = spawn_widget_fn(&mut b, m_dep, "Column")?;
    let spawn_text = spawn_widget_fn(&mut b, m_dep, "Text")?;

    // Formatting constants for mirvm::lang::fmt::i32
    let c_fill_space = b.add_const(Val::u32(' ' as u32));
    let c_flags_plain = b.add_const(Val::u32(0));
    let c_flags_zero = b.add_const(Val::u32(1 << 4));
    let c_w0 = b.add_const(Val::u32(0));
    let c_w2 = b.add_const(Val::u32(2));
    let c_no_prec = b.add_const(Val::u32(u32::MAX));

    // String constants
    let s_title = b.add_str(title);
    let c_title = b.add_const(Val::const_str(s_title));
    let s_sub = b.add_str("mirvm 0.65 Live Sandbox");
    let c_sub = b.add_const(Val::const_str(s_sub));
    let add_sc = |b: &mut ModuleBuilder, s: &str| {
        let si = b.add_str(s);
        b.add_const(Val::const_str(si))
    };
    let c_empty = add_sc(&mut b, "");
    let c_colon = add_sc(&mut b, ":");
    let c_cpu_pre = add_sc(&mut b, "CPU LOAD   ");
    let c_pct = add_sc(&mut b, "%");
    let c_gpu_pre = add_sc(&mut b, "GPU   ");
    let c_deg_sep = add_sc(&mut b, "°C  ·  ");
    let c_watt = add_sc(&mut b, "W");
    let c_mem_pre = add_sc(&mut b, "MEMORY     ");
    let c_load_pre = add_sc(&mut b, "GPU LOAD   ");

    let eff_flags = FunctionFlags(FunctionFlags::EFFECT.0 | FunctionFlags::SCOPED_STRINGS.0);
    let eff_slots = FunctionSlots {
        param_slots: 2,
        ret_slots: 0,
        local_slots: 2,
        max_stack: 12,
    };

    // Reactive Clock: "HH:MM:SS"
    let fn_clock = b.add_function_slots(
        "render_clock",
        eff_flags,
        eff_slots,
        clock_effect(
            vec![
                Inst::new(Op::LoadLocal, 0, 0),
                Inst::new(Op::PushConst, 0, c_empty),
                Inst::op(Op::StrNew),
                Inst::op(Op::Dup),
                Inst::new(Op::ModelLoadField, 0xff, 5),
                Inst::new(Op::PushConst, 0, c_fill_space),
                Inst::new(Op::PushConst, 0, c_flags_zero),
                Inst::new(Op::PushConst, 0, c_w2),
                Inst::new(Op::PushConst, 0, c_no_prec),
                Inst::new(Op::NativeCall, 0, fmt_i32),
                Inst::op(Op::Dup),
                Inst::new(Op::PushConst, 0, c_colon),
                Inst::op(Op::StrPush),
                Inst::op(Op::Dup),
                Inst::new(Op::ModelLoadField, 0xff, 6),
                Inst::new(Op::PushConst, 0, c_fill_space),
                Inst::new(Op::PushConst, 0, c_flags_zero),
                Inst::new(Op::PushConst, 0, c_w2),
                Inst::new(Op::PushConst, 0, c_no_prec),
                Inst::new(Op::NativeCall, 0, fmt_i32),
                Inst::op(Op::Dup),
                Inst::new(Op::PushConst, 0, c_colon),
                Inst::op(Op::StrPush),
                Inst::op(Op::Dup),
                Inst::new(Op::ModelLoadField, 0xff, 7),
                Inst::new(Op::PushConst, 0, c_fill_space),
                Inst::new(Op::PushConst, 0, c_flags_zero),
                Inst::new(Op::PushConst, 0, c_w2),
                Inst::new(Op::PushConst, 0, c_no_prec),
                Inst::new(Op::NativeCall, 0, fmt_i32),
                Inst::new(Op::NativeCall, 0, apply_text),
                Inst::op(Op::Pop),
                Inst::op(Op::Ret),
            ],
            c_title,
        ),
    );

    // Reactive CPU: "CPU LOAD   XX%"
    let fn_cpu = b.add_function_slots(
        "render_cpu",
        eff_flags,
        eff_slots,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, c_cpu_pre),
            Inst::op(Op::StrNew),
            Inst::op(Op::Dup),
            Inst::new(Op::ModelLoadField, 0xff, 0),
            Inst::new(Op::PushConst, 0, c_fill_space),
            Inst::new(Op::PushConst, 0, c_flags_plain),
            Inst::new(Op::PushConst, 0, c_w0),
            Inst::new(Op::PushConst, 0, c_no_prec),
            Inst::new(Op::NativeCall, 0, fmt_i32),
            Inst::op(Op::Dup),
            Inst::new(Op::PushConst, 0, c_pct),
            Inst::op(Op::StrPush),
            Inst::new(Op::NativeCall, 0, apply_text),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ],
    );

    // Reactive GPU Temp & Power: "GPU TEMP   XXC  /  XXW"
    let fn_gpu = b.add_function_slots(
        "render_gpu",
        eff_flags,
        eff_slots,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, c_gpu_pre),
            Inst::op(Op::StrNew),
            Inst::op(Op::Dup),
            Inst::new(Op::ModelLoadField, 0xff, 1),
            Inst::new(Op::PushConst, 0, c_fill_space),
            Inst::new(Op::PushConst, 0, c_flags_plain),
            Inst::new(Op::PushConst, 0, c_w0),
            Inst::new(Op::PushConst, 0, c_no_prec),
            Inst::new(Op::NativeCall, 0, fmt_i32),
            Inst::op(Op::Dup),
            Inst::new(Op::PushConst, 0, c_deg_sep),
            Inst::op(Op::StrPush),
            Inst::op(Op::Dup),
            Inst::new(Op::ModelLoadField, 0xff, 3),
            Inst::new(Op::PushConst, 0, c_fill_space),
            Inst::new(Op::PushConst, 0, c_flags_plain),
            Inst::new(Op::PushConst, 0, c_w0),
            Inst::new(Op::PushConst, 0, c_no_prec),
            Inst::new(Op::NativeCall, 0, fmt_i32),
            Inst::op(Op::Dup),
            Inst::new(Op::PushConst, 0, c_watt),
            Inst::op(Op::StrPush),
            Inst::new(Op::NativeCall, 0, apply_text),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ],
    );

    // Reactive GPU Load: "GPU LOAD   XX%"
    let fn_gpu_load = b.add_function_slots(
        "render_gpu_load",
        eff_flags,
        eff_slots,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, c_load_pre),
            Inst::op(Op::StrNew),
            Inst::op(Op::Dup),
            Inst::new(Op::ModelLoadField, 0xff, 2),
            Inst::new(Op::PushConst, 0, c_fill_space),
            Inst::new(Op::PushConst, 0, c_flags_plain),
            Inst::new(Op::PushConst, 0, c_w0),
            Inst::new(Op::PushConst, 0, c_no_prec),
            Inst::new(Op::NativeCall, 0, fmt_i32),
            Inst::op(Op::Dup),
            Inst::new(Op::PushConst, 0, c_pct),
            Inst::op(Op::StrPush),
            Inst::new(Op::NativeCall, 0, apply_text),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ],
    );

    // Reactive RAM: "MEMORY     XX%"
    let fn_mem = b.add_function_slots(
        "render_mem",
        eff_flags,
        eff_slots,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, c_mem_pre),
            Inst::op(Op::StrNew),
            Inst::op(Op::Dup),
            Inst::new(Op::ModelLoadField, 0xff, 4),
            Inst::new(Op::PushConst, 0, c_fill_space),
            Inst::new(Op::PushConst, 0, c_flags_plain),
            Inst::new(Op::PushConst, 0, c_w0),
            Inst::new(Op::PushConst, 0, c_no_prec),
            Inst::new(Op::NativeCall, 0, fmt_i32),
            Inst::op(Op::Dup),
            Inst::new(Op::PushConst, 0, c_pct),
            Inst::op(Op::StrPush),
            Inst::new(Op::NativeCall, 0, apply_text),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ],
    );

    // Styling constants
    let c_320 = b.add_const(Val::dimension_px(320));
    let c_296 = b.add_const(Val::dimension_px(296));
    let c_276 = b.add_const(Val::dimension_px(276));
    let c_12 = b.add_const(Val::dimension_px(12));
    let c_8 = b.add_const(Val::dimension_px(8));
    let c_h_card = b.add_const(Val::dimension_px(40));
    let c_bg_root = b.add_const(Val::color(Color::rgba(10, 14, 22, 255)));
    let c_bg_card = b.add_const(Val::color(Color::rgba(18, 26, 40, 255)));
    let c_border = b.add_const(Val::color(Color::rgba(0, 210, 255, 255)));
    let c_border_dim = b.add_const(Val::color(Color::rgba(42, 62, 92, 255)));
    let c_bw2 = b.add_const(Val::fixed(Fixed::from_int(2)));
    let c_bw1 = b.add_const(Val::fixed(Fixed::from_int(1)));
    let c_rad16 = b.add_const(Val::fixed(Fixed::from_int(16)));
    let c_rad10 = b.add_const(Val::fixed(Fixed::from_int(10)));
    let c_cyan = b.add_const(Val::color(Color::rgba(0, 220, 255, 255)));
    let c_green = b.add_const(Val::color(Color::rgba(46, 232, 138, 255)));
    let c_amber = b.add_const(Val::color(Color::rgba(255, 198, 72, 255)));
    let c_violet = b.add_const(Val::color(Color::rgba(168, 136, 255, 255)));
    let c_white = b.add_const(Val::color(Color::rgba(240, 246, 255, 255)));
    let c_muted = b.add_const(Val::color(Color::rgba(130, 152, 184, 255)));
    let c_fs24 = b.add_const(Val::u32(24));
    let c_fs18 = b.add_const(Val::u32(18));
    let c_fs16 = b.add_const(Val::u32(16));
    let c_fs12 = b.add_const(Val::u32(12));
    let c_center = b.add_const(Val::u32(2)); // AlignItems::Center / JustifyContent::Center (0=Start, 1=End, 2=Center, 3=Stretch)

    let mut ops = vec![
        // Outer 320x320 dark obsidian frame
        BlueprintOp::SpawnNative { fn_idx: spawn_col },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Width as u16,
            const_idx: c_320,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: c_320,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::BackgroundColor as u16,
            const_idx: c_bg_root,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::BorderColor as u16,
            const_idx: c_border,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::BorderWidth as u16,
            const_idx: c_bw2,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::BorderRadius as u16,
            const_idx: c_rad16,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::AlignItems as u16,
            const_idx: c_center,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::JustifyContent as u16,
            const_idx: c_center,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::RowGap as u16,
            const_idx: c_8,
        },
        // Inner column container
        BlueprintOp::SpawnNative { fn_idx: spawn_col },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Width as u16,
            const_idx: c_296,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::AlignItems as u16,
            const_idx: c_center,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::RowGap as u16,
            const_idx: c_8,
        },
        // Title
        BlueprintOp::SpawnNative { fn_idx: spawn_text },
        BlueprintOp::SetConstProp {
            prop_id: PropId::TextContent as u16,
            const_idx: c_title,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::FontSize as u16,
            const_idx: c_fs18,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::TextColor as u16,
            const_idx: c_cyan,
        },
        BlueprintOp::PopWidget,
        // Live Clock
        BlueprintOp::SpawnNative { fn_idx: spawn_text },
        BlueprintOp::SetConstProp {
            prop_id: PropId::FontSize as u16,
            const_idx: c_fs24,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::TextColor as u16,
            const_idx: c_white,
        },
        BlueprintOp::BindNativeProp {
            fn_idx: fn_clock,
            role: PropertyEffectRole::Display,
        },
        BlueprintOp::PopWidget,
    ];

    for (render_fn, text_col) in [
        (fn_cpu, c_cyan),
        (fn_gpu, c_green),
        (fn_gpu_load, c_amber),
        (fn_mem, c_violet),
    ] {
        ops.extend([
            BlueprintOp::SpawnNative { fn_idx: spawn_col },
            BlueprintOp::SetConstProp {
                prop_id: PropId::Width as u16,
                const_idx: c_276,
            },
            BlueprintOp::SetConstProp {
                prop_id: PropId::Height as u16,
                const_idx: c_h_card,
            },
            BlueprintOp::SetConstProp {
                prop_id: PropId::BackgroundColor as u16,
                const_idx: c_bg_card,
            },
            BlueprintOp::SetConstProp {
                prop_id: PropId::BorderColor as u16,
                const_idx: c_border_dim,
            },
            BlueprintOp::SetConstProp {
                prop_id: PropId::BorderWidth as u16,
                const_idx: c_bw1,
            },
            BlueprintOp::SetConstProp {
                prop_id: PropId::BorderRadius as u16,
                const_idx: c_rad10,
            },
            BlueprintOp::SetConstProp {
                prop_id: PropId::AlignItems as u16,
                const_idx: c_center,
            },
            BlueprintOp::SetConstProp {
                prop_id: PropId::JustifyContent as u16,
                const_idx: c_center,
            },
            BlueprintOp::SpawnNative { fn_idx: spawn_text },
            BlueprintOp::SetConstProp {
                prop_id: PropId::FontSize as u16,
                const_idx: c_fs16,
            },
            BlueprintOp::SetConstProp {
                prop_id: PropId::TextColor as u16,
                const_idx: text_col,
            },
            BlueprintOp::BindNativeProp {
                fn_idx: render_fn,
                role: PropertyEffectRole::Display,
            },
            BlueprintOp::PopWidget,
            BlueprintOp::PopWidget,
        ]);
    }

    ops.extend([
        BlueprintOp::SpawnNative { fn_idx: spawn_text },
        BlueprintOp::SetConstProp {
            prop_id: PropId::TextContent as u16,
            const_idx: c_sub,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::FontSize as u16,
            const_idx: c_fs12,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::TextColor as u16,
            const_idx: c_muted,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::PopWidget, // inner column
        BlueprintOp::PopWidget, // outer frame
        BlueprintOp::End,
    ]);
    let _ = c_12;

    add_main(&mut b, ops);
    b.encode_mirx()
        .map_err(|e| format!("failed to encode demo .mirx package: {e}"))
}

fn add_main(b: &mut ModuleBuilder, ops: Vec<BlueprintOp>) {
    let bp_idx = b.add_blueprint(ops);
    let compose_fn = b.add_function(
        "main",
        FunctionFlags::COMPOSE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, bp_idx),
            Inst::op(Op::ReturnVal),
        ],
    );
    b.add_export(ExportKind::Compose, "main", compose_fn, 0);
}
fn spawn_widget_fn(b: &mut ModuleBuilder, m_dep: u16, widget_name: &str) -> Result<u16, String> {
    let desc = mirui::api::Mirui::description();
    let callable_id = desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::WidgetSpawn(w) if w.name == widget_name => Some(id),
            _ => None,
        })
        .ok_or_else(|| format!("missing WidgetSpawn for {widget_name}"))?;
    let imp = b.add_native_import(m_dep, callable_id, 1, 1);
    Ok(b.add_function(
        widget_name,
        FunctionFlags::NONE,
        1,
        1,
        2,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, imp),
            Inst::op(Op::ReturnVal),
        ],
    ))
}

#[test]
fn first_tick_and_repeated_vm_traps_preserve_fallback_and_allow_retry() {
    use mirvm::num::{CmpOp, NumKind};
    let path = std::env::temp_dir().join(format!("aigo-trap-{}.mirx", std::process::id()));
    let good = build_demo_telemetry_mirx("working").unwrap();
    fs::write(&path, &good).unwrap();
    let mut vm = MirxThemeManager::default();
    vm.load_file(&path).unwrap();
    let bad = build_demo("bad first tick", |_, _| vec![Inst::new(Op::Trap, 0, 7)]).unwrap();
    // Static package validation must not mount or tick a module on import.
    super::validate_module(&bad).unwrap();
    fs::write(&path, bad).unwrap();
    assert!(vm.load_file(&path).is_err());
    assert_eq!(vm.reload_count(), 1);
    let render = |vm: &mut MirxThemeManager| {
        vm.render_frame(
            320,
            320,
            &TelemetrySnapshot::default(),
            TempUnit::Celsius,
            None,
        )
    };
    render(&mut vm).unwrap();
    let trap_after = |limit| {
        build_demo("bad after mount", |_, _| {
            vec![
                Inst::new(Op::ModelLoadField, 0xff, 8),
                Inst::new(Op::PushSmallI32, 0, limit),
                Inst::new(Op::Cmp, (CmpOp::Le as u8) << 4 | NumKind::I32 as u8, 0),
                Inst::new(Op::JumpIfFalse, 0, 5),
                Inst::op(Op::Ret),
                Inst::new(Op::Trap, 0, 7),
            ]
        })
        .unwrap()
    };
    fs::write(&path, trap_after(0)).unwrap();
    assert!(vm.load_file(&path).unwrap_err().contains("trap"));
    assert_eq!(vm.reload_count(), 1);
    assert_eq!(vm.active().unwrap().raw_bytes, good);
    render(&mut vm).unwrap();
    let unstable = trap_after(1);
    fs::write(&path, unstable).unwrap();
    vm.load_file(&path).unwrap();
    for i in 1..=3 {
        assert!(render(&mut vm).unwrap_err().contains("trap"));
        assert_eq!(vm.paused(), i == 3);
    }
    assert!(render(&mut vm).unwrap_err().contains("paused"));
    let mut engine = crate::RenderEngine::try_new(crate::preset_clean_clock(), vec![]).unwrap();
    let fallback_mask = engine.required_telemetry_mask();
    let module_mask = vm.telemetry_mask();
    assert_ne!(fallback_mask, module_mask);
    std::mem::swap(engine.mirx_manager_mut(), &mut vm);
    assert_eq!(engine.required_telemetry_mask(), fallback_mask);
    let scratch = Vec::with_capacity(320 * 320 * 3);
    let ptr = scratch.as_ptr();
    let frame = engine
        .render_reusing(
            &TelemetrySnapshot::default(),
            &[],
            TempUnit::Celsius,
            scratch,
            Vec::new(),
        )
        .unwrap();
    assert!(frame.mirx_fallback_notice.unwrap().contains("paused"));
    assert_eq!(frame.rgb.as_ptr(), ptr);
    fs::write(&path, good).unwrap();
    assert!(engine.mirx_manager_mut().retry_active().unwrap());
    assert_eq!(engine.required_telemetry_mask(), module_mask);
    std::mem::swap(engine.mirx_manager_mut(), &mut vm);
    assert!(!vm.paused());
    render(&mut vm).unwrap();
    fs::remove_file(path).unwrap();
}

#[test]
fn callback_budgets_reject_candidates_without_losing_the_last_good_frame() {
    let path = std::env::temp_dir().join(format!("aigo-budgets-{}.mirx", std::process::id()));
    let good = build_demo_telemetry_mirx("working").unwrap();
    fs::write(&path, &good).unwrap();
    let mut vm = MirxThemeManager::default();
    vm.load_file(&path).unwrap();
    for (limit, code) in [
        (
            "fuel",
            build_demo("loop", |_, _| vec![Inst::new(Op::Jump, 0, 0)]),
        ),
        (
            "StringBudget",
            build_demo(&"x".repeat(1024), |_, title| {
                let mut code = vec![Inst::new(Op::PushConst, 0, title), Inst::op(Op::StrNew)];
                for _ in 0..37 {
                    code.extend([
                        Inst::op(Op::Dup),
                        Inst::new(Op::PushConst, 0, title),
                        Inst::op(Op::StrPush),
                    ]);
                }
                code.extend([Inst::op(Op::Pop), Inst::op(Op::Ret)]);
                code
            }),
        ),
        (
            "HeapBudget",
            build_demo("heap", |_, _| {
                let mut code = vec![Inst::new(Op::VecNew, 0, 1)];
                for _ in 0..4097 {
                    code.extend([
                        Inst::op(Op::Dup),
                        Inst::new(Op::PushSmallI32, 0, 1),
                        Inst::new(Op::VecPush, 0, 1),
                    ]);
                }
                code.extend([Inst::op(Op::Pop), Inst::op(Op::Ret)]);
                code
            }),
        ),
    ] {
        fs::write(&path, code.unwrap()).unwrap();
        let err = vm
            .load_file(&path)
            .err()
            .unwrap_or_else(|| panic!("accepted {limit}"));
        assert!(
            err.to_lowercase().contains(&limit.to_lowercase()),
            "{limit}: {err}"
        );
        assert_eq!(vm.reload_count(), 1);
        assert_eq!(vm.active().unwrap().raw_bytes, good);
        vm.render_frame(320, 320, &Default::default(), TempUnit::Celsius, None)
            .unwrap();
    }
    fs::remove_file(path).unwrap();
}

#[test]
fn conditional_loop_is_bounded_by_actual_vm_fuel() {
    let bytes = build_demo("conditional", |_, _| {
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::Switch, 0, 1),
            Inst::new(Op::CaseTarget, 0, 0),
            Inst::new(Op::CaseTarget, 0, 4),
            Inst::op(Op::Ret),
        ]
    })
    .unwrap();
    let module = Module::from_mirx(bytes).unwrap();
    validation::verify_callback_exits(&module).unwrap();
    let mut rt = MirxRuntimeState::new(320, 320).unwrap();
    let id = rt.app.load_module(&module).unwrap().id();
    let call = |rt: &mut MirxRuntimeState, x| {
        VmRuntime::call_named(
            &mut rt.app.world,
            id,
            "render_clock",
            &[Val::i32(x), Val::i32(0)],
        )
    };
    assert!(matches!(call(&mut rt, 0), Err(mirvm::VmError::OutOfFuel)));
    call(&mut rt, 1).unwrap();
}

#[test]
fn mirx_native_aigo_api_reads_live_telemetry() {
    let desc = aigo_api::AigoTelemetryApi::description();
    let cpu_id = desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::Fn { item, .. } if item.name == "cpu_usage" => Some(id),
            _ => None,
        })
        .expect("cpu_usage export");
    let gpu_id = desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::Fn { item, .. } if item.name == "gpu_temp" => Some(id),
            _ => None,
        })
        .expect("gpu_temp export");

    let mut b = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::HOST_WRITE));
    let ui = mirui::api::Mirui::description();
    let ui_dep = b.add_native_dependency(ui.namespace, ui.version, ui.fingerprint);
    let col = spawn_widget_fn(&mut b, ui_dep, "Column").unwrap();
    add_main(
        &mut b,
        vec![
            BlueprintOp::SpawnNative { fn_idx: col },
            BlueprintOp::PopWidget,
            BlueprintOp::End,
        ],
    );
    let dep = b.add_native_dependency(desc.namespace, desc.version, desc.fingerprint);
    let imp_cpu = b.add_native_import(dep, cpu_id, 0, 1);
    let imp_gpu = b.add_native_import(dep, gpu_id, 0, 1);
    let slots = FunctionSlots {
        param_slots: 0,
        ret_slots: 1,
        local_slots: 0,
        max_stack: 2,
    };
    b.add_function_slots(
        "get_cpu",
        FunctionFlags::NONE,
        slots,
        vec![Inst::new(Op::NativeCall, 0, imp_cpu), Inst::op(Op::Ret)],
    );
    b.add_function_slots(
        "get_gpu",
        FunctionFlags::NONE,
        slots,
        vec![Inst::new(Op::NativeCall, 0, imp_gpu), Inst::op(Op::Ret)],
    );
    let mirx_bytes = b.encode_mirx().expect("encode native api mirx");

    let dir = std::env::temp_dir().join(format!("aigo_mirx_native_test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("native_probe.mirx");
    std::fs::write(&path, mirx_bytes).unwrap();

    let mut mgr = MirxThemeManager::new(vec![dir.clone()]);
    mgr.load_file(&path).expect("load native probe");

    let snap = TelemetrySnapshot {
        cpu_usage_pct: 63.0,
        gpu_temp_c: Some(58.0),
        ..TelemetrySnapshot::default()
    };
    let cpu_val = mgr
        .call_fn("get_cpu", &[], &snap, TempUnit::Celsius)
        .expect("call get_cpu");
    let gpu_val = mgr
        .call_fn("get_gpu", &[], &snap, TempUnit::Celsius)
        .expect("call get_gpu");
    assert_eq!(cpu_val, Val::i32(63));
    assert_eq!(gpu_val, Val::i32(58));

    let gpu_f = mgr
        .call_fn("get_gpu", &[], &snap, TempUnit::Fahrenheit)
        .expect("call get_gpu F");
    assert_eq!(gpu_f, Val::i32(136));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sdk_v1_matches_model_slots_to_every_read_only_native_call() {
    let fields = [
        ("cpu_usage", 42),
        ("cpu_temp", 77),
        ("cpu_freq", 4200),
        ("gpu_temp", 149),
        ("gpu_usage", 75),
        ("gpu_power", 126),
        ("gpu_freq", 1875),
        ("mem_usage", 46),
        ("disk_usage", 22),
        ("uptime_secs", i32::MAX),
        ("clock_hour", 12),
        ("clock_min", 34),
        ("clock_sec", 56),
    ];
    let snap = TelemetrySnapshot {
        cpu_usage_pct: 41.6,
        cpu_temp_c: Some(25.),
        cpu_freq_mhz: Some(4200),
        gpu_temp_c: Some(65.),
        gpu_usage_pct: Some(75.),
        gpu_power_w: Some(125.6),
        gpu_freq_mhz: Some(1875),
        mem_usage_pct: 46.,
        disk_usage_pct: 22.,
        uptime_secs: u64::MAX,
        clock_hms: "12:34:56".into(),
        ..Default::default()
    };
    let desc = aigo_api::AigoTelemetryApi::description();
    assert_eq!(desc.version, 1);
    assert_eq!(desc.callables().count(), fields.len());
    let mut b = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::MODELS.union(CapabilityMask::HOST_WRITE));
    b.add_model(
        "AigoTelemetryV1",
        false,
        &fields.map(|(name, _)| (name, ModelFieldSchema::FLAG_OBSERVED, Val::i32(0))),
    );
    let dep = b.add_native_dependency(desc.namespace, desc.version, desc.fingerprint);
    for (name, _) in fields {
        let id = desc
            .callables()
            .find_map(|(id, c)| match c {
                CallableRef::Fn { item, .. } if item.name == name => Some(id),
                _ => None,
            })
            .unwrap();
        let import = b.add_native_import(dep, id, 0, 1);
        b.add_function_slots(
            name,
            FunctionFlags::NONE,
            FunctionSlots {
                param_slots: 0,
                ret_slots: 1,
                local_slots: 0,
                max_stack: 2,
            },
            vec![Inst::new(Op::NativeCall, 0, import), Inst::op(Op::Ret)],
        );
    }
    let module = Module::from_mirx(b.encode_mirx().unwrap()).unwrap();
    let mut rt = MirxRuntimeState::new(320, 320).unwrap();
    let id = rt.app.load_module(&module).unwrap().id();
    rt.module_id = Some(id);
    rt.bind_telemetry_model(id);
    for sample in [&snap, &TelemetrySnapshot::default()] {
        rt.push_telemetry(sample, TempUnit::Fahrenheit).unwrap();
        for (idx, (name, expected)) in fields.iter().enumerate() {
            let value = rt.app.call_module_fn(id, name, &[]).unwrap();
            let runtime = rt.app.world.resource::<VmRuntime>().unwrap();
            let slot = runtime.find_model_slot(id, "AigoTelemetryV1").unwrap();
            let model = runtime.get_model_slot(slot).unwrap();
            assert_eq!(model.fields[idx].value, value, "{name}");
            if sample.cpu_temp_c.is_some() {
                assert_eq!(value, Val::i32(*expected), "{name}");
            } else if matches!(
                *name,
                "cpu_temp" | "cpu_freq" | "gpu_temp" | "gpu_usage" | "gpu_freq" | "gpu_power"
            ) {
                assert_eq!(value, Val::i32(-1), "{name}");
            }
        }
    }
    rt.teardown_module();
}
