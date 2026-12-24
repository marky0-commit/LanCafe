use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/lancafe.manifest");
    println!("cargo:rerun-if-env-changed=LANCAFE_EMBED_DIR");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));

    // Stage optional GZIP-compressed app payloads for LanCafe-Setup.exe self-extractor
    let embed_dir = env::var("LANCAFE_EMBED_DIR").ok().map(PathBuf::from);
    for fname in ["LanCafeServer.exe.gz", "LanCafeClient.exe.gz"] {
        let dst = out_dir.join(fname);
        if let Some(ref dir) = embed_dir {
            let src = dir.join(fname);
            println!("cargo:rerun-if-changed={}", src.display());
            if src.is_file() {
                fs::copy(&src, &dst).unwrap_or_else(|e| panic!("Failed to stage {fname}: {e}"));
                continue;
            }
        }
        // Empty stub when building without embedded payloads (e.g., cargo test / app binaries)
        let _ = fs::write(&dst, &[]);
    }

    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "windows" {
        return;
    }

    let manifest_src = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR missing"))
        .join("assets")
        .join("lancafe.manifest");
    let manifest_dst = out_dir.join("lancafe.manifest");
    fs::copy(&manifest_src, &manifest_dst).expect("Failed to copy lancafe.manifest");

    let ico_path = out_dir.join("lancafe.ico");
    write_lancafe_ico(&ico_path).expect("Failed to generate lancafe.ico");

    let rc_path = out_dir.join("lancafe.rc");
    let rc_content = "1 ICON \"lancafe.ico\"\n1 24 \"lancafe.manifest\"\n";
    fs::write(&rc_path, rc_content).expect("Failed to write lancafe.rc");

    let res_path = out_dir.join("lancafe.res");

    if let Some(rc_exe) = find_rc_exe() {
        let status = Command::new(&rc_exe)
            .arg("/nologo")
            .arg("/fo")
            .arg(&res_path)
            .arg(&rc_path)
            .current_dir(&out_dir)
            .status();

        if let Ok(st) = status {
            if st.success() && res_path.exists() {
                // Apply to binary targets only so `cargo test` executables stay un-elevated.
                println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
                println!("cargo:rustc-link-arg-bins={}", res_path.display());
                return;
            }
        }
    }

    // Fallback if rc.exe is unavailable
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:level='requireAdministrator' uiAccess='false'");
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if kits_bin.is_dir() {
        let mut versions: Vec<PathBuf> = fs::read_dir(kits_bin)
            .ok()?
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.join("x64").join("rc.exe").is_file())
            .collect();
        versions.sort();
        if let Some(best) = versions.pop() {
            return Some(best.join("x64").join("rc.exe"));
        }
    }
    None
}

/// Generates a crisp multi-size (32x32 + 16x16, 32-bpp BGRA) Windows `.ico` file:
/// royal-blue (#2563EB) rounded monitor badge with bright cyan/white inner screen & stand.
fn write_lancafe_ico(path: &Path) -> std::io::Result<()> {
    let img32 = render_dib_icon(32);
    let img16 = render_dib_icon(16);

    let mut out = Vec::with_capacity(6 + 32 + img32.len() + img16.len());
    // ICONDIR header
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type = ICO
    out.extend_from_slice(&2u16.to_le_bytes()); // count = 2

    let offset32 = (6 + 16 * 2) as u32;
    let offset16 = offset32 + img32.len() as u32;

    for (dim, len, off) in [(32u8, img32.len() as u32, offset32), (16u8, img16.len() as u32, offset16)] {
        out.push(dim); // width
        out.push(dim); // height
        out.push(0);   // color count
        out.push(0);   // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bit count
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&off.to_le_bytes());
    }

    out.extend_from_slice(&img32);
    out.extend_from_slice(&img16);
    fs::write(path, out)
}

fn render_dib_icon(size: u32) -> Vec<u8> {
    let s = size as i32;
    let xor_len = (size * size * 4) as usize;
    let mask_row_bytes = ((size + 31) / 32 * 4) as usize;
    let mask_len = mask_row_bytes * size as usize;

    let mut data = Vec::with_capacity(40 + xor_len + mask_len);
    // BITMAPINFOHEADER
    data.extend_from_slice(&40u32.to_le_bytes()); // biSize
    data.extend_from_slice(&s.to_le_bytes()); // biWidth
    data.extend_from_slice(&(s * 2).to_le_bytes()); // biHeight (XOR + AND mask)
    data.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    data.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    data.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
    data.extend_from_slice(&((xor_len + mask_len) as u32).to_le_bytes()); // biSizeImage
    data.extend_from_slice(&0i32.to_le_bytes());
    data.extend_from_slice(&0i32.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());

    let mut xor_pixels = vec![0u8; xor_len];
    let mut and_mask = vec![0u8; mask_len];

    let r_outer = (size as f32 * 0.22).max(2.0);
    let pad = (size as f32 * 0.06).max(0.5);

    // Normalized monitor frame coordinates inside badge
    let fx0 = size as f32 * 0.18;
    let fx1 = size as f32 * 0.82;
    let fy0 = size as f32 * 0.20;
    let fy1 = size as f32 * 0.68;

    let sx0 = size as f32 * 0.25;
    let sx1 = size as f32 * 0.75;
    let sy0 = size as f32 * 0.27;
    let sy1 = size as f32 * 0.61;

    let neck_x0 = size as f32 * 0.44;
    let neck_x1 = size as f32 * 0.56;
    let neck_y0 = fy1;
    let neck_y1 = size as f32 * 0.78;

    let base_x0 = size as f32 * 0.30;
    let base_x1 = size as f32 * 0.70;
    let base_y0 = size as f32 * 0.77;
    let base_y1 = size as f32 * 0.85;

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;

            let in_badge = rounded_rect_contains(px, py, pad, pad, size as f32 - pad, size as f32 - pad, r_outer);
            let bgra = if !in_badge {
                let row = (size - 1 - y) as usize;
                and_mask[row * mask_row_bytes + (x as usize / 8)] |= 0x80 >> (x % 8);
                [0u8, 0, 0, 0]
            } else {
                let in_screen = px >= sx0 && px <= sx1 && py >= sy0 && py <= sy1;
                let in_frame = px >= fx0 && px <= fx1 && py >= fy0 && py <= fy1;
                let in_neck = px >= neck_x0 && px <= neck_x1 && py >= neck_y0 && py <= neck_y1;
                let in_base = px >= base_x0 && px <= base_x1 && py >= base_y0 && py <= base_y1;

                if in_screen {
                    // Subtle cyan-to-white diagonal screen sheen
                    let t = ((px - sx0) / (sx1 - sx0) + (py - sy0) / (sy1 - sy0)) * 0.5;
                    let r = (232.0 - t * 65.0) as u8;
                    let g = (248.0 - t * 24.0) as u8;
                    let b = 255u8;
                    [b, g, r, 255]
                } else if in_frame || in_neck || in_base {
                    // Crisp white monitor bezel & stand
                    [255, 250, 245, 255]
                } else {
                    // Royal blue (#2563EB) badge with slight vertical depth
                    let t = py / size as f32;
                    let r = (0x25 as f32 + (1.0 - t) * 18.0).clamp(0.0, 255.0) as u8;
                    let g = (0x63 as f32 + (1.0 - t) * 24.0).clamp(0.0, 255.0) as u8;
                    let b = (0xEB as f32 - t * 20.0).clamp(0.0, 255.0) as u8;
                    [b, g, r, 255]
                }
            };

            // DIB rows are stored bottom-up
            let row = (size - 1 - y) as usize;
            let idx = (row * size as usize + x as usize) * 4;
            xor_pixels[idx..idx + 4].copy_from_slice(&bgra);
        }
    }

    data.extend_from_slice(&xor_pixels);
    data.extend_from_slice(&and_mask);
    data
}

fn rounded_rect_contains(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    if px < x0 || px > x1 || py < y0 || py > y1 {
        return false;
    }
    let cx = px.clamp(x0 + r, x1 - r);
    let cy = py.clamp(y0 + r, y1 - r);
    let dx = px - cx;
    let dy = py - cy;
    dx * dx + dy * dy <= r * r
}
