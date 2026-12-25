//! Pure-Rust Windows x86_64 COFF `.rsrc` icon embedder (zero `rc.exe` / `windres.exe` needed).
//!
//! Reads `../../assets/icon.ico` and emits `OUT_DIR/aigo_icon.o` containing:
//! - `RT_ICON` (type 3), IDs `1..=N` (raw ICO frame payloads)
//! - `RT_GROUP_ICON` (type 14), ID `1` (`GRPICONDIR` + `GRPICONDIRENTRY[]`)
//! with `IMAGE_REL_AMD64_ADDR32NB` (RVA) relocations on every `IMAGE_RESOURCE_DATA_ENTRY`.

use std::env;
use std::fs;
use std::path::PathBuf;

const RT_ICON: u32 = 3;
const RT_GROUP_ICON: u32 = 14;
const LANG_NEUTRAL: u32 = 0x0409; // en-US standard default

struct IcoFrame {
    width: u8,
    height: u8,
    color_count: u8,
    reserved: u8,
    planes: u16,
    bit_count: u16,
    bytes: Vec<u8>,
}

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if target_os != "windows" || target_arch != "x86_64" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico_path = manifest_dir.join("../../assets/icon.ico");
    println!("cargo:rerun-if-changed={}", ico_path.display());

    if !ico_path.is_file() {
        println!(
            "cargo:warning=assets/icon.ico not found; building without embedded PE icon"
        );
        return;
    }

    let ico_bytes = fs::read(&ico_path).expect("read assets/icon.ico");
    let frames = parse_ico(&ico_bytes).expect("parse assets/icon.ico");
    if frames.is_empty() {
        panic!("assets/icon.ico contains zero frames");
    }

    let coff = build_rsrc_coff(&frames);
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let obj_path = out_dir.join("aigo_icon.o");
    fs::write(&obj_path, coff).expect("write aigo_icon.o");
    println!("cargo:rustc-link-arg={}", obj_path.display());
}

fn parse_ico(data: &[u8]) -> Result<Vec<IcoFrame>, String> {
    if data.len() < 6 {
        return Err("ICO too short".to_string());
    }
    let reserved = u16::from_le_bytes([data[0], data[1]]);
    let ico_type = u16::from_le_bytes([data[2], data[3]]);
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    if reserved != 0 || ico_type != 1 {
        return Err("not a valid ICO file".to_string());
    }
    if data.len() < 6 + count * 16 {
        return Err("ICO directory truncated".to_string());
    }

    let mut frames = Vec::with_capacity(count);
    for i in 0..count {
        let base = 6 + i * 16;
        let size = u32::from_le_bytes([
            data[base + 8],
            data[base + 9],
            data[base + 10],
            data[base + 11],
        ]) as usize;
        let offset = u32::from_le_bytes([
            data[base + 12],
            data[base + 13],
            data[base + 14],
            data[base + 15],
        ]) as usize;
        if offset + size > data.len() {
            return Err(format!("ICO frame {i} out of bounds"));
        }
        frames.push(IcoFrame {
            width: data[base],
            height: data[base + 1],
            color_count: data[base + 2],
            reserved: data[base + 3],
            planes: u16::from_le_bytes([data[base + 4], data[base + 5]]),
            bit_count: u16::from_le_bytes([data[base + 6], data[base + 7]]),
            bytes: data[offset..offset + size].to_vec(),
        });
    }
    Ok(frames)
}

fn build_rsrc_coff(frames: &[IcoFrame]) -> Vec<u8> {
    // Build GRPICONDIR payload (resource type 14, id 1).
    let mut group = Vec::with_capacity(6 + frames.len() * 14);
    group.extend_from_slice(&0u16.to_le_bytes()); // reserved
    group.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    group.extend_from_slice(&(frames.len() as u16).to_le_bytes());
    for (idx, f) in frames.iter().enumerate() {
        group.push(f.width);
        group.push(f.height);
        group.push(f.color_count);
        group.push(f.reserved);
        group.extend_from_slice(&f.planes.to_le_bytes());
        group.extend_from_slice(&f.bit_count.to_le_bytes());
        group.extend_from_slice(&(f.bytes.len() as u32).to_le_bytes());
        group.extend_from_slice(&((idx + 1) as u16).to_le_bytes()); // nID = 1..=N
    }

    let n = frames.len();
    let total_entries = n + 1; // N RT_ICON + 1 RT_GROUP_ICON

    // Calculate deterministic offsets inside `.rsrc`:
    // Level 1: Root dir (16B) + 2 entries (16B) = 32B (types: 3, 14)
    let root_off = 0usize;
    let type_icon_dir_off = 32usize; // 16 + N*8
    let type_icon_dir_len = 16 + n * 8;
    let type_group_dir_off = type_icon_dir_off + type_icon_dir_len; // 16 + 1*8 = 24
    let type_group_dir_len = 24usize;

    let lang_dirs_off = type_group_dir_off + type_group_dir_len;
    // Each leaf lang dir: 16B header + 1 entry (8B) = 24B
    let data_entries_off = lang_dirs_off + total_entries * 24;
    let mut payload_off = data_entries_off + total_entries * 16;
    // Align payloads to 4 bytes.
    payload_off = (payload_off + 3) & !3;

    let mut rsrc = vec![0u8; payload_off];

    // Write Root directory (2 ID entries: RT_ICON=3, RT_GROUP_ICON=14)
    write_dir_header(&mut rsrc, root_off, 2);
    write_dir_entry(&mut rsrc, root_off + 16, RT_ICON, 0x8000_0000 | type_icon_dir_off as u32);
    write_dir_entry(&mut rsrc, root_off + 24, RT_GROUP_ICON, 0x8000_0000 | type_group_dir_off as u32);

    // Write RT_ICON name/id directory (N entries: 1..=N)
    write_dir_header(&mut rsrc, type_icon_dir_off, n as u16);
    for i in 0..n {
        let lang_off = lang_dirs_off + i * 24;
        write_dir_entry(
            &mut rsrc,
            type_icon_dir_off + 16 + i * 8,
            (i + 1) as u32,
            0x8000_0000 | lang_off as u32,
        );
    }

    // Write RT_GROUP_ICON name/id directory (1 entry: id 1)
    write_dir_header(&mut rsrc, type_group_dir_off, 1);
    let group_lang_off = lang_dirs_off + n * 24;
    write_dir_entry(
        &mut rsrc,
        type_group_dir_off + 16,
        1,
        0x8000_0000 | group_lang_off as u32,
    );

    // Write Level 3 lang dirs, IMAGE_RESOURCE_DATA_ENTRY structs, payloads, and relocations.
    let mut reloc_offsets = Vec::with_capacity(total_entries);

    for (i, f) in frames.iter().enumerate() {
        let lang_off = lang_dirs_off + i * 24;
        let data_ent_off = data_entries_off + i * 16;
        write_dir_header(&mut rsrc, lang_off, 1);
        write_dir_entry(&mut rsrc, lang_off + 16, LANG_NEUTRAL, data_ent_off as u32);

        let cur_payload_off = rsrc.len();
        rsrc.extend_from_slice(&f.bytes);
        while rsrc.len() % 4 != 0 {
            rsrc.push(0);
        }

        // IMAGE_RESOURCE_DATA_ENTRY: OffsetToData (RVA via relocation), Size, CodePage, Reserved
        write_u32(&mut rsrc, data_ent_off, cur_payload_off as u32);
        write_u32(&mut rsrc, data_ent_off + 4, f.bytes.len() as u32);
        write_u32(&mut rsrc, data_ent_off + 8, 0);
        write_u32(&mut rsrc, data_ent_off + 12, 0);
        reloc_offsets.push(data_ent_off as u32);
    }

    // Group icon leaf (index n)
    {
        let data_ent_off = data_entries_off + n * 16;
        write_dir_header(&mut rsrc, group_lang_off, 1);
        write_dir_entry(
            &mut rsrc,
            group_lang_off + 16,
            LANG_NEUTRAL,
            data_ent_off as u32,
        );

        let cur_payload_off = rsrc.len();
        rsrc.extend_from_slice(&group);
        while rsrc.len() % 4 != 0 {
            rsrc.push(0);
        }

        write_u32(&mut rsrc, data_ent_off, cur_payload_off as u32);
        write_u32(&mut rsrc, data_ent_off + 4, group.len() as u32);
        write_u32(&mut rsrc, data_ent_off + 8, 0);
        write_u32(&mut rsrc, data_ent_off + 12, 0);
        reloc_offsets.push(data_ent_off as u32);
    }

    // Assemble x86_64 COFF object file:
    // - COFF header (20B)
    // - 1 section header: `.rsrc` (40B)
    // - Section raw data (`rsrc`)
    // - Relocations (`reloc_offsets.len() * 10B`)
    // - Symbol table: 1 symbol `.rsrc` (18B)
    // - String table size (4B = 4)
    let raw_data_ptr = 20 + 40;
    let reloc_ptr = raw_data_ptr + rsrc.len();
    let symtab_ptr = reloc_ptr + reloc_offsets.len() * 10;

    let mut obj = Vec::with_capacity(symtab_ptr + 22);

    // IMAGE_FILE_HEADER
    obj.extend_from_slice(&0x8664u16.to_le_bytes()); // Machine = AMD64
    obj.extend_from_slice(&1u16.to_le_bytes()); // NumberOfSections
    obj.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    obj.extend_from_slice(&(symtab_ptr as u32).to_le_bytes()); // PointerToSymbolTable
    obj.extend_from_slice(&1u32.to_le_bytes()); // NumberOfSymbols
    obj.extend_from_slice(&0u16.to_le_bytes()); // SizeOfOptionalHeader
    obj.extend_from_slice(&0u16.to_le_bytes()); // Characteristics

    // IMAGE_SECTION_HEADER (`.rsrc`)
    obj.extend_from_slice(b".rsrc\0\0\0");
    obj.extend_from_slice(&0u32.to_le_bytes()); // VirtualSize
    obj.extend_from_slice(&0u32.to_le_bytes()); // VirtualAddress
    obj.extend_from_slice(&(rsrc.len() as u32).to_le_bytes()); // SizeOfRawData
    obj.extend_from_slice(&(raw_data_ptr as u32).to_le_bytes()); // PointerToRawData
    obj.extend_from_slice(&(reloc_ptr as u32).to_le_bytes()); // PointerToRelocations
    obj.extend_from_slice(&0u32.to_le_bytes()); // PointerToLinenumbers
    obj.extend_from_slice(&(reloc_offsets.len() as u16).to_le_bytes()); // NumberOfRelocations
    obj.extend_from_slice(&0u16.to_le_bytes()); // NumberOfLinenumbers
    obj.extend_from_slice(&0x4000_0040u32.to_le_bytes()); // CNT_INITIALIZED_DATA | MEM_READ

    // Section raw data
    obj.extend_from_slice(&rsrc);

    // IMAGE_RELOCATION entries: IMAGE_REL_AMD64_ADDR32NB (3) targeting symbol index 0 (`.rsrc`)
    for va in reloc_offsets {
        obj.extend_from_slice(&va.to_le_bytes());
        obj.extend_from_slice(&0u32.to_le_bytes()); // SymbolTableIndex = 0
        obj.extend_from_slice(&3u16.to_le_bytes()); // Type = IMAGE_REL_AMD64_ADDR32NB
    }

    // IMAGE_SYMBOL (18B): `.rsrc`, Value=0, SectionNumber=1, Type=0, StorageClass=STATIC(3), Aux=0
    obj.extend_from_slice(b".rsrc\0\0\0");
    obj.extend_from_slice(&0u32.to_le_bytes());
    obj.extend_from_slice(&1i16.to_le_bytes());
    obj.extend_from_slice(&0u16.to_le_bytes());
    obj.push(3); // IMAGE_SYM_CLASS_STATIC
    obj.push(0); // NumberOfAuxSymbols

    // Empty string table (4-byte length = 4)
    obj.extend_from_slice(&4u32.to_le_bytes());

    obj
}

fn write_dir_header(buf: &mut [u8], off: usize, num_id_entries: u16) {
    // Characteristics(4), TimeDateStamp(4), Major(2), Minor(2), NumNamed(2), NumId(2)
    buf[off..off + 14].fill(0);
    buf[off + 14..off + 16].copy_from_slice(&num_id_entries.to_le_bytes());
}

fn write_dir_entry(buf: &mut [u8], off: usize, id: u32, offset_to_data: u32) {
    write_u32(buf, off, id);
    write_u32(buf, off + 4, offset_to_data);
}

fn write_u32(buf: &mut [u8], off: usize, val: u32) {
    buf[off..off + 4].copy_from_slice(&val.to_le_bytes());
}
