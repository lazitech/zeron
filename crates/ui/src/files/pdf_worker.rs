//! Private stdin/stdout protocol for the disposable PDF renderer.
//! All integers are little-endian u32. The first frame contains the PDF.
//! Success replies contain a byte count followed by width/height pairs (f32)
//! or a BGRA frame (preceded by the echoed request). Zero denotes an error code.
use hayro::{
    hayro_syntax::{LoadPdfError, Pdf},
    vello_cpu::{color::palette::css::WHITE, peniko::ImageAlphaType},
};
use std::{
    io::{self, Read, Write},
    panic::{AssertUnwindSafe, catch_unwind},
};

// Match the desktop binary's allocator when a macOS test re-execs itself.
#[cfg(all(test, target_os = "macos"))]
#[global_allocator]
static TEST_ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

const MEMORY_LIMIT: usize = 1024 * 1024 * 1024;
pub(super) const MAX_PAGES: usize = 100_000;
pub(super) const MAX_SIDE: u32 = 4096;
// One BGRA frame in RAM and one copy in the window's atlas.
pub(super) const MAX_PIXELS: usize = 64 * 1024 * 1024 / 8;
pub(super) const COMPLEX: &str = "This PDF is too large or complex to preview.";
pub(super) const INVALID: &str = "This PDF is damaged or unsupported.";
pub(super) const ENCRYPTED: &str = "Encrypted or password-protected PDFs cannot be previewed.";
pub(super) const MAGIC: &[u8] = b"ZERON-PDF-1\n";

#[cfg(target_os = "linux")]
fn limit_memory() -> io::Result<()> {
    // An aborted decoder must not write the document to a core file.
    let no_core = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: both limits affect only this child.
    unsafe {
        libc::setrlimit(libc::RLIMIT_CORE, &no_core);
    }
    let limit = libc::rlimit {
        rlim_cur: MEMORY_LIMIT as libc::rlim_t,
        rlim_max: MEMORY_LIMIT as libc::rlim_t,
    };
    // SAFETY: the pointer is valid for the call, which affects only this process.
    if unsafe { libc::setrlimit(libc::RLIMIT_AS, &limit) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn limit_memory() -> io::Result<()> {
    // The macOS app links mimalloc v2 as its global allocator. These mi_option_t
    // values are from its mimalloc.h. Disable both automatic arena growth and
    // direct OS fallback, which are independent paths in _mi_arena_alloc_aligned.
    const DISALLOW_OS_ALLOC: i32 = 17;
    const ARENA_RESERVE: i32 = 23;
    unsafe extern "C" {
        fn mi_option_set(option: i32, value: libc::c_long);
        fn mi_reserve_os_memory(size: usize, commit: bool, allow_large: bool) -> i32;
    }
    // SAFETY: scalar-only mimalloc v2 calls, before receiving any untrusted data.
    unsafe {
        mi_option_set(ARENA_RESERVE, 0);
        if mi_reserve_os_memory(MEMORY_LIMIT, false, false) != 0 {
            return Err(io::Error::other("Cannot reserve PDF worker arena"));
        }
        mi_option_set(DISALLOW_OS_ALLOC, 1);
    }
    Ok(())
}

#[cfg(windows)]
fn limit_memory() -> io::Result<()> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::{JobObjects::*, Threading::GetCurrentProcess},
    };
    // SAFETY: a private unnamed job, a correctly sized limits structure and the
    // current process pseudo-handle. An assigned job lives until its last process exits.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        limits.ProcessMemoryLimit = MEMORY_LIMIT;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) != 0
            && AssignProcessToJobObject(job, GetCurrentProcess()) != 0;
        let result = if ok {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        };
        CloseHandle(job);
        result
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn limit_memory() -> io::Result<()> {
    Err(io::Error::other("PDF worker memory limits unavailable"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Raster {
    pub index: usize,
    pub width: u32,
    pub height: u32,
}

impl Raster {
    pub fn byte_len(self) -> Option<usize> {
        if self.index >= MAX_PAGES
            || !(1..=MAX_SIDE).contains(&self.width)
            || !(1..=MAX_SIDE).contains(&self.height)
        {
            return None;
        }
        let pixels = self.width as usize * self.height as usize;
        (pixels <= MAX_PIXELS).then_some(pixels * 4)
    }

    pub fn write(self, out: &mut impl Write) -> io::Result<()> {
        for field in [self.index as u32, self.width, self.height] {
            out.write_all(&field.to_le_bytes())?;
        }
        Ok(())
    }

    pub fn read(input: &mut impl Read) -> io::Result<Self> {
        Ok(Self {
            index: read_u32(input)? as usize,
            width: read_u32(input)?,
            height: read_u32(input)?,
        })
    }
}

pub(super) fn read_u32(input: &mut impl Read) -> io::Result<u32> {
    let mut field = [0; 4];
    input.read_exact(&mut field)?;
    Ok(u32::from_le_bytes(field))
}

#[derive(Clone, Copy)]
enum Failure {
    Invalid = 1,
    Encrypted = 2,
    Complex = 3,
}

pub(super) fn error_message(code: u32) -> &'static str {
    match code {
        n if n == Failure::Encrypted as u32 => ENCRYPTED,
        n if n == Failure::Invalid as u32 => INVALID,
        _ => COMPLEX,
    }
}

fn parse(bytes: Vec<u8>) -> Result<(Pdf, Vec<u8>), Failure> {
    let pdf = Pdf::new(bytes).map_err(|e| match e {
        LoadPdfError::Decryption(_) => Failure::Encrypted,
        LoadPdfError::Invalid => Failure::Invalid,
    })?;
    if pdf.pages().is_empty() {
        return Err(Failure::Invalid);
    }
    if pdf.pages().len() > MAX_PAGES {
        return Err(Failure::Complex);
    }
    let mut sizes = Vec::with_capacity(pdf.pages().len() * 8);
    for page in pdf.pages().iter() {
        let (width, height) = page.render_dimensions();
        sizes.extend(width.to_le_bytes());
        sizes.extend(height.to_le_bytes());
    }
    Ok((pdf, sizes))
}

fn rasterize(pdf: &Pdf, request: Raster) -> Result<Vec<u8>, Failure> {
    let len = request.byte_len().ok_or(Failure::Complex)?;
    let page = pdf.pages().get(request.index).ok_or(Failure::Invalid)?;
    let (w, h) = page.render_dimensions();
    // Hayro truncates the scaled dimensions, so stay just inside each pixel interval.
    let pixmap = hayro::render(
        page,
        &hayro::RenderCache::new(),
        &Default::default(),
        &Default::default(),
        &hayro::PixmapSettings {
            x_scale: (request.width as f32 + 0.001) / w,
            y_scale: (request.height as f32 + 0.001) / h,
            bg_color: WHITE,
        },
    );
    if u32::from(pixmap.width()) != request.width || u32::from(pixmap.height()) != request.height {
        return Err(Failure::Invalid);
    }
    let mut bytes = pixmap.take_rgba8(ImageAlphaType::AlphaPremultiplied);
    if bytes.len() != len {
        return Err(Failure::Invalid);
    }
    for pixel in bytes.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Ok(bytes)
}

fn fail(out: &mut impl Write, error: Failure) -> io::Result<()> {
    out.write_all(&0u32.to_le_bytes())?;
    out.write_all(&(error as u32).to_le_bytes())?;
    out.flush()
}

fn guarded<T>(f: impl FnOnce() -> Result<T, Failure>) -> Result<T, Failure> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(Err(Failure::Invalid))
}

/// Entry point for the hidden desktop worker mode. Never initialize the UI here.
pub fn run_stdio() -> io::Result<()> {
    limit_memory()?;
    let mut input = io::stdin().lock();
    let mut out = io::BufWriter::new(io::stdout().lock());
    out.write_all(MAGIC)?;
    out.flush()?;
    let length = read_u32(&mut input)? as usize;
    if length > zeron_proto::MAX_WORKSPACE_PDF_BYTES {
        return fail(&mut out, Failure::Complex);
    }
    let mut bytes = vec![0; length];
    input.read_exact(&mut bytes)?;
    let (pdf, sizes) = match guarded(|| parse(bytes)) {
        Ok(doc) => doc,
        Err(error) => return fail(&mut out, error),
    };
    out.write_all(&(sizes.len() as u32).to_le_bytes())?;
    out.write_all(&sizes)?;
    out.flush()?;
    loop {
        let request = match Raster::read(&mut input) {
            Ok(request) => request,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        };
        let result = guarded(|| {
            #[cfg(test)]
            match std::env::var("ZERON_PDF_TEST_HOOK").as_deref() {
                Ok("stall") => {
                    if let Some(path) = std::env::var_os("ZERON_PDF_TEST_STARTED") {
                        std::fs::write(path, []).unwrap();
                    }
                    std::thread::sleep(std::time::Duration::from_secs(120));
                }
                Ok("panic") => panic!("simulated renderer failure"),
                #[cfg(target_os = "linux")]
                Ok("oom") => {
                    std::hint::black_box(Vec::<u8>::with_capacity(MEMORY_LIMIT + 1));
                }
                _ => {}
            }
            rasterize(&pdf, request)
        });
        let pixels = match result {
            Ok(bytes) => bytes,
            Err(error) => return fail(&mut out, error),
        };
        out.write_all(&(pixels.len() as u32).to_le_bytes())?;
        request.write(&mut out)?;
        out.write_all(&pixels)?;
        out.flush()?;
    }
}

#[cfg(test)]
#[test]
fn stdio_child() {
    if std::env::var_os("ZERON_PDF_TEST_CHILD").is_some() {
        // Exit directly so libtest never appends its status to the protocol.
        std::process::exit(if run_stdio().is_ok() { 0 } else { 1 });
    }
}
