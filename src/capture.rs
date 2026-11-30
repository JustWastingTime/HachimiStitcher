//! Windows: read the finished game frame from the swap chain Hachimi hands us.
//!
//! This only copies the back buffer into a CPU-readable texture. It does not
//! hook anything; Hachimi calls us from its existing Present hook.

use std::ffi::c_void;
use std::mem::ManuallyDrop;

use windows::core::Interface;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGISwapChain;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindowVisible};

use crate::stitch::Frame;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Rgba8,
    Bgra8,
    Rgb10A2,
}

fn layout_of(format: DXGI_FORMAT) -> Option<(Layout, DXGI_FORMAT)> {
    // Second value: concrete format to use when resolving MSAA.
    Some(match format {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_TYPELESS => (Layout::Rgba8, DXGI_FORMAT_R8G8B8A8_UNORM),
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => (Layout::Rgba8, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB),
        DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_TYPELESS => (Layout::Bgra8, DXGI_FORMAT_B8G8R8A8_UNORM),
        DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => (Layout::Bgra8, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB),
        DXGI_FORMAT_B8G8R8X8_UNORM | DXGI_FORMAT_B8G8R8X8_TYPELESS => (Layout::Bgra8, DXGI_FORMAT_B8G8R8X8_UNORM),
        DXGI_FORMAT_B8G8R8X8_UNORM_SRGB => (Layout::Bgra8, DXGI_FORMAT_B8G8R8X8_UNORM_SRGB),
        DXGI_FORMAT_R10G10B10A2_UNORM | DXGI_FORMAT_R10G10B10A2_TYPELESS => (Layout::Rgb10A2, DXGI_FORMAT_R10G10B10A2_UNORM),
        _ => return None,
    })
}

/// Returns the swap chain's window if it is a visible window of this process.
pub unsafe fn game_window(swapchain: *mut c_void) -> Option<HWND> {
    if swapchain.is_null() {
        return None;
    }
    let sc = ManuallyDrop::new(IDXGISwapChain::from_raw(swapchain));
    let desc = sc.GetDesc().ok()?;
    let hwnd = desc.OutputWindow;
    if hwnd.0.is_null() || !IsWindowVisible(hwnd).as_bool() {
        return None;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    (pid == GetCurrentProcessId()).then_some(hwnd)
}

pub struct Grabber {
    staging: Option<(ID3D11Texture2D, u32, u32, DXGI_FORMAT)>,
    resolve: Option<(ID3D11Texture2D, u32, u32, DXGI_FORMAT)>,
}

impl Grabber {
    pub const fn new() -> Self {
        Self { staging: None, resolve: None }
    }

    /// Drop GPU resources (call when capture ends).
    pub fn release(&mut self) {
        self.staging = None;
        self.resolve = None;
    }

    pub unsafe fn grab(&mut self, swapchain: *mut c_void) -> Result<Frame, String> {
        let sc = ManuallyDrop::new(IDXGISwapChain::from_raw(swapchain));
        let back: ID3D11Texture2D = sc
            .GetBuffer(0)
            .map_err(|e| format!("This game build doesn't use a Direct3D 11 swap chain ({e})."))?;
        let device: ID3D11Device = back.GetDevice().map_err(|e| e.to_string())?;
        let ctx: ID3D11DeviceContext = device.GetImmediateContext().map_err(|e| e.to_string())?;

        let mut desc = D3D11_TEXTURE2D_DESC::default();
        back.GetDesc(&mut desc);
        let (layout, concrete) =
            layout_of(desc.Format).ok_or_else(|| format!("Unsupported back buffer format {:?}", desc.Format))?;
        let (w, h) = (desc.Width, desc.Height);

        // Multisampled back buffers must be resolved before they can be copied to staging.
        let source: ID3D11Texture2D = if desc.SampleDesc.Count > 1 {
            let tex = Self::ensure(&device, &mut self.resolve, w, h, concrete, false)?;
            ctx.ResolveSubresource(&tex, 0, &back, 0, concrete);
            tex
        } else {
            back.clone()
        };
        let staging_format = if desc.SampleDesc.Count > 1 { concrete } else { desc.Format };
        let staging = Self::ensure(&device, &mut self.staging, w, h, staging_format, true)?;
        ctx.CopyResource(&staging, &source);

        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            .map_err(|e| format!("Map failed: {e}"))?;
        let (wu, hu) = (w as usize, h as usize);
        let mut rgba = vec![0u8; wu * hu * 4];
        let pitch = mapped.RowPitch as usize;
        let base = mapped.pData as *const u8;
        for y in 0..hu {
            let src = std::slice::from_raw_parts(base.add(y * pitch), wu * 4);
            let dst = &mut rgba[y * wu * 4..(y + 1) * wu * 4];
            match layout {
                Layout::Rgba8 => dst.copy_from_slice(src),
                Layout::Bgra8 => {
                    for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                        d[0] = s[2];
                        d[1] = s[1];
                        d[2] = s[0];
                        d[3] = 255;
                    }
                }
                Layout::Rgb10A2 => {
                    for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                        let v = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
                        d[0] = ((v & 0x3ff) >> 2) as u8;
                        d[1] = (((v >> 10) & 0x3ff) >> 2) as u8;
                        d[2] = (((v >> 20) & 0x3ff) >> 2) as u8;
                        d[3] = 255;
                    }
                }
            }
        }
        ctx.Unmap(&staging, 0);
        Ok(Frame::new(wu, hu, rgba))
    }

    unsafe fn ensure(
        device: &ID3D11Device,
        slot: &mut Option<(ID3D11Texture2D, u32, u32, DXGI_FORMAT)>,
        w: u32,
        h: u32,
        format: DXGI_FORMAT,
        staging: bool,
    ) -> Result<ID3D11Texture2D, String> {
        if let Some((tex, sw, sh, sf)) = slot {
            if *sw == w && *sh == h && *sf == format {
                return Ok(tex.clone());
            }
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: if staging { D3D11_USAGE_STAGING } else { D3D11_USAGE_DEFAULT },
            BindFlags: 0,
            CPUAccessFlags: if staging { D3D11_CPU_ACCESS_READ.0 as u32 } else { 0 },
            MiscFlags: 0,
        };
        let mut tex: Option<ID3D11Texture2D> = None;
        device
            .CreateTexture2D(&desc, None, Some(&mut tex))
            .map_err(|e| format!("CreateTexture2D failed: {e}"))?;
        let tex = tex.ok_or("CreateTexture2D returned nothing")?;
        *slot = Some((tex.clone(), w, h, format));
        Ok(tex)
    }
}
