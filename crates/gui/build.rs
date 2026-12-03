//! Generates a crisp 64x64 Fluent Glass EQ icon (.ico) and embeds it into AetherEQ.exe.

use std::fs;
use std::path::Path;

fn main() {
    let out_dir = std::env::var("OUT_DIR").unwrap();
    let ico_path = Path::new(&out_dir).join("aethereq.ico");
    let rc_path = Path::new(&out_dir).join("aethereq.rc");
    let obj_path = Path::new(&out_dir).join("aethereq_res.o");

    write_ico(&ico_path, 64);

    // Use forward slashes inside .rc so windres handles spaces in paths cleanly
    let ico_rc = ico_path.to_string_lossy().replace('\\', "/");
    let rc_content = format!("1 ICON \"{ico_rc}\"\n");
    fs::write(&rc_path, rc_content).expect("write aethereq.rc");

    let status = std::process::Command::new("windres")
        .args([
            "-i",
            rc_path.to_str().unwrap(),
            "-o",
            obj_path.to_str().unwrap(),
            "-O",
            "coff",
            "-F",
            "pe-x86-64",
        ])
        .status()
        .expect("Failed to execute windres");
    assert!(status.success(), "windres failed with {status}");

    println!("cargo:rustc-link-arg={}", obj_path.display());
    println!("cargo:rerun-if-changed=build.rs");
}

/// Renders a 64x64 RGBA Fluent Glass squircle with glowing cyan/emerald EQ bars
/// and writes a valid uncompressed BMP-in-ICO file.
fn write_ico(path: &Path, size: u32) {
    let w = size as i32;
    let h = size as i32;
    let mut bgra = vec![0u8; (w * h * 4) as usize];

    let bar_heights = [0.32_f32, 0.62, 0.85, 0.52, 0.72];
    let bar_w = (size as f32 * 0.10) as i32;
    let gap = (size as f32 * 0.05) as i32;
    let total_w = bar_heights.len() as i32 * bar_w + (bar_heights.len() as i32 - 1) * gap;
    let start_x = (w - total_w) / 2;

    for y in 0..h {
        for x in 0..w {
            // Rounded square mask
            let cx = (x as f32 + 0.5) - (w as f32 * 0.5);
            let cy = (y as f32 + 0.5) - (h as f32 * 0.5);
            let half = w as f32 * 0.46;
            let r = w as f32 * 0.22;
            let qx = cx.abs() - (half - r);
            let qy = cy.abs() - (half - r);
            let dist = (qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0) - r;

            let (mut red, mut green, mut blue, mut alpha) = (0u8, 0u8, 0u8, 0u8);
            if dist <= 0.5 {
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                // Deep obsidian gradient background
                let grad = y as f32 / h as f32;
                red = (15.0 + grad * 10.0) as u8;
                green = (22.0 + grad * 14.0) as u8;
                blue = (34.0 + grad * 20.0) as u8;
                alpha = (cov * 255.0) as u8;

                // Subtle cyan rim
                if dist > -1.8 {
                    red = 56;
                    green = 189;
                    blue = 248;
                }

                // 5 glowing EQ bars
                for (bi, &bh_frac) in bar_heights.iter().enumerate() {
                    let bx0 = start_x + bi as i32 * (bar_w + gap);
                    let bx1 = bx0 + bar_w;
                    let bh = (h as f32 * 0.62 * bh_frac) as i32;
                    let by0 = (h - bh) / 2;
                    let by1 = by0 + bh;
                    if x >= bx0 && x < bx1 && y >= by0 && y < by1 {
                        let t = (y - by0) as f32 / (bh.max(1) as f32);
                        // Cyan (#38BDF8) top -> Emerald (#22C55E) bottom
                        red = (56.0 * (1.0 - t) + 34.0 * t) as u8;
                        green = (189.0 * (1.0 - t) + 197.0 * t) as u8;
                        blue = (248.0 * (1.0 - t) + 94.0 * t) as u8;
                    }
                }
            }

            // ICO BMP stores rows bottom-to-top in BGRA order
            let dst_y = (h - 1 - y) as usize;
            let idx = (dst_y * w as usize + x as usize) * 4;
            bgra[idx] = blue;
            bgra[idx + 1] = green;
            bgra[idx + 2] = red;
            bgra[idx + 3] = alpha;
        }
    }

    let and_mask_row = ((size + 31) / 32) * 4;
    let and_mask_size = (and_mask_row * size) as usize;
    let dib_size = 40 + bgra.len() + and_mask_size;

    let mut ico = Vec::with_capacity(22 + dib_size);
    // ICONDIR (6 bytes)
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type = ICO
    ico.extend_from_slice(&1u16.to_le_bytes()); // count = 1
    // ICONDIRENTRY (16 bytes)
    ico.push(if size >= 256 { 0 } else { size as u8 });
    ico.push(if size >= 256 { 0 } else { size as u8 });
    ico.push(0); // color count
    ico.push(0); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // planes
    ico.extend_from_slice(&32u16.to_le_bytes()); // bpp
    ico.extend_from_slice(&(dib_size as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes()); // offset
    // BITMAPINFOHEADER (40 bytes)
    ico.extend_from_slice(&40u32.to_le_bytes());
    ico.extend_from_slice(&(size as i32).to_le_bytes());
    ico.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // height * 2 for XOR+AND
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&32u16.to_le_bytes());
    ico.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    ico.extend_from_slice(&(bgra.len() as u32).to_le_bytes());
    ico.extend_from_slice(&0i32.to_le_bytes());
    ico.extend_from_slice(&0i32.to_le_bytes());
    ico.extend_from_slice(&0u32.to_le_bytes());
    ico.extend_from_slice(&0u32.to_le_bytes());
    // Pixel data + empty AND mask
    ico.extend_from_slice(&bgra);
    ico.resize(ico.len() + and_mask_size, 0);

    let _ = fs::write(path, ico);
}
