//! Validation for the engine's chunked workspace preview transfer.

use base64::Engine as _;
use serde_json::{Map, Value, json};
use std::future::Future;
use zeron_proto::{
    MAX_WORKSPACE_IMAGE_BYTES, MAX_WORKSPACE_PDF_BYTES, WORKSPACE_IMAGE_CHUNK_BYTES,
};

pub(crate) struct ChunkRead {
    pdf: bool,
    checkout: String,
    bytes: Vec<u8>,
    mime: Option<String>,
    hash: Option<String>,
    size: Option<usize>,
    done: bool,
}

impl ChunkRead {
    pub(crate) fn new(path: &str, checkout: String) -> Self {
        let pdf = path
            .rsplit('.')
            .next()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
            && path.contains('.');
        Self {
            pdf,
            checkout,
            bytes: Vec::new(),
            mime: None,
            hash: None,
            size: None,
            done: false,
        }
    }

    pub(crate) fn max_bytes(&self) -> usize {
        if self.pdf {
            MAX_WORKSPACE_PDF_BYTES
        } else {
            MAX_WORKSPACE_IMAGE_BYTES
        }
    }

    pub(crate) fn offset(&self) -> usize {
        self.bytes.len()
    }

    pub(crate) fn hash(&self) -> Option<&str> {
        self.hash.as_deref()
    }

    pub(crate) fn take(&mut self, chunk: &Value) -> Result<bool, String> {
        let invalid = || "The preview changed while it was read.".to_string();
        if self.done {
            return Err(invalid());
        }
        let checkout = chunk["checkoutId"].as_str().ok_or_else(invalid)?;
        let hash = chunk["contentHash"].as_str().ok_or_else(invalid)?;
        let mime = chunk["mimeType"].as_str().ok_or_else(invalid)?;
        let size = chunk["size"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(invalid)?;
        let offset = chunk["nextOffset"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(invalid)?;
        let done = chunk["done"].as_bool().ok_or_else(invalid)?;
        let encoded = chunk["data"].as_str().ok_or_else(invalid)?;
        if size > self.max_bytes() {
            return Err(if self.pdf {
                "PDF exceeds 32 MiB preview limit"
            } else {
                "The image is too large to show."
            }
            .into());
        }
        if self.pdf && mime != "application/pdf" {
            return Err("Expected a PDF from the workspace device".into());
        }
        if !self.pdf
            && !matches!(
                mime,
                "image/png"
                    | "image/x-icon"
                    | "image/jpeg"
                    | "image/webp"
                    | "image/gif"
                    | "image/svg+xml"
                    | "image/bmp"
                    | "image/tiff"
            )
        {
            return Err("That isn't a picture this can show.".into());
        }
        if checkout != self.checkout
            || hash.is_empty()
            || mime.is_empty()
            || self.hash.as_deref().is_some_and(|old| old != hash)
            || self.mime.as_deref().is_some_and(|old| old != mime)
            || self.size.is_some_and(|old| old != size)
            || encoded.len() > WORKSPACE_IMAGE_CHUNK_BYTES.div_ceil(3) * 4
        {
            return Err(invalid());
        }
        let part = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|_| invalid())?;
        let empty_file = size == 0 && done && offset == 0 && self.bytes.is_empty();
        if (part.is_empty() && !empty_file)
            || part.len() > WORKSPACE_IMAGE_CHUNK_BYTES
            || self.bytes.len().checked_add(part.len()) != Some(offset)
            || offset > size
            || done != (offset == size)
        {
            return Err(invalid());
        }
        self.bytes.extend_from_slice(&part);
        self.mime = Some(mime.to_owned());
        self.hash = Some(hash.to_owned());
        self.size = Some(size);
        self.done = done;
        Ok(done)
    }

    pub(crate) fn finish(self) -> (String, String, Vec<u8>) {
        (
            self.mime.unwrap_or_default(),
            self.hash.unwrap_or_default(),
            self.bytes,
        )
    }
}

fn absolute(path: &str) -> bool {
    let b = path.as_bytes();
    path.starts_with('/')
        || path.starts_with("\\\\")
        || (b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && matches!(b[2], b'/' | b'\\'))
}

/// Resolve an outside link as the engine sees it, then read with the identity
/// that belongs to its resolved checkout. A genuinely outside file uses no
/// checkout; the failed first read's error is kept if probing cannot help.
#[derive(Debug)]
pub(crate) struct TransferError {
    pub message: String,
    pub transport: bool,
}

impl From<String> for TransferError {
    fn from(message: String) -> Self {
        Self {
            message,
            transport: false,
        }
    }
}

pub(crate) async fn read_preview<F, Fut>(
    params: Map<String, Value>,
    path: String,
    checkout: String,
    mut call: F,
) -> Result<(String, String, Vec<u8>), String>
where
    F: FnMut(&'static str, Map<String, Value>) -> Fut,
    Fut: Future<Output = Result<Value, TransferError>>,
{
    read_preview_inner(params, path, checkout, &mut call)
        .await
        .map_err(|error| error.message)
}

async fn read_preview_inner<F, Fut>(
    params: Map<String, Value>,
    path: String,
    checkout: String,
    call: &mut F,
) -> Result<(String, String, Vec<u8>), TransferError>
where
    F: FnMut(&'static str, Map<String, Value>) -> Fut,
    Fut: Future<Output = Result<Value, TransferError>>,
{
    if absolute(&path) {
        let error = match read_chunks(&params, &path, String::new(), call).await {
            Ok(value) => return Ok(value),
            Err(error) if error.transport => return Err(error),
            Err(error) => error,
        };
        let mut probe = params.clone();
        probe.insert("path".into(), json!(path));
        let Ok(file) = call("ReadWorkspaceFile", probe).await else {
            return Err(error);
        };
        let resolved = file["checkoutId"].as_str().unwrap_or("");
        if resolved.is_empty() {
            return Err(error);
        }
        return read_chunks(&params, &path, resolved.to_owned(), call).await;
    }
    let checkout = if checkout.is_empty() {
        let mut probe = params.clone();
        probe.insert("path".into(), json!(path));
        let file = call("ReadWorkspaceFile", probe).await?;
        file["checkoutId"].as_str().unwrap_or("").to_owned()
    } else {
        checkout
    };
    if checkout.is_empty() {
        return Err("The project's checkout isn't known.".to_string().into());
    }
    read_chunks(&params, &path, checkout, call).await
}

async fn read_chunks<F, Fut>(
    params: &Map<String, Value>,
    path: &str,
    checkout: String,
    call: &mut F,
) -> Result<(String, String, Vec<u8>), TransferError>
where
    F: FnMut(&'static str, Map<String, Value>) -> Fut,
    Fut: Future<Output = Result<Value, TransferError>>,
{
    let mut params = params.clone();
    params.insert("path".into(), json!(path));
    params.insert("expectedCheckoutId".into(), json!(checkout));
    let mut read = ChunkRead::new(path, checkout);
    for _ in 0..=read.max_bytes() / WORKSPACE_IMAGE_CHUNK_BYTES {
        params.insert("offset".into(), json!(read.offset()));
        params.insert("expectedContentHash".into(), json!(read.hash()));
        let chunk = call("ReadWorkspaceImage", params.clone()).await?;
        let (next, done) = crate::pdf_preview::off_thread(move || {
            let done = read.take(&chunk);
            (read, done)
        })
        .await?;
        read = next;
        if done? {
            return Ok(read.finish());
        }
    }
    Err("The preview is too large to show.".to_string().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    fn chunk(data: &[u8], offset: usize, size: usize, done: bool, mime: &str) -> Value {
        json!({"checkoutId":"checkout", "contentHash":"hash", "mimeType":mime,
            "size":size, "nextOffset":offset, "done":done,
            "data":base64::engine::general_purpose::STANDARD.encode(data)})
    }

    #[test]
    fn pdf_transfer_accepts_more_than_the_image_limit() {
        let size = MAX_WORKSPACE_IMAGE_BYTES + 1;
        let mut read = ChunkRead::new("document.PDF", "checkout".into());
        assert_eq!(read.max_bytes(), MAX_WORKSPACE_PDF_BYTES);
        let data = vec![42; size];
        for (i, part) in data.chunks(WORKSPACE_IMAGE_CHUNK_BYTES).enumerate() {
            let end = i * WORKSPACE_IMAGE_CHUNK_BYTES + part.len();
            assert_eq!(
                read.take(&chunk(part, end, size, end == size, "application/pdf"))
                    .unwrap(),
                end == size
            );
            assert_eq!(read.offset(), end);
            assert_eq!(read.hash(), Some("hash"));
        }
        assert_eq!(
            read.finish(),
            ("application/pdf".into(), "hash".into(), data)
        );
    }

    #[test]
    fn an_empty_pdf_reaches_the_parser_instead_of_looking_like_a_changed_transfer() {
        let mut read = ChunkRead::new("empty.pdf", "checkout".into());
        assert!(
            read.take(&chunk(b"", 0, 0, true, "application/pdf"))
                .unwrap()
        );
        assert!(read.finish().2.is_empty());
    }

    #[test]
    fn rejects_wrong_mime_and_over_limit() {
        let mut read = ChunkRead::new("doc.pdf", "checkout".into());
        assert!(read.take(&chunk(b"a", 1, 1, true, "image/png")).is_err());
        let mut big = chunk(b"a", 1, 1, true, "application/pdf");
        big["size"] = json!(MAX_WORKSPACE_PDF_BYTES + 1);
        assert!(read.take(&big).unwrap_err().contains("32 MiB"));
        let mut image = ChunkRead::new("image.png", "checkout".into());
        big["size"] = json!(MAX_WORKSPACE_IMAGE_BYTES + 1);
        assert!(image.take(&big).is_err());
        for mime in ["application/pdf", "text/plain"] {
            let mut image = ChunkRead::new("image.png", "checkout".into());
            assert!(image.take(&chunk(b"a", 1, 1, true, mime)).is_err());
        }
        for mime in [
            "image/png",
            "image/x-icon",
            "image/jpeg",
            "image/webp",
            "image/gif",
            "image/svg+xml",
            "image/bmp",
            "image/tiff",
        ] {
            let mut image = ChunkRead::new("image.png", "checkout".into());
            assert!(image.take(&chunk(b"a", 1, 1, true, mime)).unwrap());
        }
    }

    #[test]
    fn rejects_bad_chunk_identity_offsets_and_data() {
        let first = chunk(b"ab", 2, 4, false, "application/pdf");
        let last = chunk(b"cd", 4, 4, true, "application/pdf");
        for (field, value) in [
            ("checkoutId", json!("other")),
            ("contentHash", json!("other")),
            ("mimeType", json!("image/png")),
            ("size", json!(5)),
            ("nextOffset", json!(2)),
            ("done", json!(false)),
            ("data", json!("%%%")),
            ("data", json!("")),
            (
                "data",
                json!("A".repeat(WORKSPACE_IMAGE_CHUNK_BYTES.div_ceil(3) * 4 + 4)),
            ),
        ] {
            let mut read = ChunkRead::new("a.pdf", "checkout".into());
            assert!(!read.take(&first).unwrap());
            let mut bad = last.clone();
            bad[field] = value;
            assert!(read.take(&bad).is_err(), "{field}: {bad}");
        }
        let mut read = ChunkRead::new("a.pdf", "checkout".into());
        assert!(!read.take(&first).unwrap());
        assert!(read.take(&first).is_err());
        assert!(read.take(&last).unwrap());
        assert!(read.take(&last).is_err());
    }

    fn scenario(
        path: &str,
        checkout: &str,
        replies: Vec<Result<Value, String>>,
    ) -> (
        Result<(String, String, Vec<u8>), String>,
        Vec<(&'static str, Map<String, Value>)>,
    ) {
        let responses = Arc::new(Mutex::new(VecDeque::from(replies)));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let result = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(read_preview(
                Map::new(),
                path.to_owned(),
                checkout.to_owned(),
                {
                    let responses = responses.clone();
                    let calls = calls.clone();
                    move |method, params| {
                        calls.lock().unwrap().push((method, params));
                        let result = responses
                            .lock()
                            .unwrap()
                            .pop_front()
                            .expect("unexpected request");
                        async move {
                            result.map_err(|message| TransferError {
                                transport: message == "offline" || message == "timed out",
                                message,
                            })
                        }
                    }
                },
            ));
        assert!(responses.lock().unwrap().is_empty());
        let recorded = calls.lock().unwrap().clone();
        (result, recorded)
    }

    #[test]
    fn outside_preview_retries_with_resolved_checkout() {
        let mut outside = chunk(b"abcd", 4, 4, true, "application/pdf");
        outside["checkoutId"] = json!("");
        let (result, calls) = scenario("/tmp/outside.pdf", "unrelated", vec![Ok(outside)]);
        assert_eq!(result.unwrap().2, b"abcd");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1["expectedCheckoutId"], "");

        let (result, calls) = scenario(
            "/tmp/link.pdf",
            "unrelated",
            vec![
                Err("checkout mismatch".into()),
                Ok(json!({"checkoutId":"checkout"})),
                Ok(chunk(b"abcd", 4, 4, true, "application/pdf")),
            ],
        );
        assert_eq!(result.unwrap().2, b"abcd");
        assert_eq!(
            calls.iter().map(|c| c.0).collect::<Vec<_>>(),
            [
                "ReadWorkspaceImage",
                "ReadWorkspaceFile",
                "ReadWorkspaceImage"
            ]
        );
        assert_eq!(calls[0].1["expectedCheckoutId"], "");
        assert_eq!(calls[2].1["expectedCheckoutId"], "checkout");
        assert_eq!(calls[2].1["path"], "/tmp/link.pdf");

        let (result, calls) = scenario(
            "/tmp/missing.pdf",
            "",
            vec![Err("original".into()), Ok(json!({"checkoutId":""}))],
        );
        assert_eq!(result.unwrap_err(), "original");
        assert_eq!(calls.len(), 2);

        for error in ["offline", "timed out"] {
            let (result, calls) = scenario("/tmp/link.pdf", "", vec![Err(error.into())]);
            assert_eq!(result.unwrap_err(), error);
            assert_eq!(calls.len(), 1, "transport errors must not trigger a probe");
        }
    }

    #[test]
    fn relative_preview_probes_checkout_and_keeps_chunk_identity() {
        let (result, calls) = scenario(
            "doc.pdf",
            "",
            vec![
                Ok(json!({"checkoutId":"checkout"})),
                Ok(chunk(b"ab", 2, 4, false, "application/pdf")),
                Ok(chunk(b"cd", 4, 4, true, "application/pdf")),
            ],
        );
        assert_eq!(result.unwrap().2, b"abcd");
        assert_eq!(calls[0].0, "ReadWorkspaceFile");
        assert_eq!(calls[1].1["expectedCheckoutId"], "checkout");
        assert_eq!(calls[2].1["offset"], 2);
        assert_eq!(calls[2].1["expectedContentHash"], "hash");
    }
}
