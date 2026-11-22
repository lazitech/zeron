# NASA lunar wallpaper native captures

The current homepage carries one continuous lunar photograph beneath the
navigation. Its title bar and sidebar reuse the composer's frosted material:
16px backdrop blur, theme tint, and subtle border. The two glass regions do
not overlap. These are real GPUI captures from isolated temporary profiles
with dummy sidebar sessions.

- `dark.png`: Tycho melt flow at 1180×900, matching the user's selected image.
- `bright.png`: bright Lassell D imagery with the same dark frosted material.
- `light.png`: Lassell D with the light theme and frosted navigation.
- `compact.png`: Tycho melt flow in a 760×600 window.
- `collapsed.png`: Tycho melt flow with the sidebar folded away.
- `uhd.png`: Tycho melt flow in a 3840×2160 window.
- `chat.png`: after entering a session, with homepage wallpaper and blur retired.
- `gallery.png`: Appearance settings with the six-image collection.
- `collection.jpg`: contact sheet of the six prepared NASA wallpapers.

`selected.png` retains an earlier gallery-selection check, before the current
chrome material. That check clicked the second thumbnail, verified its saved
source path, and returned to the homepage to check the selected image.

The captures use Xvfb and Mesa's Vulkan screenshot layer to read rendered
swapchain frames. Checks compare the photograph's crop and the chrome's
blurred backdrop against the real source. Bright and light-theme scenes,
compact and folded-sidebar layouts, and the no-wallpaper fallback are also
inspected visually.

See [the collection, official NASA credits, and preview instructions](../../development/lunar-wallpaper.md).
