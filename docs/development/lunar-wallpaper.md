# NASA lunar wallpaper collection

The personal homepage uses opaque lunar photographs across the full window.
The sidebar and title bar share the homepage composer's frosted material:
16px backdrop blur, `composer_surface_bg()` tint, and the same subtle border.
Their regions do not overlap, so the top-left corner is not blurred or tinted
twice. The sidebar follows its animated width; a collapsed sidebar uses the
full title-bar surface without a second floating control background. Blur
strength follows wallpaper visibility and is unmounted when the photo leaves.
The wallpaper is shown on the new-session homepage; other views retain their
usual surfaces. ASCII Earth remains
available in Appearance as an optional alternative.

The device-local collection is `~/Pictures/Zeron-Wallpapers/NASA-Moon/`.
It contains six centered 16:9 crops, saved as JPEG without upscaling:

| Wallpaper | Resolution | Official source | Credit |
| --- | --- | --- | --- |
| Dionysius rim | 5760×3240 | [NASA SVS 4221](https://svs.gsfc.nasa.gov/4221/) | NASA/GSFC/ASU/SVS |
| Tycho sunrise | 5760×3240 | [NASA SVS 4220](https://svs.gsfc.nasa.gov/4220/) | NASA/GSFC/ASU/SVS |
| Tycho central peak | 5760×3240 | [NASA SVS 4220](https://svs.gsfc.nasa.gov/4220/) | NASA/GSFC/ASU/SVS |
| Tycho melt flow | 5760×3240 | [NASA SVS 4220](https://svs.gsfc.nasa.gov/4220/) | NASA/GSFC/ASU/SVS |
| Lassell D and Mare Nubium | 3840×2160 | [NASA Apollo 16, AS16-120-19237](https://images.nasa.gov/details/as16-120-19237) | NASA/Johnson Space Center |
| King crater | 3840×2160 | [NASA Apollo 16, AS16-122-19580](https://images.nasa.gov/details/as16-122-19580) | NASA/Johnson Space Center |

The first four are Lunar Reconnaissance Orbiter Camera images formatted by
NASA's Scientific Visualization Studio; the final two are Apollo 16 photographs.
`wallpapers.json` supplies gallery titles, credits,
and source links. `Originals/` contains the downloaded source images and
`sources.json`, which records direct download URLs and SHA-256 hashes for
both originals and prepared wallpapers. These files remain on this device and
are not part of the repository.

## Choose a wallpaper

1. Open **Settings → Appearance** and find **Wallpaper folder**. If necessary,
   select `~/Pictures/Zeron-Wallpapers/NASA-Moon/`.
2. In **Wallpaper library**, select a thumbnail. The active image has a check
   mark. Use the refresh control after adding or changing files in the folder.
3. Set **Background effect** to **None** to display the original photograph.
   Selecting a wallpaper turns off ASCII Earth; it can be re-enabled in the
   same Appearance section.

The library also accepts ordinary folders of supported images without a
manifest. Keep individual images within the 24 MiB import limit. The app
stores a managed copy of the selected file and caches small previews locally.
The original treatment retains up to 4096 pixels on the longest edge; filtered
treatments retain their existing 2048-pixel limit. Resolution is part of the
cache key so changing treatments cannot reuse a smaller source by accident.

## Prepare another image

With Pillow installed, produce the largest 16:9 full-frame JPEG that fits
inside the source without upscaling:

```sh
python3 scripts/prepare-lunar-wallpaper.py \
  "$HOME/Pictures/Zeron-Wallpapers/NASA-Moon/Originals/dionysius_wide.tif" \
  "$HOME/Pictures/Zeron-Wallpapers/NASA-Moon/my-moon.jpg"
```

Use `--width 3840 --height 2160` to request a specific output size and
`--quality 90` to reduce JPEG size if necessary. Explicit
`--mode full-frame` also supports opaque PNG output. For compatibility,
existing PNG invocations without `--mode`, or invocations using `--fade`,
still produce the previous transparent-top, lower-half PNG. That composition
can also be requested explicitly with `--mode lower-half`; its defaults are
7680×4320 with a 360-pixel fade.

For an isolated native preview, activate `zeron-dev` and run:

```sh
ZERON_LUNAR_WALLPAPER="$HOME/Pictures/Zeron-Wallpapers/NASA-Moon/01-dionysius.jpg" \
ZERON_WALLPAPER_FOLDER="$HOME/Pictures/Zeron-Wallpapers/NASA-Moon" \
  cargo run --locked -p zeron-ui --example lunar-wallpaper-fixture
```

Use `ZERON_LUNAR_COMPACT=1` for a 760×600 window, `ZERON_LUNAR_UHD=1` for
3840×2160, or `ZERON_PALETTE_LIGHT=1` for the light theme. The fixture uses
an isolated temporary profile and the real wallpaper installation/render path.
To open the gallery directly, also set `ZERON_LUNAR_GALLERY=1` and
`ZERON_OPEN_ROUTE=settings/appearance`.

Native captures are in [the screenshot directory](../screenshots/lunar-wallpaper/README.md).

## zgx implementation

The default zgx template uses `screens/settings/wallpaper_library.luau` for
the folder and gallery, backed by asynchronous actions in
`apps/zgx/src/wallpaper_library.rs`. Scans are bounded to 48 valid images;
malformed or unsupported manifests fall back to ordinary folder scanning.
Imports retain a managed source, while previews and 4096/2048-pixel render
copies live in the current engine profile's cache. Source identity, file size,
modification time and resolution form each cache key. Images are never enlarged.
Animated GIF and WebP images that fit the active treatment's limit retain their
animation; larger animated images use a bounded first-frame image. Filtered
effects may show a static frame if the renderer cannot animate that effect.

The homepage, selected-image thumbnail and adjustment preview share the same
bounded preparation result. Missing-image warnings use a background file-open
check, independently of decoding. The 24 MiB limit applies only to new imports;
existing managed wallpapers retain the prior 64 MiB source allowance, including
when migrating from the old app. A pending or failed render never falls back to
the full original.

`screens/shell/homepage_wallpaper.luau` draws the photograph behind the shell.
Its title strip spans the window and its sidebar starts below that strip,
following the sidebar's animated width. Both use the composer's fill and
border, with 16px backdrop blur (or its solid material when transparency is
disabled). Leaving home unmounts these glass surfaces immediately. Plugin
wallpapers retain their existing page rendering and effects.

A one-time migration reads only `ui-settings.json` in the current engine
profile. It preserves the old image, framing, source, folder and effect when
no zgx wallpaper has been selected, and skips an enabled ASCII Earth.
Staging builds never reach into the production profile to find this setting.

Host tests generate images in temporary directories. Luau fixtures generate
in-memory bitmaps and mock the host; `Wallpaper library:` and `Lunar wallpaper:`
are the focused UI test filters. These tests never scan the user's collection.
