//! Shared lifecycle for read-only image and PDF file previews.
use gpui::{AnyElement, App, Entity, FocusHandle, IntoElement};

use super::{image_preview::ImagePreview, pdf_preview::PdfPreview};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MediaKind {
    Image,
    Pdf,
}

pub(super) fn is_pdf(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

pub(super) fn media_kind(path: &str) -> Option<MediaKind> {
    if super::image_preview::is_image(path) {
        Some(MediaKind::Image)
    } else if is_pdf(path) {
        Some(MediaKind::Pdf)
    } else {
        None
    }
}

#[derive(Clone)]
pub(super) enum MediaPreview {
    Image(Entity<ImagePreview>),
    Pdf(Entity<PdfPreview>),
}

impl MediaPreview {
    pub fn focus(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Image(view) => view.read(cx).focus.clone(),
            Self::Pdf(view) => view.read(cx).focus.clone(),
        }
    }

    pub fn suspend(&self, cx: &mut App) {
        match self {
            Self::Image(view) => view.update(cx, |view, cx| view.suspend(cx)),
            Self::Pdf(view) => view.update(cx, |view, cx| view.suspend(cx)),
        }
    }

    pub fn activate(&self, cx: &mut App) {
        match self {
            Self::Image(view) => view.update(cx, |view, cx| view.activate(cx)),
            Self::Pdf(view) => view.update(cx, |view, cx| view.activate(cx)),
        }
    }

    pub fn deleted(&self, cx: &mut App) {
        match self {
            Self::Image(view) => view.update(cx, |view, cx| view.deleted(cx)),
            Self::Pdf(view) => view.update(cx, |view, cx| view.deleted(cx)),
        }
    }

    pub fn into_any_element(self) -> AnyElement {
        match self {
            Self::Image(view) => view.into_any_element(),
            Self::Pdf(view) => view.into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_pdfs_and_images_to_their_own_previews() {
        assert_eq!(media_kind("report.PDF"), Some(MediaKind::Pdf));
        assert_eq!(media_kind("/outside/report.pdf"), Some(MediaKind::Pdf));
        assert_eq!(media_kind("drawing.png"), Some(MediaKind::Image));
        assert_eq!(media_kind("drawing.svg"), Some(MediaKind::Image));
        assert_eq!(media_kind("report.pdf.txt"), None);
    }
}
