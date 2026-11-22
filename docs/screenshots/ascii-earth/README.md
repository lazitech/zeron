# ASCII Earth native captures

These are captures of the real `ascii-earth-fixture` GPUI window, using an
isolated profile with dummy sidebar sessions. They are not HTML mockups.

- `dark.png`: Tokyo Night, rotating globe, successful live cloud download/cache.
- `light.png`: Tokyo Night Light with reduced motion enabled.
- `compact.png`: a 760×600 window with the globe above the input/selectors.

Captured on Linux on 2026-11-02 with Xvfb and Mesa's
`VK_LAYER_MESA_screenshot`. Xvfb needs initial configure/focus events; a plain
X11 screenshot can be black with the software Vulkan presentation path. The
Mesa layer captures the actual rendered swapchain frames instead.

The native check repeatedly resized each window while it rendered. It caught
an atlas lifetime error that GPUI's test atlas cannot reproduce: deleting an
outgoing image at asynchronous render completion could leave the active scene
referencing a removed texture. The canvas now acknowledges the replacement
paint before releasing that image, and the producer waits for the acknowledgement.
The slow-painter unit test checks that the producer cannot outrun its consumer.

See [feature and fixture instructions](../../development/ascii-earth.md).
