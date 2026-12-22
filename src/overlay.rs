//! The see-through, click-through layer that shows where the panes are.

use crate::tree::Rect;
use crate::win::wide;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const RADIUS: f32 = 8.0; // Windows 11's own corner radius.
const LILAC: [u32; 3] = [0xa7, 0x8b, 0xfa];
const GREY: [u32; 3] = [0x94, 0x90, 0xa8];

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub rect: Rect,
    pub highlight: bool,
    pub empty: bool,
}

pub struct Overlay {
    hwnd: HWND,
    shown: Vec<Shape>,
}

/// Premultiplied BGRA.
fn pixel(rgb: [u32; 3], alpha: u32) -> u32 {
    let c = |v: u32| v * alpha / 255;
    alpha << 24 | c(rgb[0]) << 16 | c(rgb[1]) << 8 | c(rgb[2])
}

fn draw(pixels: &mut [u32], width: i32, height: i32, r: Rect, s: &Shape) {
    let rgb = if s.highlight { LILAC } else { GREY };
    let border = if s.highlight { 4.0 } else { 2.0 };
    let fill = pixel(rgb, if s.highlight { 70 } else if s.empty { 45 } else { 0 });
    let line = pixel(rgb, 230);
    let edge = RADIUS.max(border).ceil() as i32;
    for y in r.t.max(0)..r.b.min(height) {
        let row = &mut pixels[(y * width) as usize..][..width as usize];
        let near_y = (y - r.t).min(r.b - 1 - y);
        for x in r.l.max(0)..r.r.min(width) {
            let near_x = (x - r.l).min(r.r - 1 - x);
            row[x as usize] = if near_x >= edge && near_y >= edge {
                fill
            } else {
                // Distance to the rounded outline, positive inside.
                let (dx, dy) = (near_x as f32 + 0.5, near_y as f32 + 0.5);
                let inside = if dx < RADIUS && dy < RADIUS {
                    RADIUS - (RADIUS - dx).hypot(RADIUS - dy)
                } else {
                    dx.min(dy)
                };
                if inside <= 0.0 {
                    0
                } else if inside < border {
                    line
                } else {
                    fill
                }
            };
        }
    }
}

impl Overlay {
    pub fn new(instance: HINSTANCE) -> Self {
        let class = wide("GhostpaneOverlay");
        let hwnd = unsafe {
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(DefWindowProcW);
            wc.hInstance = instance;
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        Self { hwnd, shown: Vec::new() }
    }

    pub fn visible(&self) -> bool {
        !self.shown.is_empty()
    }

    pub fn hide(&mut self) {
        if self.visible() {
            self.shown.clear();
            unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }

    pub fn show(&mut self, shapes: Vec<Shape>) {
        if shapes == self.shown {
            return;
        }
        if shapes.is_empty() {
            return self.hide();
        }
        // Cover just the panes, whichever monitors they are on.
        let l = shapes.iter().map(|s| s.rect.l).min().unwrap();
        let t = shapes.iter().map(|s| s.rect.t).min().unwrap();
        let w = shapes.iter().map(|s| s.rect.r).max().unwrap() - l;
        let h = shapes.iter().map(|s| s.rect.b).max().unwrap() - t;
        if w <= 0 || h <= 0 {
            return;
        }
        unsafe {
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut bits = null_mut();
            let dc = CreateCompatibleDC(null_mut());
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if !bitmap.is_null() && !bits.is_null() {
                let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
                for s in &shapes {
                    let r = s.rect;
                    draw(pixels, w, h, Rect::new(r.l - l, r.t - t, r.r - l, r.b - t), s);
                }
                let old = SelectObject(dc, bitmap as _);
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(
                    self.hwnd,
                    null_mut(),
                    &POINT { x: l, y: t },
                    &SIZE { cx: w, cy: h },
                    dc,
                    &POINT { x: 0, y: 0 },
                    0,
                    &blend,
                    ULW_ALPHA,
                );
                SelectObject(dc, old);
                let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
                SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, keep);
                self.shown = shapes;
            }
            DeleteObject(bitmap as _);
            DeleteDC(dc);
        }
    }
}
