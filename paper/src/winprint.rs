//! Printing on Windows without another program: every page is drawn as a bitmap with the
//! renderer of the screen and the PNG pages (`raster`), and sent to a printer device context with
//! `StartDoc`, `StartPage`, `StretchDIBits`, `EndPage` and `EndDoc`.
//!
//! The PDF is not read back. `pdfw::write_pages_fonts` is the one place every PDF of the app is
//! written, and it hands the pages it was given to a sink (`pdfw::set_page_sink`). The sink
//! below draws them on the printer, so a calc sheet, a writer document, the ops `print` verb and
//! Python `print_out` all print the pages they would have saved as a PDF.
//!
//! The first half of this file is plain arithmetic (sizes, page order, bands, paper codes) and is
//! tested on every platform. The Win32 calls are in `imp` and compile only on Windows with
//! the `raster` feature.

/// The finest resolution a page is drawn at. A printer of 1200 dpi is fed a 600 dpi bitmap that
/// `StretchDIBits` scales up; an A4 page is then 35 million pixels.
pub const MAX_DRAW_DPI: f32 = 600.0;

/// The most pixels along one side of a drawn page (the drawing keeps its sizes in 16 bits).
const MAX_SIDE_PX: f32 = 60000.0;

/// Rows of a page sent to the driver at once
pub const BAND_ROWS: u32 = 256;

/// Where and how large a page is drawn
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// Pixels per millimetre of the bitmap
    pub scale: f32,
    /// Size of the bitmap in pixels (what `raster::render_faces` makes of the page)
    pub px_w: u32,
    pub px_h: u32,
    /// The rectangle on the device, in device pixels, from the top left of the printable area.
    /// The paper's corner lies at `-offset`, so the page lands where it was laid out
    pub dest_x: i32,
    pub dest_y: i32,
    pub dest_w: i32,
    pub dest_h: i32,
}

/// The sizes for a page of `w_mm` × `h_mm` on a device of `dpi` (x, y) dots per inch whose
/// printable area starts `offset` (x, y) device pixels inside the paper.
pub fn plan(w_mm: f32, h_mm: f32, dpi: (i32, i32), offset: (i32, i32)) -> Plan {
    let (w_mm, h_mm) = (w_mm.max(1.0), h_mm.max(1.0));
    let (dx, dy) = (dpi.0.max(1) as f32, dpi.1.max(1) as f32);
    let side_limit = MAX_SIDE_PX / (w_mm.max(h_mm) / 25.4);
    let draw = dx.max(dy).min(MAX_DRAW_DPI).min(side_limit);
    let scale = draw / 25.4;
    Plan {
        scale,
        px_w: ((w_mm * scale).round() as u32).max(1),
        px_h: ((h_mm * scale).round() as u32).max(1),
        dest_x: -offset.0,
        dest_y: -offset.1,
        dest_w: ((w_mm / 25.4 * dx).round() as i32).max(1),
        dest_h: ((h_mm / 25.4 * dy).round() as i32).max(1),
    }
}

/// Whether a page of this size is printed turned (the driver's landscape)
pub fn is_landscape(w_mm: f32, h_mm: f32) -> bool {
    w_mm > h_mm
}

/// The `DMPAPER_*` number of a paper of this size, in either direction, within 1.5 mm
pub fn paper_code(w_mm: f32, h_mm: f32) -> Option<i16> {
    const SIZES: [(f32, f32, i16); 8] = [
        (215.9, 279.4, 1),  // Letter
        (215.9, 355.6, 5),  // Legal
        (297.0, 420.0, 8),  // A3
        (210.0, 297.0, 9),  // A4
        (148.0, 210.0, 11), // A5
        (257.0, 364.0, 12), // B4 (JIS)
        (182.0, 257.0, 13), // B5 (JIS)
        (279.4, 431.8, 3),  // Tabloid
    ];
    let (a, b) = (w_mm.min(h_mm), w_mm.max(h_mm));
    SIZES.iter().find(|(w, h, _)| (a - w).abs() <= 1.5 && (b - h).abs() <= 1.5).map(|s| s.2)
}

/// The paper's length and width in tenths of a millimetre (portrait: the short side is the
/// width), for a driver that is asked for a paper by size
pub fn paper_tenths_mm(w_mm: f32, h_mm: f32) -> (i16, i16) {
    let (a, b) = (w_mm.min(h_mm), w_mm.max(h_mm));
    ((b * 10.0).round().clamp(1.0, 32767.0) as i16, (a * 10.0).round().clamp(1.0, 32767.0) as i16)
}

/// The order the pages go out in: the whole document `copies` times, one after the other
/// (collated), so a stack of copies is complete without sorting.
pub fn page_order(pages: usize, copies: u32) -> Vec<usize> {
    let copies = copies.clamp(1, 32767) as usize;
    (0..copies).flat_map(|_| 0..pages).collect()
}

/// The row ranges `(first row, number of rows)` a bitmap of `rows` rows is sent in
pub fn bands(rows: u32, band: u32) -> Vec<(u32, u32)> {
    let band = band.max(1);
    let mut v = Vec::new();
    let mut y = 0;
    while y < rows {
        let n = band.min(rows - y);
        v.push((y, n));
        y += n;
    }
    v
}

/// The device rows `(first, number)` a band of source rows covers when the `src_rows` of a
/// page are stretched over `dest_rows`. Neighbouring bands share their edge row, so no
/// gap or overlap is left by rounding.
pub fn dest_rows(first: u32, n: u32, src_rows: u32, dest_rows: i32) -> (i32, i32) {
    let at = |r: u32| (r as i64 * dest_rows as i64 / src_rows.max(1) as i64) as i32;
    let (a, b) = (at(first), at(first + n));
    (a, (b - a).max(1))
}

/// RGBA (what the drawing makes) to BGRX (what a device-independent bitmap of 32 bits is).
/// The paper is laid opaque, so the alpha is dropped.
pub fn rgba_to_bgrx(src: &[u8], dst: &mut Vec<u8>) {
    dst.clear();
    dst.reserve(src.len());
    for px in src.as_chunks::<4>().0 {
        dst.extend_from_slice(&[px[2], px[1], px[0], 0]);
    }
}

#[cfg(all(windows, feature = "raster"))]
pub use imp::{default_printer, printers, print_with};

#[cfg(not(all(windows, feature = "raster")))]
pub fn printers() -> crate::spool::Printers {
    crate::spool::Printers::default()
}

#[cfg(not(all(windows, feature = "raster")))]
pub fn print_with(
    _dir: &std::path::Path,
    _make: impl FnOnce(&std::path::Path) -> Result<(), String>,
    _printer: Option<&str>,
    _copies: u32,
    _title: Option<&str>,
) -> Result<String, String> {
    Err("printing to a printer is not available on this system; save the PDF instead".into())
}

#[cfg(all(windows, feature = "raster"))]
mod imp {
    use super::*;
    use crate::raster::{render_faces, Faces};
    use crate::pdfw::{set_page_sink, PageRun};
    use crate::spool::Printers;
    use std::cell::RefCell;
    use std::path::Path;
    use std::ptr::{null, null_mut};
    use std::rc::Rc;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::Graphics::Printing::*;
    use windows_sys::Win32::Storage::Xps::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// A zero-terminated UTF-16 string at `p`
    unsafe fn from_wide(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }

    /// The name of the default printer, when there is one
    pub fn default_printer() -> Option<String> {
        let mut n = 0u32;
        // The first call only asks for the length (it fails with the buffer too small)
        unsafe { GetDefaultPrinterW(null_mut(), &mut n) };
        if n == 0 {
            return None;
        }
        let mut buf = vec![0u16; n as usize];
        let ok = unsafe { GetDefaultPrinterW(buf.as_mut_ptr(), &mut n) };
        (ok != 0).then(|| unsafe { from_wide(buf.as_ptr()) }).filter(|s| !s.is_empty())
    }

    /// The printers of the machine (local ones and the connections to shared ones) and the
    /// default one
    pub fn printers() -> Printers {
        let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
        let (mut need, mut count) = (0u32, 0u32);
        unsafe { EnumPrintersW(flags, null(), 4, null_mut(), 0, &mut need, &mut count) };
        let mut list = Vec::new();
        if need > 0 {
            // u64 units keep the structures aligned
            let mut buf = vec![0u64; (need as usize).div_ceil(8)];
            let ok = unsafe { EnumPrintersW(flags, null(), 4, buf.as_mut_ptr() as *mut u8, need, &mut need, &mut count) };
            if ok != 0 {
                let infos = buf.as_ptr() as *const PRINTER_INFO_4W;
                for i in 0..count as usize {
                    let name = unsafe { from_wide((*infos.add(i)).pPrinterName) };
                    if !name.is_empty() && !list.contains(&name) {
                        list.push(name);
                    }
                }
            }
        }
        let default = default_printer().filter(|d| list.contains(d));
        Printers { list, default }
    }

    /// One print job: a device context of the printer, opened with the first page's paper
    struct Job {
        dc: HDC,
        devmode: Vec<u64>,
        /// Orientation and paper of the page that is set now
        paper: (bool, Option<i16>, (i16, i16)),
        started: bool,
        pages: usize,
    }

    impl Job {
        /// Opens the printer's device context with the paper of the first page
        fn open(printer: &str, w_mm: f32, h_mm: f32) -> Result<Job, String> {
            let name = wide(printer);
            let mut h = PRINTER_HANDLE { Value: null_mut() };
            if unsafe { OpenPrinterW(name.as_ptr(), &mut h, null()) } == 0 {
                return Err(format!("the printer cannot be opened: {printer}"));
            }
            let size = unsafe { DocumentPropertiesW(null_mut(), h, name.as_ptr(), null_mut(), null(), 0) };
            let mut devmode = vec![0u64; (size.max(0) as usize).div_ceil(8) + 1];
            let got = size > 0
                && unsafe {
                    DocumentPropertiesW(null_mut(), h, name.as_ptr(), devmode.as_mut_ptr() as *mut DEVMODEW, null(), DM_OUT_BUFFER)
                } > 0;
            unsafe { ClosePrinter(h) };
            if !got {
                return Err(format!("the settings of the printer cannot be read: {printer}"));
            }
            let mut job = Job { dc: null_mut(), devmode, paper: (false, None, (0, 0)), started: false, pages: 0 };
            job.set_paper(w_mm, h_mm);
            let driver = wide("WINSPOOL");
            job.dc = unsafe { CreateDCW(driver.as_ptr(), name.as_ptr(), null(), job.dm()) };
            if job.dc.is_null() {
                return Err(format!("the printer cannot be used: {printer}"));
            }
            Ok(job)
        }

        fn dm(&mut self) -> *mut DEVMODEW {
            self.devmode.as_mut_ptr() as *mut DEVMODEW
        }

        /// Puts the orientation and paper of a page into the settings; whether they changed
        fn set_paper(&mut self, w_mm: f32, h_mm: f32) -> bool {
            let want = (is_landscape(w_mm, h_mm), paper_code(w_mm, h_mm), paper_tenths_mm(w_mm, h_mm));
            if want == self.paper {
                return false;
            }
            self.paper = want;
            let dm = unsafe { &mut *self.dm() };
            let (land, code, (len, wid)) = want;
            let a = unsafe { &mut dm.Anonymous1.Anonymous1 };
            a.dmOrientation = (if land { DMORIENT_LANDSCAPE } else { DMORIENT_PORTRAIT }) as i16;
            dm.dmFields |= DM_ORIENTATION;
            match code {
                Some(c) => {
                    a.dmPaperSize = c;
                    dm.dmFields = (dm.dmFields | DM_PAPERSIZE) & !(DM_PAPERLENGTH | DM_PAPERWIDTH);
                }
                None => {
                    a.dmPaperSize = 0; // DMPAPER_USER: the size follows
                    a.dmPaperLength = len;
                    a.dmPaperWidth = wid;
                    dm.dmFields |= DM_PAPERSIZE | DM_PAPERLENGTH | DM_PAPERWIDTH;
                }
            }
            true
        }

        fn start(&mut self, title: &str) -> Result<(), String> {
            let name = wide(title);
            let di = DOCINFOW { cbSize: std::mem::size_of::<DOCINFOW>() as i32, lpszDocName: name.as_ptr(), ..Default::default() };
            if unsafe { StartDocW(self.dc, &di) } <= 0 {
                return Err("the print job cannot be started".into());
            }
            self.started = true;
            Ok(())
        }

        /// Draws one page of `w_mm` × `h_mm` and sends it
        fn page(&mut self, leaf: &crate::pdfw::Leaf, w_mm: f32, h_mm: f32, faces: &Faces) -> Result<(), String> {
            if self.set_paper(w_mm, h_mm) && self.pages > 0 {
                // The paper changes between pages (sections): the driver is told outside a page
                if unsafe { ResetDCW(self.dc, self.dm()) }.is_null() {
                    return Err("the printer does not take the paper of the next page".into());
                }
            }
            let dpi = unsafe { (GetDeviceCaps(self.dc, LOGPIXELSX as i32), GetDeviceCaps(self.dc, LOGPIXELSY as i32)) };
            let off = unsafe { (GetDeviceCaps(self.dc, PHYSICALOFFSETX as i32), GetDeviceCaps(self.dc, PHYSICALOFFSETY as i32)) };
            let plan = plan(w_mm, h_mm, dpi, off);
            // The drawing is made before the page is opened, so a failure there costs no paper
            let img = render_faces(leaf, w_mm, h_mm, plan.scale, faces);
            if unsafe { StartPage(self.dc) } <= 0 {
                return Err("a page cannot be started".into());
            }
            unsafe { SetStretchBltMode(self.dc, HALFTONE) };
            let mut bgrx: Vec<u8> = Vec::new();
            let row_bytes = img.w as usize * 4;
            for (y0, n) in bands(img.h, BAND_ROWS) {
                let lo = y0 as usize * row_bytes;
                rgba_to_bgrx(&img.rgba[lo..lo + n as usize * row_bytes], &mut bgrx);
                let mut bi = BITMAPINFO::default();
                bi.bmiHeader = BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: img.w as i32,
                    biHeight: -(n as i32), // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                };
                let (dy, dh) = dest_rows(y0, n, img.h, plan.dest_h);
                let r = unsafe {
                    StretchDIBits(
                        self.dc,
                        plan.dest_x,
                        plan.dest_y + dy,
                        plan.dest_w,
                        dh,
                        0,
                        0,
                        img.w as i32,
                        n as i32,
                        bgrx.as_ptr() as *const _,
                        &bi,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    )
                };
                if r == 0 || r == -1 {
                    unsafe { EndPage(self.dc) };
                    return Err("the page cannot be drawn on the printer".into());
                }
            }
            if unsafe { EndPage(self.dc) } <= 0 {
                return Err("a page cannot be finished".into());
            }
            self.pages += 1;
            Ok(())
        }

        fn end(mut self) -> usize {
            if self.started {
                unsafe { EndDoc(self.dc) };
                self.started = false;
            }
            self.pages
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            if self.started {
                unsafe { AbortDoc(self.dc) };
            }
            if !self.dc.is_null() {
                unsafe { DeleteDC(self.dc) };
            }
        }
    }

    struct State {
        printer: String,
        title: String,
        copies: u32,
        job: Option<Job>,
        error: Option<String>,
    }

    fn run_pages(st: &mut State, run: &PageRun) -> Result<(), String> {
        let faces = Faces::new(run.fonts);
        let size_of = |i: usize| run.pages[i].size_mm.unwrap_or((run.w_mm, run.h_mm));
        for i in page_order(run.pages.len(), st.copies) {
            let (w, h) = size_of(i);
            if st.job.is_none() {
                let mut job = Job::open(&st.printer, w, h)?;
                job.start(&st.title)?;
                st.job = Some(job);
            }
            st.job.as_mut().unwrap().page(&run.pages[i], w, h, &faces)?;
        }
        Ok(())
    }

    /// Runs `make` (which writes a PDF the way every caller does) and prints the pages it
    /// writes on `printer` (`None`: the default one). The PDF itself is written into `dir` and
    /// removed again; it is not what is printed.
    pub fn print_with(
        dir: &Path,
        make: impl FnOnce(&Path) -> Result<(), String>,
        printer: Option<&str>,
        copies: u32,
        title: Option<&str>,
    ) -> Result<String, String> {
        let printer = match printer {
            Some(p) if !p.is_empty() => p.to_string(),
            _ => default_printer().ok_or("there is no default printer")?,
        };
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let file = dir.join(format!("aiseed-office-print-{}.pdf", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let st = Rc::new(RefCell::new(State {
            printer: printer.clone(),
            title: title.unwrap_or("aiseed office").to_string(),
            copies: copies.clamp(1, 32767),
            job: None,
            error: None,
        }));
        let made = {
            let st2 = st.clone();
            let _armed = set_page_sink(move |run| {
                let mut s = st2.borrow_mut();
                if s.error.is_none() {
                    if let Err(e) = run_pages(&mut s, run) {
                        s.error = Some(e);
                        s.job = None; // drops the job: AbortDoc
                    }
                }
            });
            make(&file)
        };
        let _ = std::fs::remove_file(&file);
        let mut s = st.borrow_mut();
        if let Some(e) = s.error.take() {
            return Err(e);
        }
        let Some(job) = s.job.take() else {
            return Err(made.err().unwrap_or_else(|| "there was nothing to print".to_string()));
        };
        if let Err(e) = made {
            drop(job); // AbortDoc: the job is not sent
            return Err(e);
        }
        let n = job.end();
        Ok(format!("{n} page(s)"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a4_at_600_dpi_is_drawn_whole() {
        let p = plan(210.0, 297.0, (600, 600), (0, 0));
        assert_eq!((p.px_w, p.px_h), (4961, 7016));
        assert_eq!((p.dest_w, p.dest_h), (4961, 7016));
        assert_eq!((p.dest_x, p.dest_y), (0, 0));
    }

    #[test]
    fn a_finer_printer_is_fed_a_600_dpi_bitmap_stretched_to_its_dots() {
        let p = plan(210.0, 297.0, (1200, 1200), (0, 0));
        assert_eq!((p.px_w, p.px_h), (4961, 7016));
        assert_eq!((p.dest_w, p.dest_h), (9921, 14031));
    }

    #[test]
    fn a_coarse_printer_gets_its_own_resolution() {
        let p = plan(210.0, 297.0, (300, 300), (0, 0));
        assert_eq!((p.px_w, p.px_h), (2480, 3508));
    }

    #[test]
    fn the_paper_corner_lies_outside_the_printable_area() {
        let p = plan(210.0, 297.0, (600, 600), (118, 59));
        assert_eq!((p.dest_x, p.dest_y), (-118, -59));
    }

    #[test]
    fn unequal_resolutions_stretch_each_axis() {
        let p = plan(100.0, 100.0, (600, 300), (0, 0));
        assert_eq!(p.px_w, p.px_h);
        assert_eq!((p.dest_w, p.dest_h), (2362, 1181));
    }

    #[test]
    fn a_huge_sheet_stays_inside_the_drawing_limit() {
        let p = plan(1189.0, 1682.0, (1200, 1200), (0, 0)); // A0
        assert!(p.px_w <= 60000 && p.px_h <= 60000, "{p:?}");
    }

    #[test]
    fn landscape_and_paper_codes() {
        assert!(is_landscape(297.0, 210.0));
        assert!(!is_landscape(210.0, 297.0));
        assert_eq!(paper_code(210.0, 297.0), Some(9));
        assert_eq!(paper_code(297.0, 210.0), Some(9));
        assert_eq!(paper_code(297.0, 420.0), Some(8));
        assert_eq!(paper_code(215.9, 279.4), Some(1));
        assert_eq!(paper_code(100.0, 150.0), None);
        assert_eq!(paper_tenths_mm(150.0, 100.0), (1500, 1000));
    }

    #[test]
    fn copies_are_whole_documents_one_after_the_other() {
        assert_eq!(page_order(3, 1), vec![0, 1, 2]);
        assert_eq!(page_order(2, 3), vec![0, 1, 0, 1, 0, 1]);
        assert_eq!(page_order(2, 0), vec![0, 1]);
        assert!(page_order(0, 5).is_empty());
    }

    #[test]
    fn bands_cover_every_row_once() {
        assert_eq!(bands(10, 4), vec![(0, 4), (4, 4), (8, 2)]);
        assert!(bands(0, 4).is_empty());
        let rows = 7016;
        let b = bands(rows, BAND_ROWS);
        assert_eq!(b.iter().map(|x| x.1).sum::<u32>(), rows);
        // The device rows join without a gap
        let mut next = 0;
        for (y, n) in b {
            let (d, h) = dest_rows(y, n, rows, 14031);
            assert_eq!(d, next);
            next = d + h;
        }
        assert_eq!(next, 14031);
    }

    #[test]
    fn the_page_sink_sees_the_pages_a_pdf_is_written_from() {
        use crate::pdfw::{set_page_sink, write_pages, Leaf};
        use std::cell::RefCell;
        use std::rc::Rc;
        let f = typeset::font::default_family("ja").expect("no face");
        let font = typeset::font::load(f).expect("face unreadable");
        let seen = Rc::new(RefCell::new(Vec::new()));
        let s2 = seen.clone();
        let guard = set_page_sink(move |run| s2.borrow_mut().push((run.pages.len(), run.w_mm, run.h_mm)));
        let mut out = Vec::new();
        write_pages(&[Leaf::default(), Leaf { size_mm: Some((297.0, 210.0)), ..Default::default() }], 210.0, 297.0, &font, &mut out).unwrap();
        assert!(out.starts_with(b"%PDF"), "the PDF is still written");
        drop(guard);
        write_pages(&[Leaf::default()], 210.0, 297.0, &font, &mut out).unwrap();
        assert_eq!(*seen.borrow(), vec![(2, 210.0, 297.0)], "a disarmed sink sees nothing");
    }

    #[test]
    fn rgba_becomes_bgrx() {
        let mut out = Vec::new();
        rgba_to_bgrx(&[1, 2, 3, 255, 10, 20, 30, 255], &mut out);
        assert_eq!(out, vec![3, 2, 1, 0, 30, 20, 10, 0]);
    }
}
