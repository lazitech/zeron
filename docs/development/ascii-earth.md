# ASCII Earth homepage

Appearance → New chat → **ASCII Earth** replaces the homepage
wallpaper with a slowly rotating character globe. Switching it off restores the
existing image and its framing/effect settings. The globe is decorative, stays
above the input, and fades away when a session opens. Light and dark themes use
different ink brightness. Reduce motion stops rotation; the existing background
animation preference also applies.

The land and ocean are NASA Blue Marble imagery. Clouds come from
[Live Cloud Maps](https://github.com/matteason/live-cloud-maps), which combines
EUMETSAT satellite observations into a global map approximately every three
hours. **Live cloud updates** fetches the 1024×512 composite at most once per
three hours while the homepage is active. Failed requests retain the last valid
image and retry after 15 minutes. Rotation is a 120-second viewing animation;
it does not represent the Earth's physical rotation or simulated weather.

The image and retrieval timestamp are stored atomically in the device-local
`cache/ascii-earth.json`. A bundled snapshot works before the first request or
without a network connection. The settings report retrieval time rather than
claiming an observation time that the provider does not supply. Attribution:
**Contains modified EUMETSAT data**. See
[the asset notes](../../apps/zgx/assets/earth/README.md).

The zgx host in `apps/zgx/src/ascii_earth.rs` restores and decodes the map,
fetches clouds, and renders off the UI thread. There is one raster job and one
cloud request in flight. Cloud retrieval does not hold the rendering mutex or
pause rotation. Luau requests frames at most every 100 ms, skips ticks while a
request is pending, and replaces one `host:ascii-earth` image in place. The host
also enforces the frame limit. Leaving home, hiding the window, or changing the
choice invalidates pending frame publication. An already-started cloud request
may finish and save its valid result for the next visit.

Appearance keeps ASCII Earth off by default. The photograph, framing and effect
remain stored while Earth is enabled; choosing a wallpaper disables Earth.
The homepage background fits above the composer and fades when a session opens.
Reduced motion holds the current phase, with a single deadline timer for the
next cloud refresh or retry. Settings reads retrieval metadata without starting
network work. Script reloads restart interrupted frame requests, including
still/offline mode.

Offline verification (activate `zeron-dev`, set the card's shim PATH and
`CARGO_INCREMENTAL=0`, leave `CARGO_TARGET_DIR` unset):

```sh
cd apps/zgx
cargo test --locked -j 8 --bin zeron-zgx ascii_earth -- --nocapture
cargo test --locked -j 8 --test ascii_earth_reload
LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8 LANGUAGE=en \
  ~/.local/share/zgx-cli/bin/zgx test ui "ASCII Earth"
```

The renderer retains the old character grid, glyphs, projection and ink. A
frozen raster from `personal-gpui-ui-final` is compiled only for comparison tests.
The interleaved 30-frame CPU measurement in this worktree's unoptimized test
profile was **2.667 ms/frame** for zgx versus **15.261 ms/frame** for the GPUI
reference including its required RGBA-to-BGRA conversion (640×640). Every pair
also checks exact raster equality before conversion. These numbers measure CPU
frame generation, not GPU presentation, and the test prints fresh measurements
without a machine-dependent timing assertion.

The GPUI fixture remains available historically at
`personal-gpui-ui-final:crates/ui/examples/ascii-earth-fixture.rs`.
