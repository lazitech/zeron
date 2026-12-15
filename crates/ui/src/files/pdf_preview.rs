//! Read-only PDF pages fetched from the device that owns the workspace.
use super::client::{FilesClientError, WorkspaceFilesClient};
use crate::theme::Theme;
use gpui::{
    App, Context, FocusHandle, Render, RenderImage, ScrollHandle, StyledImage, Task, Window, div,
    img, prelude::*, px,
};
use hayro::{
    hayro_syntax::{LoadPdfError, Pdf},
    vello_cpu::{color::palette::css::WHITE, peniko::ImageAlphaType},
};
use std::{collections::HashMap, panic::AssertUnwindSafe, sync::Arc, time::Duration};

const GAP: f32 = 12.0;
// One BGRA frame in RAM and one copy in the window's atlas.
const MAX_PIXELS: usize = 64 * 1024 * 1024 / 8;
const MAX_SIDE: f32 = 4096.0;
const INVALID: &str = "This PDF is damaged or unsupported.";

struct Document {
    pdf: Arc<Pdf>,
    // Cumulative heights at unit width, excluding the fixed gap between pages.
    // A width change needs no PDF access or traversal of off-screen pages.
    offsets: Vec<f64>,
}

fn guarded<T>(run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| Err(INVALID.into()))
}

fn parse(bytes: Vec<u8>) -> Result<Document, String> {
    guarded(|| {
        let pdf = Pdf::new(bytes).map_err(|e| match e {
            LoadPdfError::Decryption(_) => {
                "Encrypted or password-protected PDFs cannot be previewed."
            }
            LoadPdfError::Invalid => INVALID,
        })?;
        if pdf.pages().is_empty() {
            return Err("This PDF has no readable pages.".into());
        }
        let mut offsets = Vec::with_capacity(pdf.pages().len() + 1);
        offsets.push(0.0);
        let mut total = 0.0;
        for page in pdf.pages().iter() {
            let (w, h) = page.render_dimensions();
            let ratio = h / w;
            if !ratio.is_finite() || !(1.0 / MAX_SIDE..=MAX_SIDE).contains(&ratio) {
                return Err("Unsupported PDF page dimensions.".into());
            }
            total += f64::from(ratio);
            offsets.push(total);
        }
        Ok(Document {
            pdf: Arc::new(pdf),
            offsets,
        })
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Raster {
    index: usize,
    width: u32,
    height: u32,
}

fn rasterize(pdf: &Pdf, request: Raster) -> Result<Arc<RenderImage>, String> {
    guarded(|| {
        let page = pdf.pages().get(request.index).ok_or(INVALID)?;
        let (w, h) = page.render_dimensions();
        // Hayro truncates the scaled dimensions. Target the interior of the
        // requested pixel interval to avoid rounding down by one pixel.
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
        let mut bytes = pixmap.take_rgba8(ImageAlphaType::AlphaPremultiplied);
        for pixel in bytes.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let frame =
            image::RgbaImage::from_raw(request.width, request.height, bytes).ok_or(INVALID)?;
        Ok(Arc::new(RenderImage::new([image::Frame::new(frame)])))
    })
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
            let factor = scale.min(MAX_SIDE / width.max(h));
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

async fn with_timeout<T>(
    executor: &gpui::BackgroundExecutor,
    work: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    match futures::future::select(
        Box::pin(work),
        Box::pin(executor.timer(Duration::from_secs(30))),
    )
    .await
    {
        futures::future::Either::Left((result, _)) => result,
        futures::future::Either::Right(_) => Err("PDF preview timed out.".into()),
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
            let result = with_timeout(&executor, async {
                let (_, bytes) = client.read_preview(path).await.map_err(read_error)?;
                executor.spawn(async move { parse(bytes) }).await
            })
            .await;
            let _ = this.update(cx, |view, cx| {
                if view.generation != generation {
                    return;
                }
                view.task = None;
                match result {
                    Ok(document) => view.document = Some(document),
                    Err(error) => view.error = Some(error),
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
        let pdf = self.document.as_ref().unwrap().pdf.clone();
        let generation = self.generation;
        self.task = Some(cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let result = with_timeout(
                &executor,
                executor.spawn(async move { rasterize(&pdf, request) }),
            )
            .await;
            let _ = this.update(cx, |view, cx| {
                if generation != view.generation {
                    return;
                }
                view.task = None;
                if view.wanted.contains(&request) {
                    match result {
                        Ok(image) => {
                            view.pages.insert(request, image);
                        }
                        Err(error) => {
                            view.release(cx);
                            view.error = Some(error);
                        }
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
        if self.document.is_none() {
            return root
                .flex()
                .items_center()
                .justify_center()
                .px(px(16.0))
                .child(self.error.clone().unwrap_or_else(|| "Loading PDF…".into()));
        }
        let viewport = self.viewport(window);
        let width = viewport.width;
        self.update_pages(viewport, cx);
        let document = self.document.as_ref().unwrap();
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
mod tests {
    use super::super::client::{FilesRequestContext, WorkspaceFilesTransport};
    use super::*;
    use serde_json::{Value, json};
    use std::fmt::Write as _;
    use zeron_rpc::RpcError;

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

    #[test]
    fn renders_a_red_rectangle_on_white_at_device_resolution() {
        let document = parse(test_pdf(1)).unwrap();
        let viewport = Viewport {
            width: 150.0,
            height: 200.0,
            top: 0.0,
            scale: 2.0,
        };
        let request = document.nearby(viewport)[0];
        let image = rasterize(&document.pdf, request).unwrap();
        assert_eq!(
            image.size(0),
            gpui::size(gpui::DevicePixels(300), gpui::DevicePixels(150))
        );
        let bytes = image.as_bytes(0).unwrap();
        assert_eq!(bytes[..4], [255; 4]);
        let center = 4 * (75 * 300 + 150);
        assert_eq!(bytes[center..center + 4], [0, 0, 255, 255]);
    }

    #[test]
    fn invalid_pdf_renderer_panic_and_old_engine_are_readable_errors() {
        assert!(parse(b"%PDF-1.4\nmalformed".to_vec()).is_err());
        let encrypted = String::from_utf8(test_pdf(1)).unwrap().replace(
            "/Root 1 0 R",
            "/Root 1 0 R /Encrypt << /Filter /Unsupported >>",
        );
        assert!(
            parse(encrypted.into_bytes())
                .err()
                .unwrap()
                .contains("Encrypted")
        );
        assert_eq!(
            guarded::<()>(|| panic!("bad renderer")).unwrap_err(),
            INVALID
        );
        let error = read_error(FilesClientError::Request(
            "Unsupported workspace image format".into(),
        ));
        assert!(error.contains("Update Zeron"));
    }

    #[test]
    fn layout_reserves_gaps_and_limits_work_and_retained_pixels() {
        let document = parse(test_pdf(100)).unwrap();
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
        let executor = cx.executor();
        let (view, cx) =
            cx.add_window_view(|_, cx| PdfPreview::new("/outside/report.pdf".into(), client, cx));
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear();
            });
            cx.run_until_parked();
        };
        draw(cx);
        draw(cx);
        executor.advance_clock(Duration::from_millis(150));
        draw(cx);
        draw(cx);
        view.update(cx, |view, cx| {
            assert!(view.error.is_none(), "{:?}", view.error);
            assert!(view.pages.keys().any(|page| page.index == 0));
            assert!(view.scroll.max_offset().y > px(0.0));
            view.scroll.set_offset(-view.scroll.max_offset());
            cx.notify();
        });
        draw(cx);
        draw(cx);
        draw(cx);
        view.update(cx, |view, cx| {
            assert!(view.pages.keys().all(|page| page.index > 0));
            assert!(view.pages.keys().any(|page| page.index == 19));
            view.suspend(cx);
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
