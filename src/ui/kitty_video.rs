//! High-FPS Kitty Graphics Protocol video renderer using POSIX shared memory (`t=s`)
//! and raw RGB24 (`f=24`) pixel buffers on a fixed image ID to avoid PTY/base64 bottlenecks.

use image::DynamicImage;
use ratatui::layout::Rect;
use std::io::{self, Write};
use std::sync::atomic::{AtomicU64, Ordering};

/// Fixed Kitty image ID reused for every live call video frame (avoids ID/texture churn).
pub const KITTY_VIDEO_IMAGE_ID: u32 = 424_242;

static SHM_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Minimal RFC 4648 base64 encoder (used only for the short POSIX shm object name).
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = if chunk.len() > 1 { chunk[1] as usize } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as usize } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) & 0x3F] as char);
        out.push(TABLE[(n >> 12) & 0x3F] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(n >> 6) & 0x3F] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[n & 0x3F] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Fast aspect-preserving RGB24 downscaler using integer-stride nearest sampling.
/// Never upscales frames smaller than `(max_px_w, max_px_h)`.
pub fn fast_rgb24_fit_pixels(src: &DynamicImage, max_px_w: u32, max_px_h: u32) -> (Vec<u8>, u32, u32) {
    let src_w = src.width().max(1);
    let src_h = src.height().max(1);
    let max_w = max_px_w.max(1);
    let max_h = max_px_h.max(1);

    // Compute integer aspect-preserving dimensions capped at (max_w, max_h)
    let (dst_w, dst_h) = if src_w <= max_w && src_h <= max_h {
        (src_w, src_h)
    } else if (src_w as u64) * (max_h as u64) >= (src_h as u64) * (max_w as u64) {
        let h = (((src_h as u64) * (max_w as u64)) / (src_w as u64)).max(1) as u32;
        (max_w, h.min(max_h))
    } else {
        let w = (((src_w as u64) * (max_h as u64)) / (src_h as u64)).max(1) as u32;
        (w.min(max_w), max_h)
    };

    let rgb_src = src.to_rgb8();
    if dst_w == src_w && dst_h == src_h {
        return (rgb_src.into_raw(), src_w, src_h);
    }

    let raw = rgb_src.as_raw();
    let stride = (src_w as usize) * 3;
    let mut dst = Vec::with_capacity((dst_w as usize) * (dst_h as usize) * 3);
    for dy in 0..dst_h as usize {
        let sy = (dy * src_h as usize) / dst_h as usize;
        let row_off = sy * stride;
        for dx in 0..dst_w as usize {
            let sx = (dx * src_w as usize) / dst_w as usize;
            let idx = row_off + sx * 3;
            dst.push(raw[idx]);
            dst.push(raw[idx + 1]);
            dst.push(raw[idx + 2]);
        }
    }
    (dst, dst_w, dst_h)
}

/// Builds the Kitty Graphics Protocol escape sequence for a POSIX shared-memory (`t=s`)
/// raw RGB24 (`f=24`) frame placed at `(row_1idx, col_1idx)` on `KITTY_VIDEO_IMAGE_ID`.
pub fn build_kitty_shm_escape(
    shm_name: &str,
    img_w: u32,
    img_h: u32,
    cols: u16,
    rows: u16,
    row_1idx: u16,
    col_1idx: u16,
) -> String {
    let name_b64 = base64_encode(shm_name.as_bytes());
    format!(
        "\x1b[{row};{col}H\x1b_Ga=T,t=s,f=24,s={img_w},v={img_h},i={id},c={cols},r={rows},q=2,C=1;{b64}\x1b\\",
        row = row_1idx.max(1),
        col = col_1idx.max(1),
        img_w = img_w.max(1),
        img_h = img_h.max(1),
        id = KITTY_VIDEO_IMAGE_ID,
        cols = cols.max(1),
        rows = rows.max(1),
        b64 = name_b64,
    )
}

/// Writes raw RGB24 pixel bytes into a new POSIX shared memory object (`0600` perms)
/// and returns its object name (e.g. `/stoat-vid-1234-0`).
/// Note: Kitty automatically calls `shm_unlink` on `t=s` objects after reading them.
#[cfg(unix)]
pub fn write_posix_shm_rgb24(rgb: &[u8]) -> io::Result<String> {
    use std::ffi::CString;

    if rgb.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Empty RGB buffer"));
    }

    let pid = std::process::id();
    let seq = SHM_COUNTER.fetch_add(1, Ordering::Relaxed);
    let shm_name = format!("/stoat-vid-{}-{}", pid, seq);
    let c_name = CString::new(shm_name.as_str())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Invalid shm name"))?;

    unsafe {
        let fd = libc::shm_open(
            c_name.as_ptr(),
            libc::O_CREAT | libc::O_EXCL | libc::O_RDWR,
            0o600,
        );
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::ftruncate(fd, rgb.len() as libc::off_t) != 0 {
            let err = io::Error::last_os_error();
            libc::close(fd);
            libc::shm_unlink(c_name.as_ptr());
            return Err(err);
        }
        let ptr = libc::mmap(
            std::ptr::null_mut(),
            rgb.len(),
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd,
            0,
        );
        if ptr == libc::MAP_FAILED {
            let err = io::Error::last_os_error();
            libc::close(fd);
            libc::shm_unlink(c_name.as_ptr());
            return Err(err);
        }
        std::ptr::copy_nonoverlapping(rgb.as_ptr(), ptr as *mut u8, rgb.len());
        libc::munmap(ptr, rgb.len());
        libc::close(fd);
    }

    Ok(shm_name)
}

#[cfg(not(unix))]
pub fn write_posix_shm_rgb24(_rgb: &[u8]) -> io::Result<String> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "POSIX shm requires Unix"))
}

/// Downscales `img` to the exact target cell rect pixel dimensions, writes raw RGB24
/// to POSIX shared memory (`t=s`), and emits the compact Kitty escape sequence to stdout.
pub fn emit_kitty_shm_frame(img: &DynamicImage, rect: Rect, font_w: u16, font_h: u16) -> io::Result<()> {
    if rect.width == 0 || rect.height == 0 {
        return Ok(());
    }
    let max_px_w = (rect.width as u32).saturating_mul(font_w.max(1) as u32).max(1);
    let max_px_h = (rect.height as u32).saturating_mul(font_h.max(1) as u32).max(1);
    let (rgb, img_w, img_h) = fast_rgb24_fit_pixels(img, max_px_w, max_px_h);
    let shm_name = write_posix_shm_rgb24(&rgb)?;
    let seq = build_kitty_shm_escape(
        &shm_name,
        img_w,
        img_h,
        rect.width,
        rect.height,
        rect.top().saturating_add(1),
        rect.left().saturating_add(1),
    );
    let mut out = io::stdout();
    out.write_all(seq.as_bytes())?;
    out.flush()
}

/// Deletes the fixed Kitty live-video image ID (`a=d,d=i`).
pub fn clear_kitty_video_image() {
    let seq = format!("\x1b_Ga=d,d=i,i={},q=2;\x1b\\", KITTY_VIDEO_IMAGE_ID);
    let mut out = io::stdout();
    let _ = out.write_all(seq.as_bytes());
    let _ = out.flush();
}
