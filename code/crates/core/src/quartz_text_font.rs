//! Specialize a private TrueType character map for each 256-scalar block used in
//! a Quartz PDF. Glyphs 1..=256 carry selection geometry; their ink is invisible.
use std::ffi::c_void;

const TEMPLATE: &[u8] = include_bytes!("native/text-layer.ttf");

fn checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

fn mapping_font(block: u32) -> Vec<u8> {
    // The SFNT directory and table layouts below belong to our fixed template.
    let mut bytes = TEMPLATE.to_vec();
    let count = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
    let base = block << 8;
    let mut adjustment = 0;
    for record in (12..12 + 16 * count).step_by(16) {
        let offset =
            u32::from_be_bytes(bytes[record + 8..record + 12].try_into().unwrap()) as usize;
        let len = u32::from_be_bytes(bytes[record + 12..record + 16].try_into().unwrap()) as usize;
        let table = &mut bytes[offset..offset + len];
        match &TEMPLATE[record..record + 4] {
            b"cmap" => {
                // One encoding record, followed by a format 12 subtable with one group.
                table[28..32].copy_from_slice(&base.to_be_bytes());
                table[32..36].copy_from_slice(&(base + 255).to_be_bytes());
            }
            b"name" => {
                let marker: Vec<_> = "TitoraText0000"
                    .encode_utf16()
                    .flat_map(u16::to_be_bytes)
                    .collect();
                let suffix: Vec<_> = format!("{block:04X}")
                    .encode_utf16()
                    .flat_map(u16::to_be_bytes)
                    .collect();
                for (start, name) in TEMPLATE[offset..offset + len]
                    .windows(marker.len())
                    .enumerate()
                {
                    if name == marker {
                        let end = start + marker.len();
                        table[end - suffix.len()..end].copy_from_slice(&suffix);
                    }
                }
            }
            b"OS/2" => {
                table[64..66].copy_from_slice(&(base.min(0xffff) as u16).to_be_bytes());
                table[66..68].copy_from_slice(&((base + 255).min(0xffff) as u16).to_be_bytes());
            }
            b"head" => {
                adjustment = offset + 8;
                table[8..12].fill(0);
            }
            _ => continue,
        }
        let sum = checksum(table);
        bytes[record + 4..record + 8].copy_from_slice(&sum.to_be_bytes());
    }
    let sum = 0xb1b0afbau32.wrapping_sub(checksum(&bytes));
    bytes[adjustment..adjustment + 4].copy_from_slice(&sum.to_be_bytes());
    bytes
}

unsafe extern "C" {
    fn titora_copy_graphics_font(data: *const u8, len: usize) -> *mut c_void;
}

#[unsafe(no_mangle)]
extern "C" fn titora_mapping_font(block: u32) -> *mut c_void {
    if block > 0x10ff {
        return std::ptr::null_mut();
    }
    let bytes = mapping_font(block);
    unsafe { titora_copy_graphics_font(bytes.as_ptr(), bytes.len()) }
}
