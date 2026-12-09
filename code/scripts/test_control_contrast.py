"""Regression checks for Titora's desktop control colors in both shipped themes."""
import json
from pathlib import Path
import unittest


def luminance(color):
    rgb = [int(color[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    linear = [v / 12.92 if v <= .04045 else ((v + .055) / 1.055) ** 2.4 for v in rgb]
    return sum(v * weight for v, weight in zip(linear, (.2126, .7152, .0722)))


def contrast(a, b):
    lo, hi = sorted((luminance(a), luminance(b)))
    return (hi + .05) / (lo + .05)


class DesktopControlContrast(unittest.TestCase):
    def test_shipped_state_pairs(self):
        path = Path(__file__).resolve().parents[1] / "packaging/assets/titora-themes.json"
        themes = json.loads(path.read_text())
        self.assertEqual({theme["mode"] for theme in themes}, {"light", "dark"})
        pairs = {
            "primary.foreground": ["primary.background", "primary.hover.background", "primary.active.background"],
            "secondary.foreground": ["secondary.background", "secondary.hover.background", "secondary.active.background"],
            "muted.foreground": ["background", "muted.background", "sidebar.background"],
            "foreground": ["background", "list.hover.background", "list.active.background", "table.hover.background", "table.active.background"],
            "accent.foreground": ["accent.background"],
            "popover.foreground": ["popover.background"],
        }
        for theme in themes:
            colors = theme["colors"]
            for ink, surfaces in pairs.items():
                for surface in surfaces:
                    with self.subTest(theme=theme["mode"], foreground=ink, background=surface):
                        self.assertGreaterEqual(contrast(colors[ink], colors[surface]), 4.5)
            for edge in ("ring", "input.border"):
                for surface in ("background", "secondary.background", "sidebar.background"):
                    with self.subTest(theme=theme["mode"], edge=edge, surface=surface):
                        self.assertGreaterEqual(contrast(colors[edge], colors[surface]), 3)
            for prefix in ("primary", "secondary"):
                self.assertEqual(len({colors[f"{prefix}.{s}background"] for s in ("", "hover.", "active.")}), 3)
