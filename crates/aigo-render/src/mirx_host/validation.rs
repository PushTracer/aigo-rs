//! Offline module checks shared by the package importer and the runtime.
//! No instantiation, telemetry access, mounting or guest code execution.
use super::*;

pub const MAX_MODULE_BYTES: u64 = 4 * 1024 * 1024;

pub fn validate_module(bytes: &[u8]) -> Result<(), String> {
    verified(bytes).map(|_| ())
}

pub(super) fn verified(bytes: &[u8]) -> Result<(Module, InspectReport, String), String> {
    if bytes.len() as u64 > MAX_MODULE_BYTES {
        return Err("module exceeds 4 MiB".into());
    }
    let report =
        inspect_mirx(bytes).map_err(|e| format!("mirvm verification rejected module: {e}"))?;
    if report.blueprint_count > 512 || report.bundle_asset_count > 32 || report.model_count > 32 {
        return Err("VM package budget exceeded".into());
    }
    let meta = Module::probe_mirx(bytes).map_err(|e| format!("mirvm probe failed: {e}"))?;
    let module =
        Module::from_mirx(bytes.to_vec()).map_err(|e| format!("mirvm module load failed: {e}"))?;
    verify_callback_exits(&module)?;
    let compose = pick_compose_export(&meta.composes).ok_or("VM theme has no compose export")?;
    Ok((module, report, compose))
}

fn pick_compose_export(composes: &[String]) -> Option<String> {
    for preferred in ["main", "root", "theme"] {
        if composes.iter().any(|c| c == preferred) {
            return Some(preferred.to_string());
        }
    }
    composes.first().cloned()
}

// mirvm 0.65 stops exhausted callbacks, but OutOfFuel is not a TrapCode.
// Reject bytecode with no reachable exit before replacing the working module.
// Data-dependent loops still rely on the runtime instruction budget.
pub(super) fn verify_callback_exits(module: &Module) -> Result<(), String> {
    let view = module.view().ok_or("missing verified module")?;
    let mut seen = Vec::new();
    let mut pending = Vec::new();
    for index in 0..view.function_count() {
        let code = view
            .get_function(index)
            .and_then(|header| view.function_code(header))
            .ok_or("invalid function")?;
        let (words, tail) = code.as_chunks::<4>();
        if !tail.is_empty() {
            return Err("unaligned function".into());
        }
        if words.is_empty() {
            continue;
        }
        seen.clear();
        seen.resize(words.len(), false);
        pending.clear();
        pending.push(0usize);
        let mut exit = false;
        while let Some(pc) = pending.pop() {
            if pc >= words.len() || seen[pc] {
                continue;
            }
            seen[pc] = true;
            let inst = Inst::from_bytes(words[pc]).ok_or("invalid instruction")?;
            match inst.op {
                Op::Return | Op::ReturnVal | Op::Ret | Op::Trap => {
                    exit = true;
                    break;
                }
                Op::Switch => {
                    let table = words
                        .get(pc + 1..=pc + 1 + usize::from(inst.imm))
                        .ok_or("invalid switch table")?;
                    for entry in table {
                        let target = Inst::from_bytes(*entry)
                            .filter(|i| i.op == Op::CaseTarget)
                            .ok_or("invalid switch target")?;
                        pending.push(usize::from(target.imm));
                    }
                }
                Op::Jump => pending.push(usize::from(inst.imm)),
                Op::JumpIfFalse | Op::JumpIfTrue => {
                    pending.push(usize::from(inst.imm));
                    pending.push(pc + 1);
                }
                _ => pending.push(pc + 1),
            }
        }
        if !exit {
            return Err(format!(
                "VM function {index} has no reachable exit before fuel exhaustion"
            ));
        }
    }
    Ok(())
}
