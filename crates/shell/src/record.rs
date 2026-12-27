//! Filming a part of the screen: choose it, and it goes on until somebody stops it.
use crate::jobs::{Link, Msg};
use smooth_core::i18n::tr;
use smooth_platform::record::{Eye, Film, Gif, Mp4};
use smooth_platform::util::{foreground, local_now, thread};
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// x, y, width, height on the desktop.
type Part = (i32, i32, i32, i32);
static BUSY: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
/// Nobody wants to find a film of the whole night.
const LONGEST: Duration = Duration::from_secs(30 * 60);
const LONGEST_GIF: Duration = Duration::from_secs(60);

fn stop() {
    STOP.store(true, SeqCst);
}
/// The program ends. A film without its end cannot be played.
pub fn finish() {
    stop();
    let since = Instant::now();
    while BUSY.load(SeqCst) && since.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(20));
    }
}
/// Let the user choose a part of this screen, and film it.
pub fn start(link: &Link, screen: Part, gif: bool) {
    if BUSY.swap(true, SeqCst) {
        return stop();
    }
    STOP.store(false, SeqCst);
    let link = link.clone();
    thread("record", move || {
        if let Some(part) = choose(screen) {
            link.send(Msg::Recording);
            let done = film(part, part == even(screen), gif);
            link.send(Msg::Recorded(done.map_err(|e| e.message())));
        }
        BUSY.store(false, SeqCst);
    });
}
/// Films have to have even sides.
fn even((x, y, w, h): Part) -> Part {
    (x, y, w & !1, h & !1)
}

fn film(part: Part, whole: bool, gif: bool) -> Result<String> {
    let (x, y, w, h) = part;
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
    let dir = home.join("Videos").join(smooth_core::APP);
    std::fs::create_dir_all(&dir).map_err(Error::from)?;
    let path = dir.join(format!("{} {}.{}", tr("Recording"), smooth_core::date::stamp(local_now()), if gif { "gif" } else { "mp4" }));
    // As many as a film needs, and fewer for a GIF, which would be too large to send.
    let (fps, longest) = if gif { (12, LONGEST_GIF) } else { (25, LONGEST) };
    let write = || -> Result<()> {
        let mut eye = Eye::new(x, y, w, h)?;
        let mut film: Box<dyn Film> = if gif { Box::new(Gif::new(&path, w, h)?) } else { Box::new(Mp4::new(&path, w, h, fps)?) };
        let around = if whole { None } else { edge(part) };
        let (since, mut next) = (Instant::now(), Duration::ZERO);
        while !STOP.load(SeqCst) && since.elapsed() < longest {
            film.add(eye.look(), since.elapsed())?;
            let mut m = MSG::default();
            while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&m) };
            }
            // Late ones are left out, not made up for.
            next = (next + Duration::from_secs(1) / fps).max(since.elapsed());
            std::thread::sleep(next - since.elapsed().min(next));
        }
        if let Some(h) = around {
            let _ = unsafe { DestroyWindow(h) };
        }
        film.end(since.elapsed())
    };
    write().inspect_err(|_| drop(std::fs::remove_file(&path)))?;
    Ok(path.to_string_lossy().into_owned())
}

/// A red line around what is filmed, outside of it.
fn edge((x, y, w, h): Part) -> Option<HWND> {
    const LINE: i32 = 3;
    unsafe {
        let class = w!("SmoothEdge");
        let module = GetModuleHandleW(None).ok()?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(DefWindowProcW_), hInstance: module.into(), lpszClassName: class, hbrBackground: CreateSolidBrush(COLORREF(0x4040f0)), ..Default::default() });
        let (fw, fh) = (w + 2 * LINE, h + 2 * LINE);
        let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        let f = CreateWindowExW(style, class, w!("Smooth"), WS_POPUP, x - LINE, y - LINE, fw, fh, None, None, Some(module.into()), None).ok()?;
        let (all, hole) = (CreateRectRgn(0, 0, fw, fh), CreateRectRgn(LINE, LINE, fw - LINE, fh - LINE));
        CombineRgn(Some(all), Some(all), Some(hole), RGN_DIFF);
        let _ = DeleteObject(hole.into());
        // The window owns it from now on.
        SetWindowRgn(f, Some(all), true);
        let _ = SetLayeredWindowAttributes(f, COLORREF(0), 255, LWA_ALPHA);
        let _ = ShowWindow(f, SW_SHOWNOACTIVATE);
        Some(f)
    }
}
#[allow(non_snake_case)]
unsafe extern "system" fn DefWindowProcW_(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

// Choosing.

/// What this colour is painted with can be seen through.
const HOLE: COLORREF = COLORREF(0x010203);
thread_local! {
    /// Where the button went down, where the pointer is, and whether it was let go.
    static DRAG: Cell<(Option<POINT>, POINT, bool)> = const { Cell::new((None, POINT { x: 0, y: 0 }, false)) };
}
fn between(a: POINT, b: POINT) -> RECT {
    RECT { left: a.x.min(b.x), top: a.y.min(b.y), right: a.x.max(b.x), bottom: a.y.max(b.y) }
}
fn shade(dc: HDC, h: HWND) {
    let mut all = RECT::default();
    unsafe {
        let _ = GetClientRect(h, &mut all);
        // Put together out of sight, or it would flicker.
        let mem = CreateCompatibleDC(Some(dc));
        let bmp = CreateCompatibleBitmap(dc, all.right, all.bottom);
        let old = SelectObject(mem, bmp.into());
        FillRect(mem, &all, HBRUSH(GetStockObject(BLACK_BRUSH).0));
        if let (Some(from), to, _) = DRAG.get() {
            let r = between(from, to);
            let line = RECT { left: r.left - 2, top: r.top - 2, right: r.right + 2, bottom: r.bottom + 2 };
            FillRect(mem, &line, HBRUSH(GetStockObject(WHITE_BRUSH).0));
            let hole = CreateSolidBrush(HOLE);
            FillRect(mem, &r, hole);
            let _ = DeleteObject(hole.into());
        } else {
            let size = (all.bottom / 45).max(18);
            let font = CreateFontW(-size, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Segoe UI"));
            let was = SelectObject(mem, font.into());
            SetTextColor(mem, COLORREF(0xffffff));
            SetBkMode(mem, TRANSPARENT);
            let mut t: Vec<u16> = tr("Drag over what to record. A click takes the whole screen, Esc closes").encode_utf16().collect();
            DrawTextW(mem, &mut t, &mut all, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            SelectObject(mem, was);
            let _ = DeleteObject(font.into());
        }
        let _ = BitBlt(dc, 0, 0, all.right, all.bottom, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old);
        let _ = (DeleteObject(bmp.into()), DeleteDC(mem));
    }
}
unsafe extern "system" fn choosing(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let at = POINT { x: (l.0 & 0xffff) as i16 as i32, y: (l.0 >> 16 & 0xffff) as i16 as i32 };
    unsafe {
        match m {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                shade(dc, h);
                let _ = EndPaint(h, &ps);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_LBUTTONDOWN => {
                SetCapture(h);
                DRAG.set((Some(at), at, false));
            }
            WM_MOUSEMOVE => {
                if let (Some(from), _, false) = DRAG.get() {
                    DRAG.set((Some(from), at, false));
                    let _ = InvalidateRect(Some(h), None, false);
                }
            }
            WM_LBUTTONUP => {
                if let (Some(from), ..) = DRAG.get() {
                    DRAG.set((Some(from), at, true));
                    let _ = ReleaseCapture();
                    PostQuitMessage(0);
                }
            }
            WM_KEYDOWN if w.0 as u16 != VK_ESCAPE.0 => {}
            WM_KEYDOWN | WM_RBUTTONUP | WM_KILLFOCUS | WM_CLOSE => PostQuitMessage(0),
            _ => return DefWindowProcW(h, m, w, l),
        }
    }
    LRESULT(0)
}
fn choose(screen: Part) -> Option<Part> {
    let (x, y, w, h) = screen;
    unsafe {
        let class = w!("SmoothChoose");
        let module = GetModuleHandleW(None).ok()?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(choosing), hInstance: module.into(), lpszClassName: class, hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(), ..Default::default() });
        DRAG.set((None, POINT::default(), false));
        let f = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED, class, w!("Smooth"), WS_POPUP, x, y, w, h, None, None, Some(module.into()), None).ok()?;
        let _ = SetLayeredWindowAttributes(f, HOLE, 150, LWA_COLORKEY | LWA_ALPHA);
        let _ = ShowWindow(f, SW_SHOW);
        foreground(f);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        let _ = DestroyWindow(f);
        // The end of the choosing is still in the queue and is not the end of the film.
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {}
        let (Some(from), to, true) = DRAG.get() else { return None };
        let r = between(from, to);
        let (cw, ch) = (r.right - r.left, r.bottom - r.top);
        Some(match cw.max(ch) {
            0..8 => even(screen),
            // What encodes films does not take less.
            _ => {
                let (cw, ch) = (cw.max(64).min(w), ch.max(64).min(h));
                even((x + r.left.clamp(0, w - cw), y + r.top.clamp(0, h - ch), cw, ch))
            }
        })
    }
}
