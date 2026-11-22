# Lunar Graphite native previews

These are real GPUI screenshots using the built-in Lunar Graphite dark/light
pair and isolated temporary profiles. The homepage uses the existing NASA
Tycho melt-flow wallpaper and composer-matched frosted navigation.

- `dark.png`: neutral silver text and sea-glass accents over lunar photography.
- `light.png`: the matching light palette with the same frosted surfaces.
- `appearance.png`: the settings page and wallpaper chooser in the new palette.
- `chat.png`: the conversation workspace with graphite canvas and neutral text.

The fixture profile confirms the selected `lunar-graphite-dark` and
`lunar-graphite-light` IDs. Native checks also exercise wallpaper selection
and the transition into a session. Captures use Xvfb and Mesa's Vulkan
screenshot layer.
The final light preview checks placeholder ink against the actual frosted
backdrop; sampled nominal contrast is at least 4.56:1 in that capture.

See [palette definitions and setup](../../development/lunar-graphite.md).
