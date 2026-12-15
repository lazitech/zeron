//! The child handles are deliberately separate from their pipes. Cancellation
//! must be able to kill and reap a worker while its I/O thread is blocked.
use super::pdf_worker::{COMPLEX, MAGIC, MAX_PAGES, MAX_SIDE, Raster, error_message, read_u32};
use futures::channel::oneshot;
use gpui::RenderImage;
use std::{
    collections::VecDeque,
    io::{self, BufReader, Read, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

const MAX_WORKERS: usize = 2;
type Reply<T> = oneshot::Sender<Result<T, String>>;
type Page = (Raster, Reply<Arc<RenderImage>>);
#[derive(Default)]
struct WorkerState {
    cancelled: AtomicBool,
    evicted: AtomicBool,
}
type Token = Arc<WorkerState>;

struct Live {
    token: Token,
    child: Child,
    requests: mpsc::Sender<Page>,
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// Ordered oldest to newest. Hold the lock across kill/wait and spawn so a
// concurrent launch cannot exceed the cap, never across reads or writes.
static WORKERS: Mutex<VecDeque<Live>> = Mutex::new(VecDeque::new());

pub(super) struct Worker(Token);

pub(super) fn command() -> io::Result<Command> {
    let mut cmd = Command::new(std::env::current_exe()?);
    #[cfg(not(test))]
    cmd.arg("--pdf-render-worker");
    #[cfg(test)]
    cmd.args([
        "--exact",
        "files::pdf_worker::stdio_child",
        "--nocapture",
        "--test-threads=1",
    ])
    .env("ZERON_PDF_TEST_CHILD", "1");
    Ok(cmd)
}

impl Worker {
    pub fn start(mut cmd: Command, bytes: Vec<u8>) -> io::Result<(Self, Response<Vec<f64>>)> {
        let token = Arc::new(WorkerState::default());
        let worker = Self(token.clone());
        let (ready, response) = oneshot::channel();
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        }
        // Prevent an automatic arena from being created during Rust startup,
        // before the worker reserves its single fixed arena.
        #[cfg(target_os = "macos")]
        cmd.env("MIMALLOC_ARENA_RESERVE", "0")
            .env("MIMALLOC_RESERVE_OS_MEMORY", "0");
        std::thread::Builder::new()
            .name("pdf-pipe".into())
            .spawn(move || {
                let (mut pipes, requests) = match launch(cmd, &token) {
                    Ok(pair) => pair,
                    Err(_) => {
                        let _ = ready.send(Err("Could not start the PDF renderer.".into()));
                        return;
                    }
                };
                let result = pipes.open(bytes);
                let success = result.is_ok();
                if ready.send(result).is_err() || !success {
                    return;
                }
                for (request, reply) in requests {
                    let result = pipes.render(request);
                    let success = result.is_ok();
                    if reply.send(result).is_err() || !success {
                        break;
                    }
                }
            })?;
        let token = worker.0.clone();
        Ok((worker, Response { token, response }))
    }

    pub fn render(&self, request: Raster) -> Response<Arc<RenderImage>> {
        let (reply, response) = oneshot::channel();
        let mut workers = WORKERS.lock().unwrap();
        if let Some(index) = workers.iter().position(|w| Arc::ptr_eq(&w.token, &self.0)) {
            let worker = workers.remove(index).unwrap();
            let _ = worker.requests.send((request, reply));
            workers.push_back(worker);
        }
        Response {
            token: self.0.clone(),
            response,
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        stop(&self.0);
    }
}

fn stop(token: &Token) {
    token.cancelled.store(true, Ordering::Release);
    WORKERS
        .lock()
        .unwrap()
        .retain(|w| !Arc::ptr_eq(&w.token, token));
}

fn launch(mut cmd: Command, token: &Token) -> io::Result<(Pipes, mpsc::Receiver<Page>)> {
    let mut workers = WORKERS.lock().unwrap();
    if token.cancelled.load(Ordering::Acquire) {
        return Err(io::Error::other("PDF preview closed"));
    }
    if workers.len() == MAX_WORKERS {
        let mut oldest = workers.pop_front().unwrap();
        // Mark a deliberate eviction before closing the pipes. A worker
        // that already exited must still report the original failure.
        if matches!(oldest.child.try_wait(), Ok(None)) {
            oldest.token.evicted.store(true, Ordering::Release);
        }
    }
    let mut child = cmd.spawn()?;
    let pipes = Pipes {
        input: child.stdin.take().unwrap(),
        output: BufReader::new(child.stdout.take().unwrap()),
    };
    let (requests, rx) = mpsc::channel();
    workers.push_back(Live {
        token: token.clone(),
        child,
        requests,
    });
    Ok((pipes, rx))
}

pub(super) struct Response<T> {
    token: Token,
    response: oneshot::Receiver<Result<T, String>>,
}

impl<T> Response<T> {
    /// None means the worker was evicted, including while blocked on a reply.
    pub async fn wait(self, timeout: impl Future<Output = ()>) -> Result<Option<T>, String> {
        let result = match futures::future::select(self.response, Box::pin(timeout)).await {
            futures::future::Either::Left((reply, _)) => {
                reply.unwrap_or_else(|_| Err(COMPLEX.into()))
            }
            futures::future::Either::Right(_) => Err("PDF preview timed out.".into()),
        };
        {
            let mut workers = WORKERS.lock().unwrap();
            if self.token.evicted.load(Ordering::Acquire) {
                return Ok(None);
            }
            if result.is_ok()
                && let Some(live) = workers
                    .iter_mut()
                    .find(|w| Arc::ptr_eq(&w.token, &self.token))
                && matches!(live.child.try_wait(), Ok(None))
            {
                return result.map(Some);
            }
        }
        stop(&self.token);
        Err(result.err().unwrap_or_else(|| COMPLEX.into()))
    }
}

struct Pipes {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

fn read_len(input: &mut impl Read) -> Result<usize, String> {
    let n = read_u32(input).map_err(|_| COMPLEX)?;
    if n == 0 {
        let code = read_u32(input).map_err(|_| COMPLEX)?;
        return Err(error_message(code).into());
    }
    Ok(n as usize)
}

impl Pipes {
    fn open(&mut self, bytes: Vec<u8>) -> Result<Vec<f64>, String> {
        // libtest prints a preamble before calling the test function. Only test
        // workers may have this prefix; production requires magic at byte zero.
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
        if bytes.len() > zeron_proto::MAX_WORKSPACE_PDF_BYTES {
            return Err(COMPLEX.into());
        }
        self.input
            .write_all(&(bytes.len() as u32).to_le_bytes())
            .map_err(|_| COMPLEX)?;
        self.input.write_all(&bytes).map_err(|_| COMPLEX)?;
        drop(bytes);
        let len = read_len(&mut self.output)?;
        if len > MAX_PAGES * 8 || len % 8 != 0 {
            return Err(COMPLEX.into());
        }
        let mut offsets = Vec::with_capacity(len / 8 + 1);
        let mut total = 0.0;
        offsets.push(total);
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

    fn render(&mut self, request: Raster) -> Result<Arc<RenderImage>, String> {
        request.byte_len().ok_or(COMPLEX)?;
        request.write(&mut self.input).map_err(|_| COMPLEX)?;
        read_page(&mut self.output, request)
    }
}

fn read_page(input: &mut impl Read, request: Raster) -> Result<Arc<RenderImage>, String> {
    let len = read_len(input)?;
    if Some(len) != request.byte_len() || Raster::read(input).map_err(|_| COMPLEX)? != request {
        return Err(COMPLEX.into());
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes).map_err(|_| COMPLEX)?;
    let frame = image::RgbaImage::from_raw(request.width, request.height, bytes).ok_or(COMPLEX)?;
    Ok(Arc::new(RenderImage::new([image::Frame::new(frame)])))
}

// Tests that intentionally fill the global registry must not evict a parallel test's child.
#[cfg(test)]
pub(super) static TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
pub(super) fn test_pid(worker: &Worker) -> u32 {
    WORKERS
        .lock()
        .unwrap()
        .iter()
        .find(|w| Arc::ptr_eq(&w.token, &worker.0))
        .unwrap()
        .child
        .id()
}

#[cfg(test)]
pub(super) fn assert_reaped(pid: u32) {
    assert!(!WORKERS.lock().unwrap().iter().any(|w| w.child.id() == pid));
    #[cfg(unix)]
    {
        // SAFETY: only query our own specific child, without waiting or storing status.
        let result =
            unsafe { libc::waitpid(pid as libc::pid_t, std::ptr::null_mut(), libc::WNOHANG) };
        assert_eq!(result, -1);
        assert_eq!(
            io::Error::last_os_error().raw_os_error(),
            Some(libc::ECHILD)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{pdf_preview::tests::test_pdf, pdf_worker::INVALID};
    use std::time::Duration;
    use tokio::time::sleep;

    const PAGE: Raster = Raster {
        index: 0,
        width: 200,
        height: 100,
    };

    fn timeout() -> tokio::time::Sleep {
        sleep(Duration::from_secs(10))
    }

    async fn start(cmd: Command) -> Worker {
        let (worker, ready) = Worker::start(cmd, test_pdf(2)).unwrap();
        assert_eq!(
            ready.wait(timeout()).await.unwrap().unwrap(),
            [0.0, 0.5, 1.0]
        );
        worker
    }

    #[test]
    fn malformed_replies_are_rejected_before_display() {
        let len = PAGE.byte_len().unwrap() as u32;
        for (length, reply) in [
            (len - 4, PAGE),
            (u32::MAX, PAGE),
            (len, Raster { index: 1, ..PAGE }),
            (
                len,
                Raster {
                    width: 100,
                    height: 200,
                    ..PAGE
                },
            ),
        ] {
            let mut bytes = length.to_le_bytes().to_vec();
            reply.write(&mut bytes).unwrap();
            bytes.resize(len as usize + 16, 0);
            assert!(read_page(&mut &bytes[..], PAGE).is_err());
        }
        let mut bytes = len.to_le_bytes().to_vec();
        PAGE.write(&mut bytes).unwrap();
        assert!(read_page(&mut &bytes[..], PAGE).is_err());
        assert!(
            Raster {
                width: 4096,
                height: 4096,
                ..PAGE
            }
            .byte_len()
            .is_none()
        );
    }

    #[tokio::test]
    async fn workers_are_reused_and_the_least_recently_used_child_is_reaped_first() {
        let _guard = TEST_LOCK.lock().unwrap();
        let first = start(command().unwrap()).await;
        let pid = test_pid(&first);
        let second = start(command().unwrap()).await;
        let second_pid = test_pid(&second);
        first.render(PAGE).wait(timeout()).await.unwrap().unwrap();
        first
            .render(Raster { index: 1, ..PAGE })
            .wait(timeout())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(test_pid(&first), pid);
        let third = start(command().unwrap()).await;
        assert_reaped(second_pid);
        assert!(second.render(PAGE).wait(timeout()).await.unwrap().is_none());
        assert_eq!(WORKERS.lock().unwrap().len(), MAX_WORKERS);
        assert_eq!(test_pid(&first), pid);
        third.render(PAGE).wait(timeout()).await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn panic_and_allocation_failure_are_isolated_from_the_parent() {
        let _guard = TEST_LOCK.lock().unwrap();
        for (hook, expected) in [
            ("panic", INVALID),
            #[cfg(target_os = "linux")]
            ("oom", COMPLEX),
        ] {
            let mut cmd = command().unwrap();
            cmd.env("ZERON_PDF_TEST_HOOK", hook);
            let worker = start(cmd).await;
            let pid = test_pid(&worker);
            let error = worker.render(PAGE).wait(timeout()).await.err().unwrap();
            assert_eq!(error, expected);
            assert_reaped(pid);
        }
    }

    #[tokio::test]
    async fn dropping_the_owner_or_timing_out_reaps_a_blocked_renderer() {
        let _guard = TEST_LOCK.lock().unwrap();
        for expire in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let marker = dir.path().join("started");
            let mut cmd = command().unwrap();
            cmd.env("ZERON_PDF_TEST_HOOK", "stall")
                .env("ZERON_PDF_TEST_STARTED", &marker);
            let worker = start(cmd).await;
            let pid = test_pid(&worker);
            let response = worker.render(PAGE);
            tokio::time::timeout(Duration::from_secs(5), async {
                while !marker.exists() {
                    sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            if expire {
                let err = response
                    .wait(sleep(Duration::from_millis(20)))
                    .await
                    .err()
                    .unwrap();
                assert!(err.contains("timed out"));
            } else {
                drop(worker);
                assert!(response.wait(timeout()).await.is_err());
            }
            assert_reaped(pid);
        }
    }
}
