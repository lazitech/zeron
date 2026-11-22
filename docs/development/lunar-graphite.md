# Lunar Graphite

Lunar Graphite is an original paired palette for the personal Zeron build.
Neutral graphite surfaces and silver text accompany the lunar wallpaper;
muted sea-glass accents identify actions and selection. The light variant
uses soft silver surfaces and a deeper green accent. Code, diff, status, and
terminal colors retain distinct semantic hues with restrained saturation.
Light frosted inputs use primary ink for their placeholders so a dark photo
behind the glass does not wash out the prompt.

| Role | Dark | Light |
| --- | --- | --- |
| Canvas | `#232527` | `#EFF0ED` |
| Shell | `#2A2C2E` | `#E3E6E2` |
| Raised surface | `#343739` | `#FFFFFF` |
| Primary text | `#F2F2EE` | `#111813` |
| Secondary text | `#C9CDC9` | `#4C5853` |
| Accent | `#A4C9BE` | `#326F60` |

The built-in family is `lunar-graphite`, with variants
`lunar-graphite-dark` and `lunar-graphite-light`. Both recommend frosted
surfaces and share the existing composer/navigation glass treatment.
Definitions live in `crates/theme/src/builtins.rs`; normal theme resolution
derives hover, selection, focus, caret, and button roles.

In **Settings → Appearance**, select **Lunar Graphite Dark** for **Dark theme**
and **Lunar Graphite Light** for **Light theme**. Set **Accent color** to
**Theme default** to use the authored accent. The existing theme catalog
remains available from the same controls.

The complete `zeron-theme` test suite and registry validation cover both
variants. Their primary text contrast against the canvas is 13.70:1 (dark)
and 15.77:1 (light). Native previews can use the lunar fixture:

```sh
ZERON_THEME_DARK=lunar-graphite-dark \
ZERON_THEME_LIGHT=lunar-graphite-light \
ZERON_LUNAR_WALLPAPER="$HOME/Pictures/Zeron-Wallpapers/NASA-Moon/04-tycho-melt-flow.jpg" \
  cargo run --locked -p zeron-ui --example lunar-wallpaper-fixture
```

Add `ZERON_PALETTE_LIGHT=1` for the light variant. The fixture uses an isolated
temporary profile. See [native previews](../screenshots/lunar-graphite/README.md).
