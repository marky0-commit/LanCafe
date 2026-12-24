use crate::security::LockExecutionMode;
use image::codecs::jpeg::JpegEncoder;
use image::ColorType;

/// Computes aspect-ratio-preserving, even-aligned thumbnail/stream dimensions within `max_w x max_h`.
pub fn compute_scaled_dimensions(src_w: u32, src_h: u32, max_w: u16, max_h: u16) -> (u16, u16) {
    let sw = src_w.max(1) as f32;
    let sh = src_h.max(1) as f32;
    let mw = max_w.max(16) as f32;
    let mh = max_h.max(16) as f32;
    let scale = (mw / sw).min(mh / sh).min(1.0);
    let mut dw = (sw * scale).round() as u32;
    let mut dh = (sh * scale).round() as u32;
    // Keep even alignment for clean chroma subsampling / stride handling
    if dw % 2 == 1 {
        dw = dw.saturating_sub(1);
    }
    if dh % 2 == 1 {
        dh = dh.saturating_sub(1);
    }
    (dw.max(16) as u16, dh.max(16) as u16)
}

/// Captures the primary display as a compact JPEG frame on demand.
/// In `SimulatedHeadless`, synthesizes a deterministic gradient RGB8 frame without touching `GetDC`.
pub fn capture_screen_jpeg(
    exec_mode: LockExecutionMode,
    max_w: u16,
    max_h: u16,
    quality: u8,
) -> Option<(u16, u16, Vec<u8>)> {
    let q = quality.clamp(35, 85);
    if !exec_mode.is_live() {
        let (dw, dh) = compute_scaled_dimensions(1280, 720, max_w, max_h);
        let mut rgb = vec![0u8; dw as usize * dh as usize * 3];
        for y in 0..dh as usize {
            for x in 0..dw as usize {
                let idx = (y * dw as usize + x) * 3;
                rgb[idx] = ((x * 200) / dw as usize + 24) as u8;
                rgb[idx + 1] = ((y * 180) / dh as usize + 32) as u8;
                rgb[idx + 2] = 96u8;
            }
        }
        return encode_rgb_jpeg(dw, dh, &rgb, q).map(|b| (dw, dh, b));
    }

    unsafe { capture_gdi_primary_jpeg(max_w, max_h, q) }
}

fn encode_rgb_jpeg(w: u16, h: u16, rgb: &[u8], quality: u8) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((w as usize * h as usize) / 4);
    let mut enc = JpegEncoder::new_with_quality(&mut out, quality);
    enc.encode(rgb, w as u32, h as u32, ColorType::Rgb8.into()).ok()?;
    Some(out)
}

unsafe fn capture_gdi_primary_jpeg(max_w: u16, max_h: u16, quality: u8) -> Option<(u16, u16, Vec<u8>)> {
    use std::ptr::null_mut;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, SetBrushOrgEx, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, DIB_RGB_COLORS, HALFTONE, SRCCOPY,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    let src_w = GetSystemMetrics(SM_CXSCREEN);
    let src_h = GetSystemMetrics(SM_CYSCREEN);
    if src_w <= 0 || src_h <= 0 {
        return None;
    }
    let (dst_w, dst_h) = compute_scaled_dimensions(src_w as u32, src_h as u32, max_w, max_h);

    let hdc_screen = GetDC(null_mut());
    if hdc_screen.is_null() {
        return None;
    }
    let mem_dc = CreateCompatibleDC(hdc_screen);
    if mem_dc.is_null() {
        let _ = ReleaseDC(null_mut(), hdc_screen);
        return None;
    }

    let mut bmi: BITMAPINFO = std::mem::zeroed();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = dst_w as i32;
    // Negative height selects top-down DIB ordering so row 0 is the top of the screen
    bmi.bmiHeader.biHeight = -(dst_h as i32);
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;

    let mut bits_ptr: *mut core::ffi::c_void = null_mut();
    let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, null_mut(), 0);
    if hbmp.is_null() || bits_ptr.is_null() {
        if !hbmp.is_null() {
            let _ = DeleteObject(hbmp);
        }
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(null_mut(), hdc_screen);
        return None;
    }

    let old_bmp = SelectObject(mem_dc, hbmp);
    let _ = SetStretchBltMode(mem_dc, HALFTONE);
    let _ = SetBrushOrgEx(mem_dc, 0, 0, null_mut());
    let blt_ok = StretchBlt(
        mem_dc,
        0,
        0,
        dst_w as i32,
        dst_h as i32,
        hdc_screen,
        0,
        0,
        src_w,
        src_h,
        SRCCOPY,
    );

    let rgb_opt = if blt_ok != 0 {
        let pixel_count = dst_w as usize * dst_h as usize;
        let bgra = std::slice::from_raw_parts(bits_ptr as *const u8, pixel_count * 4);
        let mut rgb = vec![0u8; pixel_count * 3];
        for i in 0..pixel_count {
            let b = bgra[i * 4];
            let g = bgra[i * 4 + 1];
            let r = bgra[i * 4 + 2];
            rgb[i * 3] = r;
            rgb[i * 3 + 1] = g;
            rgb[i * 3 + 2] = b;
        }
        Some(rgb)
    } else {
        None
    };

    // Release all GDI resources BEFORE running JPEG encoding so leaks are impossible
    let _ = SelectObject(mem_dc, old_bmp);
    let _ = DeleteObject(hbmp);
    let _ = DeleteDC(mem_dc);
    let _ = ReleaseDC(null_mut(), hdc_screen);

    let rgb = rgb_opt?;
    let jpeg = encode_rgb_jpeg(dst_w, dst_h, &rgb, quality)?;
    Some((dst_w, dst_h, jpeg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_capture_jpeg_roundtrip_and_aspect_scaling() {
        assert_eq!(compute_scaled_dimensions(1920, 1080, 480, 270), (480, 270));
        assert_eq!(compute_scaled_dimensions(1920, 1080, 1280, 720), (1280, 720));
        assert_eq!(compute_scaled_dimensions(1366, 768, 480, 270), (480, 270));
        assert_eq!(compute_scaled_dimensions(1024, 768, 480, 270), (360, 270));

        let (w, h, jpeg) =
            capture_screen_jpeg(LockExecutionMode::SimulatedHeadless, 480, 270, 58).unwrap();
        assert_eq!((w, h), (480, 270));
        assert!(jpeg.len() > 500 && jpeg.len() < 120_000);
        let decoded = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (480, 270));
    }
}
