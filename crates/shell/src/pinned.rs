//! A picture that stays in front of everything: drag it, turn the wheel over it to make it larger, and a right click,
//! a double click or Esc puts it away.
use smooth_platform::image::{self, Pixels};
use smooth_platform::util::thread;
use std::cell::RefCell;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static PICTURE: RefCell<Option<Pixels>> = const { RefCell::new(None) };
}

fn paint(dc: HDC, h: HWND, p: &Pixels) {
    let (w, ph) = (p.w as i32, p.h as i32);
    let info =
        BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -ph, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(h, &mut r);
        SetStretchBltMode(dc, HALFTONE);
        StretchDIBits(dc, 0, 0, r.right, r.bottom, 0, 0, w, ph, Some(p.bgra.as_ptr() as _), &info, DIB_RGB_COLORS, SRCCOPY);
    }
}
/// Another step of the wheel. The point under the pointer stays where it is.
fn zoom(h: HWND, steps: f32, x: i32, y: i32) {
    let Some((pw, ph)) = PICTURE.with_borrow(|p| p.as_ref().map(|p| (p.w as f32, p.h as f32))) else { return };
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
        let was = (r.right - r.left) as f32;
        let w = (was * 1.1f32.powf(steps)).clamp(80.0, (pw * 3.0).max(80.0));
        let k = w / was;
        let to = |at: i32, edge: i32| at - ((at - edge) as f32 * k) as i32;
        let _ = SetWindowPos(h, None, to(x, r.left), to(y, r.top), w as i32, (w * ph / pw) as i32, SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = InvalidateRect(Some(h), None, false);
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                PICTURE.with_borrow(|p| p.as_ref().map(|p| paint(dc, h, p)));
                let _ = EndPaint(h, &ps);
            }
            WM_ERASEBKGND => return LRESULT(1),
            // All of it is there to be dragged.
            WM_NCHITTEST => return LRESULT(HTCAPTION as isize),
            WM_MOUSEWHEEL => zoom(h, (w.0 >> 16) as i16 as f32 / 120.0, (l.0 & 0xffff) as i16 as i32, (l.0 >> 16 & 0xffff) as i16 as i32),
            WM_NCRBUTTONUP | WM_NCLBUTTONDBLCLK | WM_CLOSE => PostQuitMessage(0),
            WM_KEYDOWN if w.0 as u16 == VK_ESCAPE.0 => PostQuitMessage(0),
            _ => return DefWindowProcW(h, m, w, l),
        }
    }
    LRESULT(0)
}

/// In the middle of this screen (`x, y, w, h`).
pub fn start(path: String, (x, y, w, h): (i32, i32, i32, i32)) {
    thread("pinned", move || unsafe {
        let Ok(p) = image::load(&path, 2560) else { return };
        let (pw, ph) = (p.w as f32, p.h as f32);
        let k = (w as f32 * 0.5 / pw).min(h as f32 * 0.6 / ph).min(1.0);
        let (iw, ih) = ((pw * k).max(80.0) as i32, (ph * k).max(40.0) as i32);
        PICTURE.set(Some(p));
        let class = w!("SmoothPinned");
        let module = GetModuleHandleW(None).unwrap_or_default();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: class, hCursor: LoadCursorW(None, IDC_SIZEALL).unwrap_or_default(), ..Default::default() });
        let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        let Ok(h) = CreateWindowExW(style, class, w!("Smooth"), WS_POPUP, x + (w - iw) / 2, y + (h - ih) / 2, iw, ih, None, None, Some(module.into()), None) else { return };
        let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND as *const _ as _, 4);
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        let _ = DestroyWindow(h);
    });
}
