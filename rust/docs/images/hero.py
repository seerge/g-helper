"""Replaces the two windows in hero.png with panel.png and fans.png."""

from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

here = Path(__file__).parent
FANS, PANEL = (905, 60), (760, 196)
EDGE = (86, 91, 112)

hero = Image.open(here / "hero.png").convert("RGB")


def rounded(box, shade=255):
    """A mask with smooth corners: drawn four times as large, then reduced."""
    mask = Image.new("L", (hero.width * 4, hero.height * 4))
    ImageDraw.Draw(mask).rounded_rectangle([side * 4 for side in box], 48, fill=shade)
    return mask.resize(hero.size, Image.LANCZOS)


def place(name, corner, height):
    """The window at `corner`, with a border of one pixel. Returns its place."""
    window = Image.open(here / name).convert("RGB")
    window = window.resize((window.width * height // window.height, height), Image.LANCZOS)
    left, top = corner
    right, bottom = left + window.width, top + window.height
    hero.paste(EDGE, (0, 0), rounded((left - 1, top - 1, right + 1, bottom + 1)))
    picture = hero.copy()
    picture.paste(window, corner)
    hero.paste(picture, (0, 0), rounded((left, top, right, bottom)))
    return left, top, right, bottom


# The shadow of the panel falls on the fan window. The one on the background is already there.
left, top, right, bottom = place("fans.png", FANS, 703)
panel = Image.open(here / "panel.png")
width = panel.width * 663 // panel.height
shadow = rounded((PANEL[0], PANEL[1] + 40, PANEL[0] + width, PANEL[1] + 703), 153).filter(ImageFilter.GaussianBlur(40))
black = Image.composite(Image.new("RGB", hero.size), hero, shadow)
hero.paste(black, (0, 0), rounded((left - 1, top - 1, right + 1, bottom + 1)))
place("panel.png", PANEL, 663)
hero.save(here / "hero.png")
