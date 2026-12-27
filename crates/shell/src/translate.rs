//! The screen in another language: a picture of it, with every text replaced where it stands.
use crate::jobs::{Link, Msg};
use smooth_compose::{Align, Bitmap, Gfx, Painter, TextStyle};
use smooth_core::color::Color;
use smooth_core::i18n::tr;
use smooth_core::reading::{self, Block};
use smooth_core::{rect, Rect};
use smooth_platform::image::Pixels;
use smooth_platform::util::{foreground, thread};
use smooth_platform::{ocr, web};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Done {
    pub at: (i32, i32),
    pub picture: Pixels,
    pub blocks: Vec<(Block, String)>,
}

static BUSY: AtomicBool = AtomicBool::new(false);

/// Read this part of the screen and translate it. `false` if one is under way.
pub fn start(link: &Link, (x, y, w, h): (i32, i32, i32, i32), to: String) -> bool {
    if BUSY.swap(true, SeqCst) {
        return false;
    }
    let link = link.clone();
    thread("translate", move || {
        // What was open goes first, or it would be in the picture.
        std::thread::sleep(std::time::Duration::from_millis(220));
        let done = work(x, y, w, h, &to);
        BUSY.store(false, SeqCst);
        link.send(Msg::Translated(done));
    });
    true
}
fn work(x: i32, y: i32, w: i32, h: i32, to: &str) -> std::result::Result<Done, String> {
    translated(ocr::screen(x, y, w, h).ok_or(tr("The screen could not be read"))?, (x, y), to)
}
fn translated(picture: Pixels, at: (i32, i32), to: &str) -> std::result::Result<Done, String> {
    let lines = ocr::read(&picture).map_err(|_| tr("Windows has no text recognition for your languages"))?;
    let blocks = reading::blocks(&lines);
    if blocks.is_empty() {
        return Err(tr("No text found").into());
    }
    let texts: Vec<_> = blocks.iter().map(|b| b.text.clone()).collect();
    let mut out = vec![];
    for (which, form) in reading::ask(&texts) {
        let json = web::post(&reading::translator(to), &form).map_err(|e| format!("{}: {}", tr("The translator does not answer"), e.message()))?;
        let all = reading::answer(&json, which.len()).ok_or(tr("The translator does not answer"))?;
        let own = to.split('-').next().unwrap_or(to);
        for (i, (text, from)) in which.zip(all) {
            // What is in that language already stays as it is.
            if from.split('-').next() != Some(own) && text.trim() != texts[i].trim() {
                out.push((blocks[i].clone(), text));
            }
        }
    }
    if out.is_empty() {
        return Err(tr("Everything is in your language already").into());
    }
    Ok(Done { at, picture, blocks: out })
}

/// The colour behind a text and the one it is written in.
fn colours(p: &Pixels, r: Rect) -> (Color, Color) {
    let get = |x: f32, y: f32| {
        let (x, y) = ((x.max(0.0) as u32).min(p.w - 1), (y.max(0.0) as u32).min(p.h - 1));
        let i = ((y * p.w + x) * 4) as usize;
        [p.bgra[i + 2] as i32, p.bgra[i + 1] as i32, p.bgra[i] as i32]
    };
    let steps = (r.w as i32).clamp(8, 160);
    let mut around: Vec<[i32; 3]> = (0..steps).flat_map(|i| [r.y - 2.0, r.bottom() + 1.0].map(|y| get(r.x + r.w * i as f32 / steps as f32, y))).collect();
    around.sort_by_key(|c| c.iter().sum::<i32>());
    let back = around[around.len() / 2];
    let far = |c: &[i32; 3]| (0..3).map(|i| (c[i] - back[i]).pow(2)).sum::<i32>();
    let inside = (0..(r.h as i32).min(40)).flat_map(|y| (0..(r.w as i32).min(160)).map(move |x| (x, y))).map(|(x, y)| get(r.x + x as f32, r.y + y as f32));
    let ink = inside.max_by_key(far).unwrap_or(back);
    let col = |c: [i32; 3]| Color { r: c[0] as f32 / 255.0, g: c[1] as f32 / 255.0, b: c[2] as f32 / 255.0, a: 1.0 };
    let (back, ink) = (col(back), col(ink));
    // Pale on pale happens where the reader took a pattern for a text.
    let ink = if ink.contrast(back) > 2.5 {
        ink
    } else if back.luminance() > 0.4 {
        Color::BLACK
    } else {
        Color::WHITE
    };
    (back, ink)
}

pub fn paint(gfx: &Gfx, d: &Done) -> Result<Pixels> {
    let (w, h) = (d.picture.w, d.picture.h);
    let b = Bitmap::new(w, h, d.picture.bgra.clone());
    let bgra = gfx.offscreen(w, h, 1.0, |p| {
        p.image(&b, p.area(), 0.0, 1.0);
        for (i, (block, text)) in d.blocks.iter().enumerate() {
            write(p, d, i, block, text);
        }
        badge(p);
    })?;
    Ok(Pixels { w, h, bgra })
}
fn write(p: &mut Painter, d: &Done, i: usize, b: &Block, text: &str) {
    let (back, ink) = colours(&d.picture, b.r);
    // Translations are longer. Where nothing stands to the right, there is room.
    let right = d.blocks.iter().enumerate().filter(|(k, o)| *k != i && o.0.r.x > b.r.x && o.0.r.y < b.r.bottom() && o.0.r.bottom() > b.r.y).map(|(_, o)| o.0.r.x - 10.0);
    let room = right.fold((b.r.x + b.r.w * 1.5).min(p.area().w - 8.0), f32::min).max(b.r.right()) - b.r.x;
    let mut size = b.size.clamp(10.0, 90.0);
    // A single long word does not break, so it has to fit by itself.
    let word = text.split_whitespace().max_by_key(|w| w.chars().count()).unwrap_or(text);
    let fits = |size: f32| p.measure(word, size, 400) <= room && p.height(text, size, 400, room) <= b.r.h + b.size * 0.8;
    while size > (b.size * 0.6).max(9.0) && !fits(size) {
        size *= 0.95;
    }
    let (w, h) = p.shared().measure(text, size, 400, Some(room));
    let y = b.r.cy() - h / 2.0;
    let place = rect(b.r.x, y, w.ceil() + 2.0, h);
    let top = b.r.y.min(y);
    p.fill(rect(b.r.x - 4.0, top - 2.0, b.r.w.max(place.w) + 8.0, b.r.bottom().max(place.bottom()) - top + 4.0), 5.0, back);
    p.text(text, rect(place.x, place.y, room.max(place.w), place.h + 2.0), TextStyle { size, weight: 400, align: Align::Left, color: ink, wrap: true });
}
fn badge(p: &mut Painter) {
    let t = tr("Translated by Google. A click or any key closes");
    let w = p.measure(t, 14.0, 600) + 44.0;
    let r = rect((p.area().w - w) / 2.0, 22.0, w, 40.0);
    p.fill(r, 20.0, Color::BLACK.alpha(0.82));
    p.stroke(r, 20.0, 1.0, Color::WHITE.alpha(0.22));
    p.text(t, r, TextStyle { size: 14.0, weight: 600, align: Align::Center, color: Color::WHITE, wrap: false });
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                // SAFETY: `show` keeps the picture until this window is gone.
                if let Some(p) = (GetWindowLongPtrW(h, GWLP_USERDATA) as *const Pixels).as_ref() {
                    let (w, h) = (p.w as i32, p.h as i32);
                    let info = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                        ..Default::default()
                    };
                    StretchDIBits(dc, 0, 0, w, h, 0, 0, w, h, Some(p.bgra.as_ptr() as _), &info, DIB_RGB_COLORS, SRCCOPY);
                }
                let _ = EndPaint(h, &ps);
                LRESULT(0)
            }
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_KILLFOCUS | WM_CLOSE => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

/// Lay it over the screen until the user has seen enough.
pub fn show(at: (i32, i32), p: Pixels) {
    thread("translation", move || unsafe {
        let class = w!("SmoothTranslation");
        let module = GetModuleHandleW(None).unwrap_or_default();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: class, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
        let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        let Ok(h) = CreateWindowExW(style, class, w!("Smooth"), WS_POPUP, at.0, at.1, p.w as i32, p.h as i32, None, None, Some(module.into()), None) else { return };
        SetWindowLongPtrW(h, GWLP_USERDATA, &p as *const Pixels as isize);
        let shade = |a: f32| {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), (a * 255.0) as u8, LWA_ALPHA);
            let _ = DwmFlush();
        };
        shade(0.0);
        let _ = ShowWindow(h, SW_SHOW);
        foreground(h);
        let _ = UpdateWindow(h);
        let since = std::time::Instant::now();
        loop {
            let t = (since.elapsed().as_secs_f32() / 0.16).min(1.0);
            shade(1.0 - (1.0 - t).powi(3));
            if t >= 1.0 {
                break;
            }
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        let _ = DestroyWindow(h);
    });
}

#[cfg(test)]
mod tests {
    /// Reads and translates the picture in `SMOOTH_PICTURE`, and writes the result beside it.
    #[test]
    #[ignore]
    fn live_translation() {
        unsafe { windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_SINGLETHREADED).unwrap() };
        let path = std::env::var("SMOOTH_PICTURE").unwrap();
        let picture = smooth_platform::image::load(&path, 0).unwrap();
        let t = std::time::Instant::now();
        let d = super::translated(picture, (0, 0), "ru").unwrap();
        println!("{} blocks in {:?}", d.blocks.len(), t.elapsed());
        let _q = unsafe {
            use windows::Win32::System::WinRT::*;
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = super::Gfx::new().unwrap();
        let t = std::time::Instant::now();
        let p = super::paint(&gfx, &d).unwrap();
        println!("painted in {:?}", t.elapsed());
        smooth_platform::image::save_png(std::path::Path::new(&path).with_extension("out.png").as_path(), &p).unwrap();
    }
}
