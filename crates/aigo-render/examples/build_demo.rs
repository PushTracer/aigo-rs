//! Generate the bundled example with the exact VM ABI used by this build.
fn main() -> Result<(), String> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("usage: build_demo <output.mirx>")?;
    let bytes = aigo_render::build_demo_telemetry_mirx("AIGO-RS MIRVM")?;
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}
