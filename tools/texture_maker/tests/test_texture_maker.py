"""Tests of the texture maker: uv run --project tools python -m unittest discover -s tools

The answers are fed in and the window left out: nothing opens.
"""

import contextlib
import io
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import numpy as np
from PIL import Image

from texture_maker import app, files
from texture_maker import picture as work

LISTED = "# How many units.\r\ngrass: grass, 32\r\nstone: rock/grey, 32   # mine\r\ndeep_stone: deep_stone, 32\r\n"
SETTINGS = {"square": 300, "resolution": 128, "units": 64.0, "soften": 0.5, "darker": 0.5, "cooler": 0.7, "picture": None, "height": None}


def rock(width=400, height=400):
    """Grain, a tone that drifts so that its edges don't meet, and two cracks."""
    y, x = np.mgrid[:height, :width]
    grain = work.blurred(np.random.default_rng(1).random((height, width)), 2)
    out = 0.45 + 0.2 * x / width + 0.5 * (grain - 0.5)
    out[np.abs(x - 0.7 * y - 30) < 3] -= 0.3
    out[np.abs(x + y - 420) < 2] -= 0.3
    return Image.fromarray(np.clip(out[..., None] * np.array([255, 245, 230]), 0, 255).astype(np.uint8))


class Work(unittest.TestCase):
    def make(self, **recipe):
        return [np.asarray(p) for p in work.make(rock(), None, (10, 20), 300, work.Recipe(128, **recipe))]

    def edges(self, texels):
        """The mean step over the edge as a share of the largest inside, the worse of both ways."""
        v = texels.astype(float)
        return max(np.abs(a[0] - a[-1]).mean() / max(np.abs(p - q).mean() for p, q in zip(a, a[1:])) for a in (v, v.swapaxes(0, 1)))

    def test_the_edges_meet(self):
        for calm in (0.0, 0.5, 1.0):
            for texels in self.make(calm=calm):
                self.assertLessEqual(self.edges(texels), 1.05, f"calm {calm}")
        self.assertGreater(self.edges(self.make(calm=0.0, meet=False)[0]), 1.2, "the test's picture doesn't show a seam")

    def test_the_same_input_gives_the_same_output(self):
        for a, b in zip(self.make(), self.make()):
            self.assertTrue((a == b).all())

    def test_cracks_go(self):
        self.assertGreater(self.make()[0].min(), self.make(calm=0.0)[0].min() + 20)

    def test_calm_squares_stay_inside_and_off_a_stain(self):
        for width, height in [(512, 512), (400, 1000), (1300, 700), (101, 100), (38, 38)]:
            picture = rock(width, height)
            for side in (32, work.largest(picture)):
                for x, y in work.calmest(picture, side):
                    self.assertTrue(x >= 0 and y >= 0 and x + work.whole(side) <= width and y + work.whole(side) <= height, (width, height, x, y, side))
        texels = np.array(rock(1100, 1100))
        texels[:, 500:520] = 0
        x, _ = work.calmest(Image.fromarray(texels), 300)[0]
        self.assertTrue(x + 360 <= 504 or x >= 516, x)

    def test_a_flat_picture_and_a_height_of_16_bits(self):
        colour, height = (np.asarray(p) for p in work.make(Image.new("RGB", (200, 200), (90, 90, 90)), None, (0, 0), 100, work.Recipe(64)))
        self.assertTrue((colour == 90).all() and height.min() == height.max())
        deep = Image.fromarray(np.arange(200 * 200, dtype=np.uint16).reshape(200, 200))
        self.assertAlmostEqual(work.floats(deep)[-1, -1, 0], 39999 / 65535)


class Session(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.root = Path(held.name)
        self.terrain = self.root / "assets/textures/terrain"
        (self.terrain / "mine").mkdir(parents=True)
        (self.terrain / "mine/colour.jpg").write_bytes(b"theirs")
        (self.terrain / "materials.yaml").write_bytes(LISTED.encode())
        self.picture = self.root / "my rock_diff_4k.png"
        rock().save(self.picture)
        self.before = self.there()

    def there(self):
        return {p.relative_to(self.terrain).as_posix(): p.read_bytes() for p in self.terrain.rglob("*") if p.is_file()}

    def answer(self, *answers):
        """Runs it on these answers, all of them; gives what was asked and said."""
        out, left = io.StringIO(), iter(answers)

        def ask(question):
            print(question)
            answer = next(left, None)
            if answer is None:
                self.fail("asked for more than the test answers:\n" + out.getvalue())
            if answer is KeyboardInterrupt:
                raise KeyboardInterrupt
            return answer

        with mock.patch("builtins.input", ask), mock.patch.object(app, "window", lambda _: contextlib.nullcontext()), contextlib.redirect_stdout(out):
            app.session(SETTINGS, None, self.root)
        self.assertEqual(list(left), [], "not asked for")
        return out.getvalue()

    # Picture (as dragged into PowerShell), no height, a corner of one's own, the defaults for the rest.
    def start(self):
        return [f"& '{self.picture}'", "", "n", "10", "20", "", "", ""]

    def test_no_saves_nothing(self):
        self.answer(*self.start(), "n", "n")
        self.answer(*self.start(), "y", "", "n")
        self.assertEqual(self.there(), self.before)

    def test_again_starts_from_the_earlier_answers(self):
        said = self.answer(*self.start(), "n", "", "", "", "", "", "", "", "n", "n")
        self.assertIn("from the left, 0 to 40 [10]", said)
        self.assertIn("from the top, 0 to 40 [20]", said)

    def test_a_corner_outside_is_asked_again(self):
        said = self.answer(f'"{self.picture}"', "", "n", "41", "-1", "x", "40", "20", "", "", "", "n", "n")
        self.assertEqual(said.count("is outside: a whole number from 0 to 40"), 3)

    def test_yes_saves_under_the_name_and_uses_it(self):
        self.answer(*self.start(), "y", "bad name", "../x", "marble", "y", "lava", "stone")
        now = self.there()
        self.assertEqual({k: v for k, v in now.items() if k in self.before and k != "materials.yaml"}, {"mine/colour.jpg": b"theirs"})
        self.assertEqual(set(now) - set(self.before), {"marble/colour.png", "marble/height.png"})
        self.assertEqual(now["materials.yaml"].decode(), LISTED.replace("rock/grey, 32", "marble, 64"))

    def test_a_material_is_left_alone_unless_asked_for(self):
        self.answer(*self.start(), "y", "marble", "")
        self.assertEqual(self.there()["materials.yaml"], LISTED.encode())

    def test_a_name_that_is_there_is_not_overwritten(self):
        said = self.answer(*self.start(), "y", "mine", "", "other", "")
        self.assertIn("Replace it? [y/N]", said)
        self.assertEqual(self.there()["mine/colour.jpg"], b"theirs")
        self.answer(*self.start(), "y", "mine", "y", "")
        self.assertEqual({k for k in self.there() if k.startswith("mine")}, {"mine/colour.png", "mine/height.png"})
        self.assertEqual((self.root / "data/textures-before/mine-1/colour.jpg").read_bytes(), b"theirs")

    def test_ctrl_c_leaves_nothing_half_saved(self):
        for answers in ([], [*self.start()], [*self.start(), "y"]):
            with self.assertRaises(KeyboardInterrupt):
                self.answer(*answers, KeyboardInterrupt)
        real, calls = files.os.rename, []

        def stopped(a, b):
            calls.append(b)
            if len(calls) == 2:  # the old one is away, the new one not there yet
                raise KeyboardInterrupt
            real(a, b)

        with mock.patch.object(files.os, "rename", stopped), self.assertRaises(KeyboardInterrupt):
            self.answer(*self.start(), "y", "mine", "y")
        self.assertEqual(self.there(), self.before)
        self.assertEqual([p.name for p in self.terrain.iterdir() if p.name.startswith(".")], [])

    def test_the_height_beside_is_offered(self):
        rock().convert("L").resize((200, 200)).save(self.root / "my rock_disp_4k.png")
        self.assertIn("my rock_disp_4k.png]", self.answer(*self.start(), "n", "n"))

    def test_a_file_that_is_no_picture_is_asked_again(self):
        said = self.answer(str(self.terrain / "mine/colour.jpg"), str(self.root / "none.png"), *self.start(), "n", "n")
        self.assertTrue("colour.jpg: cannot identify" in said and "none.png: " in said, said)


class Files(unittest.TestCase):
    def test_materials_yaml_of_another_encoding_is_said_and_left(self):
        with tempfile.TemporaryDirectory() as held:
            listing = Path(held) / "materials.yaml"
            listing.write_bytes(LISTED.encode("utf-16"))
            with self.assertRaisesRegex(work.Wrong, "isn't UTF-8 text.*stone: marble, 64"):
                files.use(Path(held), "stone", "marble", 64)
            self.assertEqual({p.name: p.read_bytes() for p in Path(held).iterdir()}, {"materials.yaml": LISTED.encode("utf-16")})

    def test_materials_yaml_keeps_its_comments_and_lines(self):
        self.assertEqual(files.with_material(LISTED, "stone", "marble", 64), LISTED.replace("rock/grey, 32", "marble, 64"))
        self.assertEqual(files.with_material(LISTED, "moss", "m", 2.5), LISTED + "moss: m, 2.5\n")

    def test_a_materials_table_keeps_its_other_values(self):
        for listed, expected in [
            ("stone:      { texture: old,    units: 32, tint: [1, 1, 1] } # mine\nsnow: snow\n", "stone:      { texture: marble,    units: 64, tint: [1, 1, 1] } # mine\nsnow: snow\n"),
            ("stone: { tint: [1, 1, 1] }\n", "stone: { texture: marble, units: 64, tint: [1, 1, 1] }\n"),
            ("deep_stone:\n  texture: old\nstone:\r\n  # mine\r\n  units: 32 # small\r\n  texture: old\r\nsnow:\r\n  units: 5\r\n", "deep_stone:\n  texture: old\nstone:\r\n  # mine\r\n  units: 64 # small\r\n  texture: marble\r\nsnow:\r\n  units: 5\r\n"),
            ("stone:\n  height: 0.2\nsnow: snow\n", "stone:\n  texture: marble\n  units: 64\n  height: 0.2\nsnow: snow\n"),
            ("stone:\n  - old\n  - 32\nsnow: snow\n", "stone: marble, 64\nsnow: snow\n"),
            ("stone:\n- old\n- 32\nsnow: snow\n", "stone: marble, 64\nsnow: snow\n"),
            ('stone: { texture: "a,b", units: 3 }\n', "stone: { texture: marble, units: 64 }\n"),
            ("stone: {\n  texture: old,\n  units: 3\n}\n", "stone: {\n  texture: marble,\n  units: 64\n}\n"),
            ("stone:\nsnow: snow\n", "stone: marble, 64\nsnow: snow\n"),
        ]:
            self.assertEqual(files.with_material(listed, "stone", "marble", 64), expected)

    def test_the_games_own_list_can_be_changed(self):
        listed = (Path(__file__).parents[3] / "assets/textures/terrain/materials.yaml").read_text(encoding="utf-8")
        for material in files.MATERIALS:
            now, before = files.with_material(listed, material, "mine", 7).splitlines(), listed.splitlines()
            changed = [n for n, b in zip(now, before) if n != b]
            self.assertEqual((len(now), len(changed)), (len(before), 1))
            self.assertRegex(changed[0], rf"^{material}: *{{ texture: mine, +units: 7, tint: \[1, 1, 1\]")

    def test_settings_say_which_one_is_wrong(self):
        own = Path(app.__file__).with_name("texture_maker.yaml")
        self.assertEqual(app.read_settings(own)["resolution"], 1024)
        with tempfile.TemporaryDirectory() as held:
            path = Path(held) / "s.yaml"
            for old, new, said in [("square: 1536", "square: big", "square: expected a whole number from 32"), ("units: 64", "units: 0", "units: expected"), ("soften: 0.5", "", "soften: expected a number from 0.1 to 1, found nothing"), ("cooler:", "colder:", "colder"), ("units: 64", "units: [", "s.yaml")]:
                path.write_text(own.read_text(encoding="utf-8").replace(old, new), encoding="utf-8")
                with self.assertRaisesRegex(work.Wrong, said):
                    app.read_settings(path)

