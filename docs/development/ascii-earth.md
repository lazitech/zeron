# ASCII Earth homepage

Appearance → Material and background → **ASCII Earth** replaces the homepage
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
[the asset notes](../../crates/ui/assets/earth/README.md).

Raster generation runs off the UI thread with one job in flight, at up to ten
frames per second. The existing 15 Hz clock presents completed frames; outgoing
images are removed from GPUI's atlas only after the canvas has painted their
replacement. A producer waits for that acknowledgement, so hidden or slow
windows hold at most one unpainted frame. Leaving the homepage stops renewing
its animation lease and discards pending frames.

For an isolated native preview:

```sh
source /home/lazic/miniconda3/etc/profile.d/conda.sh
conda activate zeron-dev
cargo run --locked -p zeron-ui --example ascii-earth-fixture
```

`ZERON_PALETTE_LIGHT=1` selects light mode, `ZERON_EARTH_STILL=1` enables
reduced motion, and `ZERON_EARTH_COMPACT=1` uses a 760×600 window. The fixture
uses a temporary profile and never contacts a user's agent sessions. It is
offline by default; `ZERON_EARTH_LIVE=1` enables the production HTTP client and
cloud refreshes for manual verification.
