//! Filming a part of the screen: MP4 with what Windows has for it, or a GIF. Without sound.
use crate::image::{wic, Pixels};
use std::path::Path;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::{InitPropVariantFromBuffer, PROPVARIANT};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Looks at one part of the screen again and again.
pub struct Eye {
    dc: HDC,
    old: HGDIOBJ,
    bmp: HBITMAP,
    bits: *mut u8,
    at: (i32, i32),
    pub w: i32,
    pub h: i32,
}
impl Eye {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Result<Eye> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        unsafe {
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            Ok(Eye { dc, old: SelectObject(dc, bmp.into()), bmp, bits: bits.cast(), at: (x, y), w, h })
        }
    }
    /// What is there now, with the pointer; BGR and a byte of nothing.
    pub fn look(&mut self) -> &[u8] {
        unsafe {
            let from = GetDC(None);
            let _ = BitBlt(self.dc, 0, 0, self.w, self.h, Some(from), self.at.0, self.at.1, SRCCOPY);
            ReleaseDC(None, from);
            let mut c = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
            if GetCursorInfo(&mut c).is_ok() && c.flags == CURSOR_SHOWING {
                let mut i = ICONINFO::default();
                if GetIconInfo(c.hCursor.into(), &mut i).is_ok() {
                    let (x, y) = (c.ptScreenPos.x - self.at.0 - i.xHotspot as i32, c.ptScreenPos.y - self.at.1 - i.yHotspot as i32);
                    let _ = DrawIconEx(self.dc, x, y, c.hCursor.into(), 0, 0, 0, None, DI_NORMAL);
                    let _ = (DeleteObject(i.hbmColor.into()), DeleteObject(i.hbmMask.into()));
                }
            }
            let _ = GdiFlush();
            // SAFETY: the bitmap has this many bytes and lives as long as `self`.
            std::slice::from_raw_parts(self.bits, (self.w * self.h * 4) as usize)
        }
    }
}
impl Drop for Eye {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = (DeleteObject(self.bmp.into()), DeleteDC(self.dc));
        }
    }
}

/// A film that is being written. Pictures that look like the one before cost nothing.
pub trait Film {
    /// What is to be seen from this moment on.
    fn add(&mut self, bgr: &[u8], at: Duration) -> Result<()>;
    fn end(self: Box<Self>, at: Duration) -> Result<()>;
}

pub struct Mp4 {
    writer: IMFSinkWriter,
    stream: u32,
    last: Vec<u8>,
    told: Option<Duration>,
}
fn ticks(d: Duration) -> i64 {
    d.as_nanos() as i64 / 100
}
impl Mp4 {
    /// `w` and `h` have to be even.
    pub fn new(path: &Path, w: i32, h: i32, fps: u32) -> Result<Mp4> {
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE)? };
        // The graphics card does it with less work, but not every one takes every size.
        Mp4::with(path, w, h, fps, w.min(h) >= 256).or_else(|_| Mp4::with(path, w, h, fps, false)).inspect_err(|_| drop(unsafe { MFShutdown() }))
    }
    fn with(path: &Path, w: i32, h: i32, fps: u32, card: bool) -> Result<Mp4> {
        unsafe {
            let mut how = None;
            MFCreateAttributes(&mut how, 1)?;
            let how = how.ok_or(Error::from(E_FAIL))?;
            how.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, card as u32)?;
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &how)?;
            let video = |kind: &GUID| -> Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, kind)?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, (w as u64) << 32 | h as u64)?;
                t.SetUINT64(&MF_MT_FRAME_RATE, (fps as u64) << 32 | 1)?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
                Ok(t)
            };
            let out = video(&MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, (w as u32 * h as u32 / 10 * fps).clamp(1_000_000, 12_000_000))?;
            let stream = writer.AddStream(&out)?;
            let from = video(&MFVideoFormat_RGB32)?;
            from.SetUINT32(&MF_MT_DEFAULT_STRIDE, w as u32 * 4)?;
            writer.SetInputMediaType(stream, &from, None)?;
            writer.BeginWriting()?;
            Ok(Mp4 { writer, stream, last: vec![], told: None })
        }
    }
    fn write(&mut self, at: Duration, long: Duration) -> Result<()> {
        unsafe {
            let b = MFCreateMemoryBuffer(self.last.len() as u32)?;
            let mut to = std::ptr::null_mut();
            b.Lock(&mut to, None, None)?;
            std::ptr::copy_nonoverlapping(self.last.as_ptr(), to, self.last.len());
            b.Unlock()?;
            b.SetCurrentLength(self.last.len() as u32)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&b)?;
            s.SetSampleTime(ticks(at))?;
            s.SetSampleDuration(ticks(long))?;
            self.writer.WriteSample(self.stream, &s)
        }
    }
}
impl Film for Mp4 {
    fn add(&mut self, bgr: &[u8], at: Duration) -> Result<()> {
        // Some players stumble over long gaps.
        let since = self.told.map(|t| at.saturating_sub(t));
        if since.is_some_and(|s| s < Duration::from_millis(500)) && self.last == bgr {
            return Ok(());
        }
        self.last.clear();
        self.last.extend_from_slice(bgr);
        self.told = Some(at);
        self.write(at, Duration::from_millis(40))
    }
    fn end(mut self: Box<Self>, at: Duration) -> Result<()> {
        if self.told.is_some_and(|t| at > t + Duration::from_millis(40)) {
            self.write(at, Duration::from_millis(40))?;
        }
        unsafe { self.writer.Finalize() }
    }
}
impl Drop for Mp4 {
    fn drop(&mut self) {
        let _ = unsafe { MFShutdown() };
    }
}

pub struct Gif {
    f: IWICImagingFactory,
    e: IWICBitmapEncoder,
    size: (u32, u32),
    /// How large it becomes: what is too large nobody can send.
    to: (u32, u32),
    /// The picture whose turn has not ended yet, which part of it is new, and since when it is seen.
    last: Option<(Pixels, [u32; 4], Duration)>,
}
/// The longer side of a GIF.
const GIF: u32 = 960;

/// The part in which two pictures of one size differ: x, y, width, height.
fn differs(a: &Pixels, b: &Pixels) -> Option<[u32; 4]> {
    let row = |p: &Pixels, y: u32| (y * p.w * 4) as usize..((y + 1) * p.w * 4) as usize;
    let other = |y: &u32| a.bgra[row(a, *y)] != b.bgra[row(b, *y)];
    let (top, bottom) = ((0..a.h).find(other)?, (0..a.h).rev().find(other)?);
    let (mut left, mut right) = (a.w, 0);
    for y in top..=bottom {
        let (p, q) = (a.bgra[row(a, y)].as_chunks::<4>().0, b.bgra[row(b, y)].as_chunks::<4>().0);
        if let Some(x) = p.iter().zip(q).position(|(p, q)| p != q) {
            left = left.min(x as u32);
            right = right.max(p.iter().zip(q).rposition(|(p, q)| p != q).unwrap_or(x) as u32);
        }
    }
    Some([left, top, right - left + 1, bottom - top + 1])
}
impl Gif {
    pub fn new(path: &Path, w: i32, h: i32) -> Result<Gif> {
        unsafe {
            let f = wic()?;
            let s = f.CreateStream()?;
            s.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
            let e = f.CreateEncoder(&GUID_ContainerFormatGif, std::ptr::null())?;
            e.Initialize(&s, WICBitmapEncoderNoCache)?;
            // Over and over again.
            let m = e.GetMetadataQueryWriter()?;
            let bytes = |b: &[u8]| InitPropVariantFromBuffer(b.as_ptr().cast(), b.len() as u32);
            m.SetMetadataByName(w!("/appext/application"), &bytes(b"NETSCAPE2.0")?)?;
            m.SetMetadataByName(w!("/appext/data"), &bytes(&[3, 1, 0, 0, 0])?)?;
            let size = (w as u32, h as u32);
            let k = (GIF as f32 / size.0.max(size.1) as f32).min(1.0);
            let to = |v: u32| ((v as f32 * k) as u32).max(1);
            Ok(Gif { f, e, size, to: (to(size.0), to(size.1)), last: None })
        }
    }
    /// The last picture has been seen until now.
    fn write(&mut self, until: Duration) -> Result<()> {
        let Some((p, [x, y, w, h], since)) = &self.last else { return Ok(()) };
        let (x, y, w, h) = (*x, *y, *w, *h);
        unsafe {
            let from = &p.bgra[((y * p.w + x) * 4) as usize..];
            let bmp = self.f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGR, p.w * 4, &from[..(((h - 1) * p.w + w) * 4) as usize])?;
            let palette = self.f.CreatePalette()?;
            palette.InitializeFromBitmap(&bmp, 256, false)?;
            let c = self.f.CreateFormatConverter()?;
            c.Initialize(&bmp, &GUID_WICPixelFormat8bppIndexed, WICBitmapDitherTypeNone, &palette, 0.0, WICBitmapPaletteTypeCustom)?;
            let mut fr = None;
            self.e.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
            let fr = fr.ok_or(Error::from(E_FAIL))?;
            fr.Initialize(None)?;
            fr.SetSize(w, h)?;
            let mut fmt = GUID_WICPixelFormat8bppIndexed;
            fr.SetPixelFormat(&mut fmt)?;
            fr.SetPalette(&palette)?;
            let m = fr.GetMetadataQueryWriter()?;
            // In hundredths of a second; what is below 2 most programs show much slower.
            let delay = ((until.as_millis() / 10) as u32).saturating_sub((since.as_millis() / 10) as u32).clamp(2, u16::MAX as u32) as u16;
            for (name, v) in [(w!("/grctlext/Delay"), delay), (w!("/imgdesc/Left"), x as u16), (w!("/imgdesc/Top"), y as u16)] {
                m.SetMetadataByName(name, &PROPVARIANT::from(v))?;
            }
            // The next one is painted over it.
            m.SetMetadataByName(w!("/grctlext/Disposal"), &PROPVARIANT::from(1u8))?;
            fr.WriteSource(&c, std::ptr::null())?;
            fr.Commit()
        }
    }
}
impl Film for Gif {
    fn add(&mut self, bgr: &[u8], at: Duration) -> Result<()> {
        let mut p = Pixels { w: self.size.0, h: self.size.1, bgra: bgr.to_vec() };
        if self.to != self.size {
            p = p.shrink(self.to.0, self.to.1);
        }
        let part = match &self.last {
            Some((old, ..)) => match differs(old, &p) {
                Some(part) => part,
                None => return Ok(()),
            },
            None => [0, 0, p.w, p.h],
        };
        self.write(at)?;
        self.last = Some((p, part, at));
        Ok(())
    }
    fn end(mut self: Box<Self>, at: Duration) -> Result<()> {
        self.write(at)?;
        unsafe { self.e.Commit() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn com() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    }
    /// A white square on its way across a blue picture.
    fn picture(w: i32, h: i32, n: i32) -> Vec<u8> {
        (0..w * h).flat_map(|i| if (i % w - 10 - n * 8).abs() < 8 && (i / w - 30).abs() < 8 { [255, 255, 255, 0] } else { [200, 80, 20, 0] }).collect()
    }
    fn film(mut f: Box<dyn Film>, w: i32, h: i32) {
        for n in 0..20 {
            // Every picture twice.
            f.add(&picture(w, h, n / 2), Duration::from_millis(n as u64 * 50)).unwrap();
        }
        f.end(Duration::from_secs(1)).unwrap();
    }
    #[test]
    fn a_gif_moves_and_keeps_its_size() {
        com();
        let path = std::env::temp_dir().join(format!("smooth-film-{}.gif", std::process::id()));
        film(Box::new(Gif::new(&path, 160, 90).unwrap()), 160, 90);
        let b = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(b.starts_with(b"GIF89a") && b.windows(11).any(|w| w == b"NETSCAPE2.0"));
        assert_eq!((b[6], b[8]), (160, 90));
        // The control block of each picture: its time is 100 ms, as two were the same.
        let blocks: Vec<_> = b.windows(8).filter(|w| w[..3] == [0x21, 0xf9, 4] && w[7] == 0).map(|w| (w[3] >> 2 & 7, w[4])).collect();
        assert_eq!(blocks, [(1, 10); 10]);
        assert!(b.len() < 30_000, "{} bytes: only what is new is written", b.len());
    }
    #[test]
    fn a_film_can_be_read_again() {
        com();
        let path = std::env::temp_dir().join(format!("smooth-film-{}.mp4", std::process::id()));
        film(Box::new(Mp4::new(&path, 320, 240, 25).unwrap()), 320, 240);
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE).unwrap();
            let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None).unwrap();
            let long = r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION).unwrap();
            let long = u64::try_from(&long).unwrap() / 10_000;
            assert!((900..=1200).contains(&long), "{long} ms");
        }
        let _ = std::fs::remove_file(&path);
    }
    #[test]
    fn only_what_is_new() {
        let p = |n| Pixels { w: 100, h: 60, bgra: picture(100, 60, n) };
        assert_eq!(differs(&p(1), &p(1)), None);
        assert_eq!(differs(&p(1), &p(2)), Some([11, 23, 23, 15]));
    }
    #[test]
    fn the_eye_sees_the_screen() {
        let mut e = Eye::new(0, 0, 64, 32).unwrap();
        assert_eq!(e.look().len(), 64 * 32 * 4);
    }
}
