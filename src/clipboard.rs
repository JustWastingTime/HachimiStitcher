//! Windows: put a saved screenshot on the clipboard, as both a PNG (kept
//! lossless, used by browsers, Discord and most chat apps) and a plain
//! bitmap (CF_DIB, used by Paint, Office and older apps).

use std::path::Path;

use windows::core::w;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

use crate::stitch::Frame;

const CF_DIB: u32 = 8;

/// Copies `bytes` into a movable global memory block for the clipboard.
unsafe fn global_from(bytes: &[u8]) -> Result<HGLOBAL, String> {
    let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|e| format!("out of memory ({e})"))?;
    let p = GlobalLock(h) as *mut u8;
    if p.is_null() {
        let _ = GlobalFree(Some(h));
        return Err("could not lock clipboard memory".into());
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
    let _ = GlobalUnlock(h);
    Ok(h)
}

/// Put the image on the clipboard. `png_path` is the PNG just saved.
pub fn copy_image(img: &Frame, png_path: &Path) -> Result<(), String> {
    let png = std::fs::read(png_path).map_err(|e| format!("could not read the PNG ({e})"))?;
    let dib = crate::stitch::dib_bytes(img);
    unsafe {
        // Another app may hold the clipboard briefly; retry a few times.
        let mut opened = false;
        for _ in 0..10 {
            if OpenClipboard(None).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if !opened {
            return Err("the clipboard is busy".into());
        }
        let result = (|| {
            EmptyClipboard().map_err(|e| e.to_string())?;
            let png_format = RegisterClipboardFormatW(w!("PNG"));
            for (format, bytes) in [(png_format, &png), (CF_DIB, &dib)] {
                if format == 0 {
                    continue;
                }
                let h = global_from(bytes)?;
                // On success the clipboard owns the memory.
                if SetClipboardData(format, Some(HANDLE(h.0))).is_err() {
                    let _ = GlobalFree(Some(h));
                }
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
}
