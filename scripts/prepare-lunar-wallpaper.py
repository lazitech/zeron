#!/usr/bin/env python3
"""Prepare a full-frame lunar wallpaper, or the legacy lower-half composition.

NASA source: https://svs.gsfc.nasa.gov/4221/
Image credit: NASA/GSFC/ASU/SVS.
"""

import argparse
from pathlib import Path

from PIL import Image, ImageDraw, ImageOps


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="Source image, such as the NASA TIFF")
    parser.add_argument("output", type=Path, help="Output JPEG or PNG path")
    parser.add_argument(
        "--mode",
        choices=("full-frame", "lower-half"),
        help="Composition (JPEG defaults to full-frame; legacy PNG defaults to lower-half)",
    )
    parser.add_argument("--width", type=int, help="Output width in pixels")
    parser.add_argument("--height", type=int, help="Output height in pixels")
    parser.add_argument("--fade", type=int, help="Lower-half alpha fade height in pixels")
    parser.add_argument("--quality", type=int, default=95, help="JPEG quality (1-100)")
    args = parser.parse_args()

    # Earlier versions always wrote a transparent PNG. Keep those calls intact
    # while making JPEG the default for new, full-frame wallpapers.
    mode = args.mode or (
        "lower-half" if args.fade is not None or args.output.suffix.lower() == ".png"
        else "full-frame"
    )
    if not 1 <= args.quality <= 100:
        parser.error("quality must be between 1 and 100")
    if mode == "full-frame" and args.fade is not None:
        parser.error("fade is only available in lower-half mode")
    if mode == "full-frame" and args.output.suffix.lower() not in {".jpg", ".jpeg", ".png"}:
        parser.error("full-frame output must use a .jpg, .jpeg, or .png extension")

    with Image.open(args.source) as source:
        if mode == "full-frame":
            source = ImageOps.exif_transpose(source)
            if args.width is None and args.height is None:
                scale = min(source.width // 16, source.height // 9)
                width, height = 16 * scale, 9 * scale
            elif args.width is None:
                height = args.height
                width = height * 16 // 9
            elif args.height is None:
                width = args.width
                height = width * 9 // 16
            else:
                width, height = args.width, args.height
            photo_height = height
            centering = (0.5, 0.5)
        else:
            width = 7680 if args.width is None else args.width
            height = 4320 if args.height is None else args.height
            photo_height = height // 2
            centering = (0.5, 0.54)

        if width < 1 or height < 1 or photo_height < 1:
            parser.error("width and height must be positive; lower-half height must be at least 2")
        if width > source.width or photo_height > source.height:
            parser.error("requested size would upscale the source image")
        photo = ImageOps.fit(
            source,
            (width, photo_height),
            method=Image.Resampling.LANCZOS,
            centering=centering,
        )

    if mode == "full-frame":
        photo = photo.convert("RGB")
        if args.output.suffix.lower() == ".png":
            photo.save(args.output, format="PNG", optimize=True)
        else:
            photo.save(
                args.output, format="JPEG", quality=args.quality,
                subsampling=0, optimize=True, progressive=True,
            )
        return

    fade = 360 if args.fade is None else args.fade
    if not 0 <= fade <= photo_height:
        parser.error("fade must be between 0 and half the output height")
    photo = photo.convert("RGBA")
    alpha = Image.new("L", photo.size, 255)
    draw = ImageDraw.Draw(alpha)
    for y in range(fade):
        progress = y / max(fade - 1, 1)
        smooth = progress * progress * (3.0 - 2.0 * progress)
        draw.line((0, y, width - 1, y), fill=round(255 * smooth))
    photo.putalpha(alpha)

    output = Image.new("RGBA", (width, height), (0, 0, 0, 0))
    output.paste(photo, (0, height - photo_height))
    output.save(args.output, format="PNG", optimize=True)


if __name__ == "__main__":
    main()
