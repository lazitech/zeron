//! Process-wide bounded pool of disposable renderers. A child's pipes live on
//! their own thread so a timeout or eviction can kill a blocked child.
use super::worker::{COMPLEX, MAGIC, MAX_PAGES, MAX_SIDE, Raster, error_message, read_u32};
use std::{
    collections::VecDeque,
    io::{self, BufReader, Read, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc, Mutex, TryLockError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const MAX_WORKERS: usize = 2;
const RENDER_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const CANCELLED: &str = "The PDF page is no longer shown.";
type Reply<T> = mpsc::Sender<Result<T, String>>;
type Request = (Raster, Reply<Vec<u8>>);

#[derive(Default)]
struct Token {
    evicted: AtomicBool,
}
struct Live {
    token: Arc<Token>,
    child: Child,
    requests: mpsc::Sender<Request>,
}
impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
// Hold across kill/reap and spawn: never more than two children, even with
// concurrent callers. Never hold it over pipe I/O.
static WORKERS: Mutex<VecDeque<Live>> = Mutex::new(VecDeque::new());

struct Instance {
    token: Arc<Token>,
}
/// A logical document. Eviction only discards its child, not its bytes.
pub struct Worker {
    bytes: Arc<Vec<u8>>,
    instance: Mutex<Option<Instance>>,
    #[cfg(test)]
    hook: Option<&'static str>,
}

fn command() -> io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    #[cfg(not(test))]
    command.arg("--pdf-render-worker");
    #[cfg(test)]
    command
        .args([
            "--exact",
            "pdf::worker::stdio_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("ZERON_PDF_TEST_CHILD", "1");
    Ok(command)
}

impl Worker {
    pub fn open(bytes: Vec<u8>) -> Result<(Self, Vec<f64>), String> {
        if bytes.len() > zeron_proto::MAX_WORKSPACE_PDF_BYTES {
            return Err(COMPLEX.into());
        }
        let worker = Self {
            bytes: Arc::new(bytes),
            instance: Mutex::new(None),
            #[cfg(test)]
            hook: None,
        };
        let ratios = {
            let mut slot = worker.instance.lock().unwrap();
            worker.start(&mut slot)?
        };
        Ok((worker, ratios))
    }

    fn start(&self, slot: &mut Option<Instance>) -> Result<Vec<f64>, String> {
        // The old preview gave the renderer 30 seconds to parse as well as
        // rasterize. The separate workspace transfer has a 180 second limit.
        self.start_with_timeout(slot, RENDER_TIMEOUT)
    }

    fn start_with_timeout(
        &self,
        slot: &mut Option<Instance>,
        timeout: Duration,
    ) -> Result<Vec<f64>, String> {
        let deadline = Instant::now() + timeout;
        loop {
            if Instant::now() >= deadline {
                return Err("PDF preview timed out.".into());
            }
            let mut cmd = command().map_err(|_| "Could not start the PDF renderer.")?;
            #[cfg(test)]
            if let Some(hook) = self.hook {
                cmd.env("ZERON_PDF_TEST_HOOK", hook);
            }
            cmd.stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
            }
            #[cfg(target_os = "macos")]
            cmd.env("MIMALLOC_ARENA_RESERVE", "0")
                .env("MIMALLOC_RESERVE_OS_MEMORY", "0");
            let token = Arc::new(Token::default());
            let (requests, rx) = mpsc::channel();
            let mut workers = WORKERS.lock().unwrap();
            if workers.len() == MAX_WORKERS {
                let mut oldest = workers.pop_front().unwrap();
                if matches!(oldest.child.try_wait(), Ok(None)) {
                    oldest.token.evicted.store(true, Ordering::Release);
                }
            }
            let mut child = cmd
                .spawn()
                .map_err(|_| "Could not start the PDF renderer.")?;
            let mut pipes = Pipes {
                input: child.stdin.take().unwrap(),
                output: BufReader::new(child.stdout.take().unwrap()),
            };
            workers.push_back(Live {
                token: token.clone(),
                child,
                requests: requests.clone(),
            });
            drop(workers);
            let bytes = self.bytes.clone();
            let (reply, response) = mpsc::channel();
            std::thread::spawn(move || {
                let result = pipes.open(&bytes);
                let success = result.is_ok();
                if reply.send(result).is_err() || !success {
                    return;
                }
                for (request, reply) in rx {
                    let result = pipes.render(request);
                    let success = result.is_ok();
                    if reply.send(result).is_err() || !success {
                        break;
                    }
                }
            });
            match response.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Ok(ratios)) if !token.evicted.load(Ordering::Acquire) => {
                    *slot = Some(Instance { token });
                    return Ok(ratios);
                }
                result => {
                    let evicted = token.evicted.load(Ordering::Acquire);
                    stop(&token);
                    if evicted {
                        continue;
                    }
                    return Err(match result {
                        Err(mpsc::RecvTimeoutError::Timeout) => "PDF preview timed out.".into(),
                        Ok(Err(e)) => e,
                        _ => COMPLEX.into(),
                    });
                }
            }
        }
    }

    pub fn render_while(
        &self,
        index: usize,
        width: u32,
        height: u32,
        wanted: impl Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
        self.render_with_timeout_while(index, width, height, RENDER_TIMEOUT, wanted)
    }

    #[cfg(test)]
    fn render(&self, index: usize, width: u32, height: u32) -> Result<Vec<u8>, String> {
        self.render_while(index, width, height, || true)
    }

    #[cfg(test)]
    fn render_with_timeout(
        &self,
        index: usize,
        width: u32,
        height: u32,
        timeout: Duration,
    ) -> Result<Vec<u8>, String> {
        self.render_with_timeout_while(index, width, height, timeout, || true)
    }

    fn render_with_timeout_while(
        &self,
        index: usize,
        width: u32,
        height: u32,
        timeout: Duration,
        wanted: impl Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
        let request = Raster {
            index,
            width,
            height,
        };
        request.byte_len().ok_or(COMPLEX)?;
        let mut slot = loop {
            if !wanted() {
                return Err(CANCELLED.into());
            }
            match self.instance.try_lock() {
                Ok(slot) => break slot,
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
                Err(TryLockError::Poisoned(_)) => panic!("PDF renderer lock poisoned"),
            }
        };
        loop {
            if !wanted() {
                return Err(CANCELLED.into());
            }
            if slot
                .as_ref()
                .is_none_or(|instance| instance.token.evicted.load(Ordering::Acquire))
            {
                self.start(&mut slot)?;
            }
            let instance = slot.as_ref().unwrap();
            if !wanted() {
                return Err(CANCELLED.into());
            }
            let (reply, response) = mpsc::channel();
            {
                let mut workers = WORKERS.lock().unwrap();
                if let Some(index) = workers
                    .iter()
                    .position(|w| Arc::ptr_eq(&w.token, &instance.token))
                {
                    let worker = workers.remove(index).unwrap();
                    let _ = worker.requests.send((request, reply));
                    workers.push_back(worker);
                }
            }
            let result = response.recv_timeout(timeout);
            if instance.token.evicted.load(Ordering::Acquire) {
                *slot = None;
                continue;
            }
            match result {
                Ok(Ok(bytes)) => return Ok(bytes),
                other => {
                    stop(&instance.token);
                    *slot = None;
                    return Err(match other {
                        Err(mpsc::RecvTimeoutError::Timeout) => "PDF preview timed out.".into(),
                        Ok(Err(e)) => e,
                        _ => COMPLEX.into(),
                    });
                }
            }
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(instance) = self.instance.get_mut().unwrap().take() {
            stop(&instance.token);
        }
    }
}
fn stop(token: &Arc<Token>) {
    WORKERS
        .lock()
        .unwrap()
        .retain(|w| !Arc::ptr_eq(&w.token, token));
}

struct Pipes {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
fn read_len(input: &mut impl Read) -> Result<usize, String> {
    let n = read_u32(input).map_err(|_| COMPLEX)?;
    if n == 0 {
        return Err(error_message(read_u32(input).map_err(|_| COMPLEX)?).into());
    }
    Ok(n as usize)
}
impl Pipes {
    fn open(&mut self, bytes: &[u8]) -> Result<Vec<f64>, String> {
        #[cfg(test)]
        {
            use std::io::BufRead;
            let mut prefix = Vec::new();
            let mut preamble = (&mut self.output).take(4096);
            while !prefix.ends_with(MAGIC) {
                if preamble
                    .read_until(b'\n', &mut prefix)
                    .map_err(|_| COMPLEX)?
                    == 0
                {
                    return Err(COMPLEX.into());
                }
            }
        }
        #[cfg(not(test))]
        {
            let mut magic = [0; MAGIC.len()];
            self.output.read_exact(&mut magic).map_err(|_| COMPLEX)?;
            if magic != MAGIC {
                return Err(COMPLEX.into());
            }
        }
        self.input
            .write_all(&(bytes.len() as u32).to_le_bytes())
            .map_err(|_| COMPLEX)?;
        self.input.write_all(bytes).map_err(|_| COMPLEX)?;
        let len = read_len(&mut self.output)?;
        if len > MAX_PAGES * 8 || len % 8 != 0 {
            return Err(COMPLEX.into());
        }
        let mut offsets = vec![0.0];
        let mut total = 0.0;
        for _ in 0..len / 8 {
            let width = f32::from_bits(read_u32(&mut self.output).map_err(|_| COMPLEX)?);
            let height = f32::from_bits(read_u32(&mut self.output).map_err(|_| COMPLEX)?);
            let ratio = height / width;
            if width <= 0.0
                || height <= 0.0
                || !(1.0 / MAX_SIDE as f32..=MAX_SIDE as f32).contains(&ratio)
            {
                return Err("Unsupported PDF page dimensions.".into());
            }
            total += f64::from(ratio);
            offsets.push(total);
        }
        Ok(offsets)
    }
    fn render(&mut self, request: Raster) -> Result<Vec<u8>, String> {
        request.write(&mut self.input).map_err(|_| COMPLEX)?;
        let len = read_len(&mut self.output)?;
        if Some(len) != request.byte_len()
            || Raster::read(&mut self.output).map_err(|_| COMPLEX)? != request
        {
            return Err(COMPLEX.into());
        }
        let mut bytes = vec![0; len];
        self.output.read_exact(&mut bytes).map_err(|_| COMPLEX)?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn test_pdf(count: usize) -> Vec<u8> {
        let kids = (4..4 + count)
            .map(|n| format!("{n} 0 R "))
            .collect::<String>();
        let commands = "1 0 0 rg 20 20 60 10 re f\n";
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            format!("<< /Type /Pages /Count {count} /Kids [{kids}] >>"),
            format!(
                "<< /Length {} >>\nstream\n{commands}endstream",
                commands.len()
            ),
        ];
        for _ in 0..count {
            objects.push("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 50] /Resources << >> /Contents 3 0 R >>".into());
        }
        let mut pdf = "%PDF-1.4\n".to_string();
        let size = objects.len() + 1;
        let mut xref = format!("xref\n0 {size}\n0000000000 65535 f \n");
        for (i, object) in objects.iter().enumerate() {
            writeln!(xref, "{:010} 00000 n ", pdf.len()).unwrap();
            writeln!(pdf, "{} 0 obj\n{object}\nendobj", i + 1).unwrap();
        }
        let start = pdf.len();
        writeln!(
            pdf,
            "{xref}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF"
        )
        .unwrap();
        pdf.into_bytes()
    }

    #[test]
    fn renders_and_restarts_an_evicted_child() {
        let _guard = TEST_LOCK.lock().unwrap();
        let (first, ratios) = Worker::open(test_pdf(2)).unwrap();
        assert_eq!(ratios, [0.0, 0.5, 1.0]);
        let pixels = first.render(0, 200, 100).unwrap();
        assert_eq!(pixels.len(), 200 * 100 * 4);
        assert_eq!(&pixels[..4], &[255; 4]);
        assert_eq!(&pixels[4 * (50 * 200 + 100)..][..4], &[255, 0, 0, 255]);
        let (second, _) = Worker::open(test_pdf(1)).unwrap();
        let second_pid = WORKERS.lock().unwrap().back().unwrap().child.id();
        #[cfg(target_os = "linux")]
        {
            let limits = std::fs::read_to_string(format!("/proc/{second_pid}/limits")).unwrap();
            let line = limits
                .lines()
                .find(|line| line.starts_with("Max address space"))
                .unwrap();
            assert!(line.contains("1073741824"));
        }
        first.render(0, 200, 100).unwrap();
        let (third, _) = Worker::open(test_pdf(1)).unwrap();
        assert_eq!(WORKERS.lock().unwrap().len(), MAX_WORKERS);
        assert!(
            second
                .instance
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .token
                .evicted
                .load(Ordering::Acquire)
        );
        #[cfg(unix)]
        assert_eq!(
            unsafe {
                libc::waitpid(
                    second_pid as libc::pid_t,
                    std::ptr::null_mut(),
                    libc::WNOHANG,
                )
            },
            -1
        );
        assert_eq!(second.render(0, 200, 100).unwrap().len(), pixels.len());
        assert_eq!(WORKERS.lock().unwrap().len(), MAX_WORKERS);
        drop((first, second, third));
        assert!(WORKERS.lock().unwrap().is_empty());
    }

    #[test]
    fn cancelled_page_waiting_for_same_document_never_rasterizes() {
        let _guard = TEST_LOCK.lock().unwrap();
        let worker = Arc::new(Worker {
            bytes: Arc::new(test_pdf(2)),
            instance: Mutex::new(None),
            hook: Some("stall"),
        });
        worker.start(&mut worker.instance.lock().unwrap()).unwrap();
        let first_worker = worker.clone();
        let first = std::thread::spawn(move || {
            first_worker.render_with_timeout(0, 200, 100, Duration::from_secs(3))
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        while worker.instance.try_lock().is_ok() {
            assert!(
                Instant::now() < deadline,
                "first render never acquired its document"
            );
            std::thread::yield_now();
        }

        let wanted = Arc::new(AtomicBool::new(true));
        let flag = wanted.clone();
        let second_worker = worker.clone();
        let (checked, waiting) = mpsc::channel();
        let (result_tx, result_rx) = mpsc::channel();
        let second = std::thread::spawn(move || {
            let result = second_worker.render_while(1, 200, 100, || {
                let _ = checked.send(());
                flag.load(Ordering::SeqCst)
            });
            result_tx.send(result).unwrap();
        });
        waiting.recv_timeout(Duration::from_secs(1)).unwrap();
        wanted.store(false, Ordering::SeqCst);
        let result = result_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("cancelled render remained blocked");
        assert_eq!(result.unwrap_err(), CANCELLED);
        assert!(
            !first.is_finished(),
            "the second returned before the first released the document"
        );
        second.join().unwrap();
        assert!(first.join().unwrap().unwrap_err().contains("timed out"));
    }

    #[test]
    fn timeout_reaps_a_blocked_child() {
        let _guard = TEST_LOCK.lock().unwrap();
        let worker = Worker {
            bytes: Arc::new(test_pdf(1)),
            instance: Mutex::new(None),
            hook: Some("stall"),
        };
        worker.start(&mut worker.instance.lock().unwrap()).unwrap();
        let pid = WORKERS.lock().unwrap().back().unwrap().child.id();
        let error = worker
            .render_with_timeout(0, 200, 100, Duration::from_millis(100))
            .unwrap_err();
        assert!(error.contains("timed out"));
        assert!(WORKERS.lock().unwrap().is_empty());
        #[cfg(unix)]
        {
            let result =
                unsafe { libc::waitpid(pid as libc::pid_t, std::ptr::null_mut(), libc::WNOHANG) };
            assert_eq!(result, -1);
            assert_eq!(
                io::Error::last_os_error().raw_os_error(),
                Some(libc::ECHILD)
            );
        }
    }

    #[test]
    fn renderer_panic_and_allocation_failure_are_isolated() {
        let _guard = TEST_LOCK.lock().unwrap();
        for hook in ["panic", "oom"] {
            if hook == "oom" && !cfg!(target_os = "linux") {
                continue;
            }
            let worker = Worker {
                bytes: Arc::new(test_pdf(1)),
                instance: Mutex::new(None),
                hook: Some(hook),
            };
            worker.start(&mut worker.instance.lock().unwrap()).unwrap();
            assert!(worker.render(0, 200, 100).is_err());
            assert!(WORKERS.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn startup_timeout_reaps_a_blocked_child() {
        let _guard = TEST_LOCK.lock().unwrap();
        let worker = Worker {
            bytes: Arc::new(test_pdf(1)),
            instance: Mutex::new(None),
            hook: Some("stall_open"),
        };
        let error = worker
            .start_with_timeout(
                &mut worker.instance.lock().unwrap(),
                Duration::from_millis(100),
            )
            .unwrap_err();
        assert!(error.contains("timed out"));
        assert!(WORKERS.lock().unwrap().is_empty());
    }

    #[test]
    fn rejects_malformed_and_large_inputs() {
        let _guard = TEST_LOCK.lock().unwrap();
        assert!(Worker::open(Vec::new()).err().unwrap().contains("damaged"));
        assert!(
            Worker::open(b"%PDF-1.4\nmalformed".to_vec())
                .err()
                .unwrap()
                .contains("damaged")
        );
        let encrypted = String::from_utf8(test_pdf(1)).unwrap().replace(
            "/Root 1 0 R",
            "/Root 1 0 R /Encrypt << /Filter /Unsupported >>",
        );
        assert!(
            Worker::open(encrypted.into_bytes())
                .err()
                .unwrap()
                .contains("Encrypted")
        );
        assert!(Worker::open(vec![0; zeron_proto::MAX_WORKSPACE_PDF_BYTES + 1]).is_err());
        assert!(
            Raster {
                index: 0,
                width: 4096,
                height: 4096
            }
            .byte_len()
            .is_none()
        );
    }
}
