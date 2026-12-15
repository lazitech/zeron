//! Read-only PDF pages fetched from the device that owns the workspace.
use super::client::{FilesClientError, WorkspaceFilesClient};
use super::{
    pdf_process::{self, Worker},
    pdf_worker::{MAX_PIXELS, MAX_SIDE, Raster},
};
use crate::theme::Theme;
use gpui::{
    App, Context, FocusHandle, Render, RenderImage, ScrollHandle, StyledImage, Task, Window, div,
    img, prelude::*, px,
};
use std::{collections::HashMap, sync::Arc, time::Duration};

const GAP: f32 = 12.0;
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(180);
const WORKER_TIMEOUT: Duration = Duration::from_secs(30);

struct Document {
    // Cumulative heights at unit width, excluding the fixed gap between pages.
    offsets: Vec<f64>,
}

#[derive(Default, Clone, Copy, PartialEq)]
struct Viewport {
    width: f32,
    height: f32,
    scale: f32,
    top: f32,
}

impl Document {
    fn top(&self, index: usize, width: f32) -> f32 {
        (self.offsets[index] * f64::from(width)) as f32 + (index + 1) as f32 * GAP
    }

    fn height(&self, index: usize, width: f32) -> f32 {
        (self.offsets[index + 1] - self.offsets[index]) as f32 * width
    }

    fn nearby(&self, viewport: Viewport) -> Vec<Raster> {
        let Viewport {
            width,
            height,
            scale,
            top,
        } = viewport;
        if width <= 0.0 || height <= 0.0 {
            return Vec::new();
        }
        let margin = height * 0.25;
        // Find the first page whose bottom reaches the prefetch margin.
        // Include the fixed gaps in the search even on very long documents.
        let mut index = 0;
        let mut end = self.offsets.len() - 1;
        while index < end {
            let mid = index + (end - index) / 2;
            if self.top(mid + 1, width) - GAP < top - margin {
                index = mid + 1;
            } else {
                end = mid;
            }
        }
        let mut pages = Vec::new();
        while index + 1 < self.offsets.len() && self.top(index, width) < top + height + margin {
            let h = self.height(index, width);
            let factor = scale.min(MAX_SIDE as f32 / width.max(h));
            pages.push(Raster {
                index,
                width: (width * factor).round().max(1.0) as u32,
                height: (h * factor).round().max(1.0) as u32,
            });
            index += 1;
        }
        // Lower the resolution of unusually large viewports instead of
        // leaving a visible page blank or repeatedly evicting its neighbor.
        let pixels: usize = pages
            .iter()
            .map(|p| p.width as usize * p.height as usize)
            .sum();
        if pixels > MAX_PIXELS {
            let factor = (MAX_PIXELS as f64 / pixels as f64).sqrt();
            for page in &mut pages {
                // Even a one-pixel-wide strip must fit its share of the budget.
                let share = (u64::from(page.width) * u64::from(page.height) * MAX_PIXELS as u64
                    / pixels as u64)
                    .max(1) as u32;
                page.width = ((f64::from(page.width) * factor) as u32).clamp(1, share);
                page.height =
                    ((f64::from(page.height) * factor) as u32).clamp(1, share / page.width);
            }
        }
        pages.sort_by_key(|p| {
            self.top(p.index, width) + self.height(p.index, width) <= top
                || self.top(p.index, width) >= top + height
        });
        pages
    }
}

pub(super) struct PdfPreview {
    pub focus: FocusHandle,
    path: String,
    client: WorkspaceFilesClient,
    scroll: ScrollHandle,
    viewport: Viewport,
    worker: Option<Worker>,
    document: Option<Document>,
    pages: HashMap<Raster, Arc<RenderImage>>,
    wanted: Vec<Raster>,
    generation: u64,
    task: Option<Task<()>>,
    resize: Option<Task<()>>,
    error: Option<String>,
    suspended: bool,
}

fn read_error(error: FilesClientError) -> String {
    let message = error.to_string();
    if matches!(error, FilesClientError::Unsupported(_))
        || message.contains("Unsupported workspace image format")
    {
        "The workspace device does not support PDF previews. Update Zeron on that device.".into()
    } else {
        format!("Could not open PDF. {message}")
    }
}

impl PdfPreview {
    pub fn new(path: String, client: WorkspaceFilesClient, cx: &mut Context<Self>) -> Self {
        cx.on_release(|view, cx| view.release(cx)).detach();
        let mut view = Self {
            focus: cx.focus_handle(),
            path,
            client,
            scroll: ScrollHandle::new(),
            viewport: Viewport::default(),
            worker: None,
            document: None,
            pages: HashMap::new(),
            wanted: Vec::new(),
            generation: 0,
            task: None,
            resize: None,
            error: None,
            suspended: false,
        };
        view.reload(cx);
        view
    }

    fn evict_unused(&mut self, cx: &mut App) {
        self.pages.retain(|request, image| {
            if self.wanted.contains(request) {
                return true;
            }
            let image = image.clone();
            cx.defer(move |cx| gpui::ImageSource::Render(image).evict(None, cx));
            false
        });
    }

    fn release(&mut self, cx: &mut App) {
        self.generation = self.generation.wrapping_add(1);
        self.task = None;
        self.resize = None;
        self.worker = None;
        self.document = None;
        self.wanted.clear();
        self.evict_unused(cx);
    }

    pub fn suspend(&mut self, cx: &mut Context<Self>) {
        self.release(cx);
        self.suspended = true;
        cx.notify();
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        if self.suspended {
            self.reload(cx);
        }
    }

    pub fn deleted(&mut self, cx: &mut Context<Self>) {
        self.release(cx);
        self.suspended = false;
        self.error = Some("This PDF was removed from the workspace.".into());
        cx.notify();
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.release(cx);
        self.suspended = false;
        self.error = None;
        let generation = self.generation;
        let path = self.path.clone();
        let client = self.client.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let result = async {
                let (_, bytes) = match futures::future::select(
                    Box::pin(client.read_preview(path)),
                    executor.timer(TRANSFER_TIMEOUT),
                )
                .await
                {
                    futures::future::Either::Left((result, _)) => result.map_err(read_error)?,
                    futures::future::Either::Right(_) => {
                        return Err("PDF transfer timed out.".to_string());
                    }
                };
                let ready = this
                    .update(cx, |view, _| {
                        if generation != view.generation {
                            return None;
                        }
                        let (worker, ready) =
                            Worker::start(pdf_process::command().ok()?, bytes).ok()?;
                        view.worker = Some(worker);
                        Some(ready)
                    })
                    .ok()
                    .flatten()
                    .ok_or("Could not start the PDF renderer.")?;
                let offsets = ready.wait(executor.timer(WORKER_TIMEOUT)).await?;
                Ok(offsets.map(|offsets| Document { offsets }))
            }
            .await;
            let _ = this.update(cx, |view, cx| {
                if view.generation != generation {
                    return;
                }
                view.task = None;
                match result {
                    Ok(Some(document)) => view.document = Some(document),
                    Ok(None) => view.worker = None,
                    Err(error) => {
                        view.worker = None;
                        view.error = Some(error);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn viewport(&self, window: &Window) -> Viewport {
        let size = self.scroll.bounds().size;
        Viewport {
            width: size.width.into(),
            height: size.height.into(),
            scale: window.scale_factor(),
            top: -f32::from(self.scroll.offset().y),
        }
    }

    fn update_pages(&mut self, viewport: Viewport, cx: &mut Context<Self>) {
        let Some(document) = &self.document else {
            return;
        };
        let resized = self.viewport.width > 0.0
            && (self.viewport.width != viewport.width || self.viewport.scale != viewport.scale);
        self.viewport = viewport;
        if resized {
            self.resize = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                let _ = this.update(cx, |view, cx| {
                    view.resize = None;
                    cx.notify();
                });
            }));
        }
        self.wanted = document.nearby(viewport);
        if self.resize.is_some() {
            return;
        }
        self.evict_unused(cx);
        // Only one page may be in flight. A fast scroll changes the next
        // request without starting a queue of obsolete rasterizations.
        if self.task.is_some() {
            return;
        }
        let Some(&request) = self.wanted.iter().find(|p| !self.pages.contains_key(p)) else {
            return;
        };
        let Some(worker) = &self.worker else {
            self.reload(cx);
            return;
        };
        let response = worker.render(request);
        let generation = self.generation;
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = response
                .wait(cx.background_executor().timer(WORKER_TIMEOUT))
                .await;
            let _ = this.update(cx, |view, cx| {
                if generation != view.generation {
                    return;
                }
                view.task = None;
                match result {
                    Ok(Some(image)) if view.wanted.contains(&request) => {
                        view.pages.insert(request, image);
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => view.worker = None,
                    Err(error) => {
                        view.release(cx);
                        view.error = Some(error);
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl Render for PdfPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = Theme::of(cx).text_muted;
        let root = div()
            .id("file-pdf-preview")
            .track_focus(&self.focus)
            .size_full()
            .min_w_0()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .text_size(px(12.0))
            .text_color(muted);
        // A hidden preview must not immediately reclaim a slot after eviction.
        // Restart on the next draw (or once a new page is needed).
        if self.document.is_none() && self.task.is_none() && self.error.is_none() && !self.suspended
        {
            self.reload(cx);
        }
        let viewport = self.viewport(window);
        self.update_pages(viewport, cx);
        let Some(document) = &self.document else {
            return root
                .flex()
                .items_center()
                .justify_center()
                .px(px(16.0))
                .child(self.error.clone().unwrap_or_else(|| "Loading PDF…".into()));
        };
        let width = viewport.width;
        let mut column = div()
            .relative()
            .w_full()
            .h(px(document.top(document.offsets.len() - 1, width)))
            .flex_none();
        for request in &self.wanted {
            let index = request.index;
            let page = div()
                .absolute()
                .top(px(document.top(index, width)))
                .w_full()
                .h(px(document.height(index, width)))
                .overflow_hidden();
            // Continue displaying the old frame during a resize drag.
            let image = self.pages.iter().find(|(key, _)| key.index == index);
            column = column.child(if let Some((_, image)) = image {
                page.child(
                    img(image.clone())
                        .size_full()
                        .object_fit(gpui::ObjectFit::Fill),
                )
            } else {
                page.flex()
                    .items_center()
                    .justify_center()
                    .child("Loading page…")
            });
        }
        let weak = cx.weak_entity();
        root.child(
            div()
                .id("pdf-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(column),
        )
        .child(
            gpui::canvas(
                move |_, window, cx| {
                    let _ = weak.update(cx, |view, cx| {
                        if view.viewport != view.viewport(window) {
                            cx.notify();
                        }
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::client::{FilesRequestContext, WorkspaceFilesTransport};
    use super::*;
    use serde_json::{Value, json};
    use std::fmt::Write as _;
    use zeron_rpc::RpcError;

    pub(in crate::files) fn test_pdf(count: usize) -> Vec<u8> {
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
            objects.push("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 50] /Resources << >> /Contents 3 0 R >>".to_string());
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

    #[tokio::test]
    async fn renders_a_red_rectangle_on_white_at_device_resolution() {
        let _guard = pdf_process::TEST_LOCK.lock().unwrap();
        let (worker, ready) = Worker::start(pdf_process::command().unwrap(), test_pdf(1)).unwrap();
        let document = Document {
            offsets: ready
                .wait(tokio::time::sleep(WORKER_TIMEOUT))
                .await
                .unwrap()
                .unwrap(),
        };
        let viewport = Viewport {
            width: 150.0,
            height: 200.0,
            top: 0.0,
            scale: 2.0,
        };
        let request = document.nearby(viewport)[0];
        let image = worker
            .render(request)
            .wait(tokio::time::sleep(WORKER_TIMEOUT))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            image.size(0),
            gpui::size(gpui::DevicePixels(300), gpui::DevicePixels(150))
        );
        let bytes = image.as_bytes(0).unwrap();
        assert_eq!(bytes[..4], [255; 4]);
        let center = 4 * (75 * 300 + 150);
        assert_eq!(bytes[center..center + 4], [0, 0, 255, 255]);
    }

    #[tokio::test]
    async fn invalid_pdf_renderer_panic_and_old_engine_are_readable_errors() {
        let _guard = pdf_process::TEST_LOCK.lock().unwrap();
        let encrypted = String::from_utf8(test_pdf(1)).unwrap().replace(
            "/Root 1 0 R",
            "/Root 1 0 R /Encrypt << /Filter /Unsupported >>",
        );
        for (bytes, expected) in [
            (b"%PDF-1.4\nmalformed".to_vec(), "damaged"),
            (encrypted.into_bytes(), "Encrypted"),
        ] {
            let (_worker, ready) = Worker::start(pdf_process::command().unwrap(), bytes).unwrap();
            assert!(
                ready
                    .wait(tokio::time::sleep(WORKER_TIMEOUT))
                    .await
                    .unwrap_err()
                    .contains(expected)
            );
        }
        let error = read_error(FilesClientError::Request(
            "Unsupported workspace image format".into(),
        ));
        assert!(error.contains("Update Zeron"));
    }

    #[test]
    fn layout_reserves_gaps_and_limits_work_and_retained_pixels() {
        let document = Document {
            offsets: (0..=100).map(|index| index as f64 * 0.5).collect(),
        };
        assert_eq!(document.top(1, 400.0) - document.top(0, 400.0), 200.0 + GAP);
        let viewport = Viewport {
            width: 400.0,
            height: 250.0,
            top: document.top(50, 400.0),
            scale: 2.0,
        };
        let wanted = document.nearby(viewport);
        assert_eq!(wanted[0].index, 50);
        assert!(wanted.iter().all(|r| (49..=51).contains(&r.index)));
        let large = document.nearby(Viewport {
            width: 3000.0,
            height: 5000.0,
            ..viewport
        });
        assert!(!large.is_empty());
        assert!(
            large
                .iter()
                .map(|p| p.width as usize * p.height as usize)
                .sum::<usize>()
                <= MAX_PIXELS
        );
    }

    struct OutsidePdf;
    #[async_trait::async_trait]
    impl WorkspaceFilesTransport for OutsidePdf {
        async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
            use base64::Engine as _;
            assert_eq!(method, zeron_rpc::methods::READ_WORKSPACE_IMAGE);
            assert_eq!(params["targetDeviceId"], "owner");
            assert_eq!(params["path"], "/outside/report.pdf");
            assert_eq!(params["expectedCheckoutId"], "");
            let bytes = test_pdf(20);
            Ok(json!({
                "checkoutId": "", "contentHash": "hash", "mimeType": "application/pdf",
                "data": base64::engine::general_purpose::STANDARD.encode(&bytes),
                "nextOffset": bytes.len(), "size": bytes.len(), "done": true
            }))
        }
        async fn subscribe(
            &self,
            _: &str,
            _: Value,
        ) -> Result<tokio::sync::mpsc::Receiver<Value>, RpcError> {
            unreachable!()
        }
    }

    #[gpui::test]
    fn outside_pdf_loads_from_owner_scrolls_and_releases_pages(cx: &mut gpui::TestAppContext) {
        check_scrolling(cx, false);
    }

    #[gpui::test]
    fn preview_resumes_after_two_newer_workers_evict_it(cx: &mut gpui::TestAppContext) {
        check_scrolling(cx, true);
    }

    fn check_scrolling(cx: &mut gpui::TestAppContext, evict: bool) {
        let _guard = pdf_process::TEST_LOCK.lock().unwrap();
        // The real pipe thread wakes the executor outside its deterministic scheduler.
        cx.executor().allow_parking();
        cx.update(|cx| cx.set_global(Theme::dark()));
        let client = WorkspaceFilesClient::with_transport(
            Arc::new(OutsidePdf),
            FilesRequestContext {
                target: zeron_proto::WorkspaceTarget {
                    chat_id: Some("chat".into()),
                    space_id: None,
                    checkout_path: None,
                },
                target_device_id: Some("owner".into()),
                cwd: "/workspace".into(),
                checkout_id: None,
            },
        );
        let (view, cx) =
            cx.add_window_view(|_, cx| PdfPreview::new("/outside/report.pdf".into(), client, cx));
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear();
            });
            cx.run_until_parked();
        };
        let wait_for_page = |index, cx: &mut gpui::VisualTestContext| {
            let start = std::time::Instant::now();
            loop {
                draw(cx);
                if view.read_with(cx, |view, _| {
                    assert!(view.error.is_none(), "{:?}", view.error);
                    view.pages.keys().any(|page| page.index == index)
                }) {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait_for_page(0, cx);
        let mut newer = Vec::new();
        if evict {
            let pid = view.read_with(cx, |view, _| {
                pdf_process::test_pid(view.worker.as_ref().unwrap())
            });
            for _ in 0..2 {
                let (worker, ready) =
                    Worker::start(pdf_process::command().unwrap(), test_pdf(1)).unwrap();
                futures::executor::block_on(ready.wait(std::future::pending()))
                    .unwrap()
                    .unwrap();
                newer.push(worker);
            }
            pdf_process::assert_reaped(pid);
        }
        view.update(cx, |view, cx| {
            assert!(view.error.is_none(), "{:?}", view.error);
            assert!(view.pages.keys().any(|page| page.index == 0));
            assert!(view.scroll.max_offset().y > px(0.0));
            view.scroll.set_offset(-view.scroll.max_offset());
            cx.notify();
        });
        wait_for_page(19, cx);
        view.update(cx, |view, cx| {
            assert!(view.pages.keys().all(|page| page.index > 0));
            assert!(view.pages.keys().any(|page| page.index == 19));
            let pid = pdf_process::test_pid(view.worker.as_ref().unwrap());
            view.suspend(cx);
            pdf_process::assert_reaped(pid);
            assert!(view.pages.is_empty() && view.document.is_none() && view.task.is_none());
            view.activate(cx);
            assert!(view.task.is_some());
            view.deleted(cx);
            view.activate(cx);
            assert!(view.task.is_none());
            assert!(view.error.as_ref().unwrap().contains("removed"));
        });
    }
}
