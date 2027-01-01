use std::env;
use std::fs;
use std::path::PathBuf;

/// Pure-Rust x86_64 COFF `.rsrc` generator embedding `assets/app.ico` (RT_ICON + RT_GROUP_ICON)
/// and `assets/app.manifest` (RT_MANIFEST) without requiring external `rc.exe` or `windres.exe`.
fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=assets/button.png");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let machine: u16 = match target_arch.as_str() {
        "x86_64" => 0x8664, // IMAGE_FILE_MACHINE_AMD64
        "x86" => 0x014C,    // IMAGE_FILE_MACHINE_I386
        "aarch64" => 0xAA64, // IMAGE_FILE_MACHINE_ARM64
        _ => return,
    };

    let reloc_type: u16 = match target_arch.as_str() {
        "x86_64" => 0x0003,  // IMAGE_REL_AMD64_ADDR32NB
        "x86" => 0x0007,     // IMAGE_REL_I386_DIR32NB
        "aarch64" => 0x0002, // IMAGE_REL_ARM64_ADDR32NB
        _ => return,
    };

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_bytes = fs::read(manifest_dir.join("assets").join("app.ico"))
        .expect("Failed to read assets/app.ico");
    let manifest_bytes = fs::read(manifest_dir.join("assets").join("app.manifest"))
        .expect("Failed to read assets/app.manifest");

    let (icon_frames, group_icon) = parse_ico(&ico_bytes);
    assert!(!icon_frames.is_empty(), "assets/app.ico contains no frames");

    // Resource types MUST be sorted in ascending numerical ID order:
    //   RT_ICON = 3
    //   RT_GROUP_ICON = 14
    //   RT_MANIFEST = 24
    let mut rt_icon_entries: Vec<(u32, Vec<u8>)> = Vec::with_capacity(icon_frames.len());
    for (idx, frame) in icon_frames.into_iter().enumerate() {
        rt_icon_entries.push(((idx as u32) + 1, frame));
    }

    let types: Vec<(u32, Vec<(u32, Vec<u8>)>)> = vec![
        (3, rt_icon_entries),
        (14, vec![(1, group_icon)]),
        (24, vec![(1, manifest_bytes)]),
    ];

    let coff_obj = build_rsrc_coff(machine, reloc_type, &types);
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let obj_path = out_dir.join("typeless_resources.o");
    fs::write(&obj_path, coff_obj).expect("Failed to write typeless_resources.o");

    // Link only into binary targets (avoid conflicting with unit-test harness if undesired,
    // though rustc-link-arg-bins safely links into TypelessFloat.exe).
    println!("cargo:rustc-link-arg-bins={}", obj_path.display());
}

fn parse_ico(data: &[u8]) -> (Vec<Vec<u8>>, Vec<u8>) {
    assert!(data.len() >= 6, "Invalid .ico header");
    let reserved = u16::from_le_bytes([data[0], data[1]]);
    let ico_type = u16::from_le_bytes([data[2], data[3]]);
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    assert_eq!(reserved, 0, "Invalid .ico reserved field");
    assert_eq!(ico_type, 1, "Expected icon type 1");
    assert!(data.len() >= 6 + count * 16, "Truncated .ico directory");

    let mut frames = Vec::with_capacity(count);
    let mut grp = Vec::with_capacity(6 + count * 14);
    grp.extend_from_slice(&0u16.to_le_bytes()); // idReserved
    grp.extend_from_slice(&1u16.to_le_bytes()); // idType = ICON
    grp.extend_from_slice(&(count as u16).to_le_bytes()); // idCount

    for i in 0..count {
        let base = 6 + i * 16;
        let width = data[base];
        let height = data[base + 1];
        let color_count = data[base + 2];
        let res = data[base + 3];
        let planes = u16::from_le_bytes([data[base + 4], data[base + 5]]);
        let bit_count = u16::from_le_bytes([data[base + 6], data[base + 7]]);
        let bytes_in_res = u32::from_le_bytes([
            data[base + 8],
            data[base + 9],
            data[base + 10],
            data[base + 11],
        ]);
        let image_offset = u32::from_le_bytes([
            data[base + 12],
            data[base + 13],
            data[base + 14],
            data[base + 15],
        ]) as usize;

        let end = image_offset + (bytes_in_res as usize);
        assert!(end <= data.len(), "Icon frame out of bounds");
        frames.push(data[image_offset..end].to_vec());

        // GRPICONDIRENTRY (14 bytes)
        grp.push(width);
        grp.push(height);
        grp.push(color_count);
        grp.push(res);
        grp.extend_from_slice(&planes.to_le_bytes());
        grp.extend_from_slice(&bit_count.to_le_bytes());
        grp.extend_from_slice(&bytes_in_res.to_le_bytes());
        grp.extend_from_slice(&((i as u16) + 1).to_le_bytes()); // nID
    }

    (frames, grp)
}

fn build_rsrc_coff(
    machine: u16,
    reloc_type: u16,
    types: &[(u32, Vec<(u32, Vec<u8>)>)],
) -> Vec<u8> {
    const LANG_EN_US: u32 = 0x0409;
    const DIR_HDR: usize = 16;
    const DIR_ENTRY: usize = 8;
    const DATA_ENTRY: usize = 16;

    // 1. Compute exact layout offsets within `.rsrc`:
    //   [Root Type Dir]
    //   [Name Dir per Type]
    //   [Lang Dir per (Type, Name)]
    //   [Data Entry per (Type, Name)]
    //   [Aligned raw payloads]
    let num_types = types.len();
    let total_items: usize = types.iter().map(|(_, items)| items.len()).sum();

    let root_size = DIR_HDR + num_types * DIR_ENTRY;
    let mut name_dir_offsets = Vec::with_capacity(num_types);
    let mut cursor = root_size;
    for (_, items) in types {
        name_dir_offsets.push(cursor);
        cursor += DIR_HDR + items.len() * DIR_ENTRY;
    }

    let mut lang_dir_offsets = Vec::with_capacity(total_items);
    for _ in 0..total_items {
        lang_dir_offsets.push(cursor);
        cursor += DIR_HDR + DIR_ENTRY;
    }

    let mut data_entry_offsets = Vec::with_capacity(total_items);
    for _ in 0..total_items {
        data_entry_offsets.push(cursor);
        cursor += DATA_ENTRY;
    }

    // Align payload start to 4 bytes
    cursor = (cursor + 3) & !3;
    let mut payload_offsets = Vec::with_capacity(total_items);
    for (_, items) in types {
        for (_, bytes) in items {
            payload_offsets.push(cursor);
            cursor += (bytes.len() + 3) & !3;
        }
    }

    let mut rsrc = Vec::with_capacity(cursor);
    let mut relocations: Vec<u32> = Vec::with_capacity(total_items);

    // Root directory (Level 1: Types)
    write_dir_header(&mut rsrc, num_types as u16);
    for (ti, (type_id, _)) in types.iter().enumerate() {
        rsrc.extend_from_slice(&type_id.to_le_bytes());
        rsrc.extend_from_slice(&(0x8000_0000u32 | (name_dir_offsets[ti] as u32)).to_le_bytes());
    }

    // Level 2: Name/ID directories
    let mut item_idx = 0usize;
    for (_, items) in types {
        write_dir_header(&mut rsrc, items.len() as u16);
        for (name_id, _) in items {
            rsrc.extend_from_slice(&name_id.to_le_bytes());
            rsrc.extend_from_slice(
                &(0x8000_0000u32 | (lang_dir_offsets[item_idx] as u32)).to_le_bytes(),
            );
            item_idx += 1;
        }
    }

    // Level 3: Language directories
    for idx in 0..total_items {
        write_dir_header(&mut rsrc, 1);
        rsrc.extend_from_slice(&LANG_EN_US.to_le_bytes());
        rsrc.extend_from_slice(&(data_entry_offsets[idx] as u32).to_le_bytes());
    }

    // IMAGE_RESOURCE_DATA_ENTRY records
    item_idx = 0;
    for (_, items) in types {
        for (_, bytes) in items {
            let offset_field_rva = rsrc.len() as u32;
            relocations.push(offset_field_rva);
            rsrc.extend_from_slice(&(payload_offsets[item_idx] as u32).to_le_bytes()); // OffsetToData (relocated)
            rsrc.extend_from_slice(&(bytes.len() as u32).to_le_bytes()); // Size
            rsrc.extend_from_slice(&0u32.to_le_bytes()); // CodePage
            rsrc.extend_from_slice(&0u32.to_le_bytes()); // Reserved
            item_idx += 1;
        }
    }

    while rsrc.len() % 4 != 0 {
        rsrc.push(0);
    }

    // Raw payloads
    for (_, items) in types {
        for (_, bytes) in items {
            rsrc.extend_from_slice(bytes);
            while rsrc.len() % 4 != 0 {
                rsrc.push(0);
            }
        }
    }

    assert_eq!(rsrc.len(), cursor);

    // 2. Wrap `.rsrc` in a standard COFF object file
    let ptr_to_raw_data: u32 = 20 + 40; // COFF header (20) + 1 section header (40)
    let ptr_to_relocs: u32 = ptr_to_raw_data + (rsrc.len() as u32);
    let ptr_to_symtab: u32 = ptr_to_relocs + ((relocations.len() as u32) * 10);

    let mut obj = Vec::with_capacity((ptr_to_symtab as usize) + 18 + 4);

    // COFF File Header (20 bytes)
    obj.extend_from_slice(&machine.to_le_bytes()); // Machine
    obj.extend_from_slice(&1u16.to_le_bytes()); // NumberOfSections
    obj.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    obj.extend_from_slice(&ptr_to_symtab.to_le_bytes()); // PointerToSymbolTable
    obj.extend_from_slice(&1u32.to_le_bytes()); // NumberOfSymbols
    obj.extend_from_slice(&0u16.to_le_bytes()); // SizeOfOptionalHeader
    obj.extend_from_slice(&0u16.to_le_bytes()); // Characteristics

    // Section Header ".rsrc" (40 bytes)
    obj.extend_from_slice(b".rsrc\0\0\0"); // Name
    obj.extend_from_slice(&0u32.to_le_bytes()); // VirtualSize
    obj.extend_from_slice(&0u32.to_le_bytes()); // VirtualAddress
    obj.extend_from_slice(&(rsrc.len() as u32).to_le_bytes()); // SizeOfRawData
    obj.extend_from_slice(&ptr_to_raw_data.to_le_bytes()); // PointerToRawData
    obj.extend_from_slice(&ptr_to_relocs.to_le_bytes()); // PointerToRelocations
    obj.extend_from_slice(&0u32.to_le_bytes()); // PointerToLinenumbers
    obj.extend_from_slice(&(relocations.len() as u16).to_le_bytes()); // NumberOfRelocations
    obj.extend_from_slice(&0u16.to_le_bytes()); // NumberOfLinenumbers
    obj.extend_from_slice(&0x4030_0040u32.to_le_bytes()); // CNT_INITIALIZED_DATA | ALIGN_4BYTES | MEM_READ

    // Section raw bytes
    obj.extend_from_slice(&rsrc);

    // Relocations (10 bytes each)
    for field_va in relocations {
        obj.extend_from_slice(&field_va.to_le_bytes()); // VirtualAddress
        obj.extend_from_slice(&0u32.to_le_bytes()); // SymbolTableIndex (.rsrc)
        obj.extend_from_slice(&reloc_type.to_le_bytes()); // Type
    }

    // Symbol Table: 1 section symbol for `.rsrc` (18 bytes)
    obj.extend_from_slice(b".rsrc\0\0\0"); // ShortName
    obj.extend_from_slice(&0u32.to_le_bytes()); // Value
    obj.extend_from_slice(&1i16.to_le_bytes()); // SectionNumber (1-based)
    obj.extend_from_slice(&0u16.to_le_bytes()); // Type
    obj.push(3); // StorageClass = IMAGE_SYM_CLASS_STATIC
    obj.push(0); // NumberOfAuxSymbols

    // Empty String Table (4 bytes length)
    obj.extend_from_slice(&4u32.to_le_bytes());

    obj
}

fn write_dir_header(buf: &mut Vec<u8>, id_entries: u16) {
    buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    buf.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    buf.extend_from_slice(&0u16.to_le_bytes()); // MajorVersion
    buf.extend_from_slice(&0u16.to_le_bytes()); // MinorVersion
    buf.extend_from_slice(&0u16.to_le_bytes()); // NumberOfNamedEntries
    buf.extend_from_slice(&id_entries.to_le_bytes()); // NumberOfIdEntries
}
