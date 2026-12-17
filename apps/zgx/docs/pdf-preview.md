# PDF previews in zgx

The default files page opens PDFs through `files.pdf_open`. The host reads
`ReadWorkspaceImage` chunks, checking the checkout, content hash, size and
offsets throughout the transfer. PDFs keep the engine's 32 MiB limit; images
keep their 8 MiB workspace limit. Absolute links first use an empty checkout,
then retry with the checkout resolved by `ReadWorkspaceFile` on a request
failure, as the previous desktop client did. Transport failures return directly.

`apps/zgx/src/pdf/` ports the disposable renderer from
`personal-gpui-ui-final`. The executable handles `--pdf-render-worker` before
any window, engine or normal startup work. The child applies a 1 GiB memory
limit (Linux `RLIMIT_AS`) before accepting bytes. Workspace transfers have a
180 second deadline; child startup/parsing and page rasters each have a
30 second deadline, matching the previous preview. At most
two children live process-wide; the least recently used child is killed and
reaped before another starts. A document retains its bytes so an evicted child
can restart silently. Malformed input, panics, allocation failures and blocked
children become preview errors in the parent.

`src/pdf_preview.rs` runs all blocking work off the window thread. Its PNG LRU
charges twice the RGBA size (bitmap plus atlas) with a 64 MiB process-wide
budget. Cache directories live under the selected engine data directory's
`pdf-preview-cache/process-<pid>`. A file lease protects other running desktop
instances; abandoned directories are reclaimed on the next open. Closing a
document releases its renderer and cached page files.

`ui/screens/files/pdf.luau` uses a variable-height virtual list. Cumulative
aspect ratios reserve page heights before rasterization. Only the viewport
and one neighbouring row on either side request pages. Width and display/zoom
changes debounce for 150 ms; stale completions cannot overwrite current rows.
The host owns pending opens and completed sessions per window and requesting
view. Each new script calls `files.pdf_release_all` synchronously to invalidate
the previous generation, including actions that outlive their Lua callbacks.
Retained PDF slots reopen in the new generation. Late sessions are rejected
and closed by the host; tab closes, deletion, renames, workspace and checkout
switches release the old view's sessions and invalidate its pending reads.
Very large viewports reduce raster scale so each view's mounted pages share
an 8,388,608 pixel budget (64 MiB for bitmaps and atlas copies). The resolution
limit is stable while scrolling. zgx also bounds its unused image cache.
Common PDF errors and loading text use the English and Simplified Chinese
catalogs; unknown device errors retain their diagnostic text.

Rust tests in `src/pdf/`, `src/pdf_preview.rs` and `src/file_media.rs` cover
child limits, LRU restarts, timeouts, crashes, a generated PDF's exact raster
size and nonblank pixels, malformed/encrypted inputs, cache release, and
chunk/retry validation. `ui/tests/pdf_preview.test.luau` covers PDF routing,
errors, image routing, virtualization, pixel budgets, resize/scale changes,
reload recovery, deletion, workspace/checkout switches and late opens. The
Rust reload test exercises `ScriptHost::reload()` with a delayed host action.
Image cache writes use unique per-call temporary files and accept an equivalent
target installed by another writer; stale-file pruning runs once per process.
