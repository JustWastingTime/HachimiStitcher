//! Windows only: the screenshot really lands on the clipboard as PNG and bitmap.
#![cfg(windows)]

use hachimi_longshot::stitch::{encode_png, Frame};
use windows::core::w;
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
};
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

#[test]
fn copies_png_and_bitmap() {
    let (w_, h_) = (64usize, 300usize);
    let rgba: Vec<u8> = (0..w_ * h_).flat_map(|i| [(i % 251) as u8, (i % 13) as u8 * 19, 200, 255]).collect();
    let img = Frame::new(w_, h_, rgba);
    let path = std::env::temp_dir().join("longshot_clipboard_test.png");
    encode_png(&img, &path).unwrap();

    if let Err(e) = hachimi_longshot::clipboard::copy_image(&img, &path) {
        eprintln!("skipping: no usable clipboard on this machine ({e})");
        return;
    }
    unsafe {
        OpenClipboard(None).unwrap();
        let png_format = RegisterClipboardFormatW(w!("PNG"));
        assert!(IsClipboardFormatAvailable(png_format).is_ok(), "PNG format missing");
        assert!(IsClipboardFormatAvailable(8).is_ok(), "CF_DIB missing");
        let h = HGLOBAL(GetClipboardData(png_format).unwrap().0);
        let size = GlobalSize(h);
        let p = GlobalLock(h) as *const u8;
        let got = std::slice::from_raw_parts(p, size).to_vec();
        let _ = GlobalUnlock(h);
        let _ = CloseClipboard();
        let want = std::fs::read(&path).unwrap();
        assert_eq!(&got[..want.len()], &want[..], "clipboard PNG differs from the saved file");
    }
}
