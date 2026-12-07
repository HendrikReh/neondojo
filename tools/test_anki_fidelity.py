from contextlib import closing
from importlib.metadata import PackageNotFoundError, version
import json
import os
import sqlite3
import subprocess
from pathlib import Path
import tempfile
import unittest
import wave
from zipfile import ZipFile

from anki_fidelity import differences, library_faces, snapshot, summary, text_hash


ROOT = Path(__file__).resolve().parents[1]
try:
    ANKI_VERSION = version("anki")
except PackageNotFoundError:
    ANKI_VERSION = None


def make_packages(root):
    """Export original study material using the pinned Anki reference implementation."""
    from anki.collection import Collection, ExportAnkiPackageOptions
    from anki.lang import set_lang

    set_lang("en")
    with closing(Collection(str(root / "collection.anki2"))) as col:
        media = Path(col.media.dir())
        with wave.open(str(media / "roll.wav"), "wb") as audio:
            audio.setparams((1, 1, 8000, 0, "NONE", "not compressed"))
            audio.writeframes(bytes([128]) * 80)
        (media / "point.svg").write_text(
            '<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">'
            '<rect width="32" height="32"/></svg>', encoding="utf-8"
        )
        deck = col.decks.id("Study::Generated")
        note = col.new_note(col.models.by_name("Cloze"))
        note["Text"] = "{{c1::Two}} dice have {{c2::36}} ordered outcomes. [sound:roll.wav]"
        note.tags = ["Dice::Counting"]
        col.add_note(note, deck)
        card = note.cards()[0]
        card.start_timer()
        col.sched.answerCard(card, 4)
        col.set_user_flag_for_cards(3, [card.id])

        mask = col.new_note(col.models.by_name("Image Occlusion"))
        mask["Image"] = '<img src="point.svg">'
        mask["Occlusion"] = "{{c1::image-occlusion:rect:left=.1:top=.1:width=.4:height=.4}}"
        mask["Header"] = "Find the covered point"
        col.add_note(mask, deck)
        for legacy, name in [(True, "v2.apkg"), (False, "modern.apkg")]:
            col.export_anki_package(
                out_path=str(root / name), limit=None,
                options=ExportAnkiPackageOptions(
                    with_scheduling=True, with_deck_configs=True, with_media=True, legacy=legacy,
                ),
            )
        col.export_collection_package(str(root / "modern.colpkg"), include_media=True, legacy=False)

    # Old schema-11 packages contain just collection.anki2 and a JSON media map.
    with ZipFile(root / "v2.apkg") as source, ZipFile(root / "v1.apkg", "w") as legacy:
        for name in source.namelist():
            if name not in ("collection.anki2", "meta"):
                dest = "collection.anki2" if name == "collection.anki21" else name
                legacy.writestr(dest, source.read(name))


def check_native_notes(package, reference, *, rendered=False, playback=False):
    executable = os.environ.get("NEONDOJO_ANKI_FIDELITY")
    if executable:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "reference.json"
            path.write_text(json.dumps(reference), encoding="utf-8")
            mode = "--playback" if playback else "--rendered" if rendered else "--notes-only"
            subprocess.run([executable, mode, package, path], check=True,
                           env={**os.environ, "NEONDOJO_ANKI_PYTHON": str(path.parent / "no-anki")})


class ComparisonTests(unittest.TestCase):
    def test_equal_counts_cannot_hide_changes(self):
        expected = {"notes": {"A": "one"}, "faces": {"B": {"back": text_hash("abc ")}}}
        actual = {"notes": {"C": "one"}, "faces": {"B": {"back": text_hash("abc")}}}
        self.assertEqual(list(differences(expected, actual)), [
            'changed ["faces", "B", "back"]', 'missing ["notes", "A"]',
            'unexpected ["notes", "C"]',
        ])

    def test_library_comparison_checks_membership_and_scopes_media_to_package(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "library.sqlite"
            with closing(sqlite3.connect(path)) as db:
                db.executescript("""
                    CREATE TABLE learning_cards(id, signature, tags);
                    CREATE TABLE anki_card_notes(card_id, audio);
                    CREATE TABLE anki_card_faces(card_id, package, template_number, front, back, css);
                    CREATE TABLE decks(id, name);
                    CREATE TABLE deck_cards(card_id, deck_id);
                    CREATE TABLE anki_media(package, name, content);
                    INSERT INTO learning_cards VALUES(1, 'anki:g:1', '["tag"]');
                    INSERT INTO anki_card_faces VALUES(1, 'abc', 1, 'Front', 'Back', '');
                    INSERT INTO decks VALUES(1, 'Parent::Child'), (2, 'Other');
                    INSERT INTO deck_cards VALUES(1, 1), (1, 2);
                    INSERT INTO anki_media VALUES('abc', 'a', x'61'), ('another', 'b', x'62');
                """)
            data = library_faces(path, "abc")
            self.assertEqual(data["faces"], {"anki:g:1": {
                "front": text_hash("Front"), "back": text_hash("Back"), "css": text_hash(""),
                "template_number": 1, "tags": ["tag"], "decks": ["Other", "Parent::Child"],
                "front_audio": [], "back_audio": [],
            }})
            self.assertEqual(data["media"], {"a": text_hash("a")})


@unittest.skipUnless(ANKI_VERSION, "requires the optional Anki reference interpreter")
class ReferenceTests(unittest.TestCase):
    def test_all_generations_and_learning_progress(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            make_packages(root)
            for name, generation in (
                ("v1.apkg", "collection.anki2"), ("v2.apkg", "collection.anki21"),
                ("modern.apkg", "collection.anki21b"), ("modern.colpkg", "collection.anki21b"),
            ):
                with self.subTest(package=name):
                    data = snapshot(root / name)
                    check_native_notes(root / name, data)
                    self.assertEqual(data["generation"], generation)
                    self.assertEqual(len(data["notes"]), 2)
                    self.assertEqual(len(data["cards"]), 3)
                    self.assertEqual(len(data["revlog"]), 1)
                    self.assertEqual(set(data["media"]), {"point.svg", "roll.wav"})
                    self.assertEqual(sum(f["front_audio"] == [{"filename": "roll.wav"}]
                                         for f in data["faces"].values()), 2)
                    self.assertEqual(len(set(f["front"] for f in data["faces"].values())), 3)
                    self.assertTrue(any(row["queue"] == 2 and row["reps"] == 1 and row["flags"] == 3
                                        for row in data["cards"].values()))

    @unittest.skipUnless(os.environ.get("NEONDOJO_ANKI_FIDELITY"), "requires built SQLite import verifier")
    def test_typed_and_cloze_faces_after_desktop_import(self):
        from anki.collection import Collection, ExportAnkiPackageOptions
        from anki.lang import set_lang

        set_lang("en")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            packages = [(root / "typed-modern.apkg", False), (root / "typed-v2.apkg", True)]
            with closing(Collection(str(root / "collection.anki2"))) as col:
                model = col.models.by_name("Basic (and reversed card)")
                model["tmpls"][0]["qfmt"] = "{{#Back}}{{Front}} {{type:Back}}{{/Back}}"
                model["tmpls"][0]["afmt"] = "{{FrontSide}} / {{text:Back}}"
                col.models.save(model)
                note = col.new_note(model)
                (Path(col.media.dir()) / "point.png").write_bytes(
                    bytes.fromhex("89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c489"
                                  "0000000b49444154789c636000020000050001a5f645400000000049454e44ae426082"))
                note["Front"] = '<b>Point 6</b> <img src="point.png">'
                note["Back"] = "<b>Cube &amp; score</b>"
                note.tags = ["MixedCase::A,B"]
                col.add_note(note, col.decks.id("Model"))
                cloze = col.models.by_name("Cloze")
                cloze["tmpls"][0]["qfmt"] = "{{#c1}}First: {{/c1}}{{cloze:Text}} {{type:cloze:Text}}"
                cloze["tmpls"][0]["afmt"] = "{{FrontSide}} / {{cloze:Text}}"
                col.models.save(cloze)
                note = col.new_note(cloze)
                note["Text"] = "One {{c1::a &amp; b::hint}}, {{c1::c}}, {{c1::a &amp; b}} and {{c2::two}}."
                col.add_note(note, col.decks.id("Model::Cloze"))
                for package, legacy in packages:
                    col.export_anki_package(out_path=str(package), limit=None,
                                            options=ExportAnkiPackageOptions(with_media=True, legacy=legacy))
            for package, legacy in packages:
                with self.subTest(package=package.name):
                    reference = snapshot(package)
                    self.assertEqual(len(reference["faces"]), 4)
                    self.assertIn("point.png", reference["media"])
                    typed = next(key for key, face in reference["faces"].items()
                                 if face["decks"] == ["Model"] and key.endswith(":1"))
                    for side in ("front", "back"):
                        self.assertNotEqual(reference["faces"][typed][side], reference["reviewer"][typed][side])
                    self.assertTrue(reference["source"]["legacy" if legacy else "configs"])
                    check_native_notes(package, reference, rendered=True)

    @unittest.skipUnless(os.environ.get("NEONDOJO_ANKI_FIDELITY"), "requires built SQLite import verifier")
    def test_webkit_plays_ankis_side_specific_audio(self):
        from anki.collection import Collection, ExportAnkiPackageOptions
        from anki.lang import set_lang

        set_lang("en")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            packages = [(root / "audio-modern.apkg", False), (root / "audio-v2.apkg", True)]
            with closing(Collection(str(root / "collection.anki2"))) as col:
                media = Path(col.media.dir())
                with wave.open(str(media / "roll one.wav"), "wb") as clip:
                    clip.setparams((1, 1, 8000, 0, "NONE", "not compressed"))
                    clip.writeframes(bytes([128]) * 800)
                # Five silent MPEG-1 Layer III frames at 128 kb/s, 44.1 kHz.
                (media / "cube & take.mp3").write_bytes((bytes.fromhex("fffb90c0") + bytes(413)) * 5)
                model = col.models.by_name("Basic")
                model["tmpls"][0]["afmt"] = "{{FrontSide}} / {{Back}}{{#Repeat}} / {{Front}}{{/Repeat}}"
                col.models.add_field(model, col.models.new_field("Repeat"))
                col.models.save(model)
                for fields in [
                    ["Roll [sound:roll one.wav][sound:roll one.wav]", "Cube [sound:cube &amp; take.mp3]", "yes"],
                    ["Question [sound:roll one.wav]", "Silent reveal", ""],
                    ["Silent question", "Answer [sound:cube &amp; take.mp3]", ""],
                ]:
                    note = col.new_note(model)
                    note.fields = fields
                    col.add_note(note, col.decks.id("Playback"))
                cloze = col.new_note(col.models.by_name("Cloze"))
                cloze["Text"] = "{{c1::Cube [sound:cube &amp; take.mp3]}} [sound:roll one.wav]"
                col.add_note(cloze, col.decks.id("Playback"))
                for package, legacy in packages:
                    col.export_anki_package(out_path=str(package), limit=None,
                                            options=ExportAnkiPackageOptions(with_media=True, legacy=legacy))
            for package, _ in packages:
                with self.subTest(package=package.name):
                    reference = snapshot(package)
                    queues = {tuple(tuple(tag["filename"] for tag in face[key])
                                    for key in ("front_audio", "back_audio"))
                              for face in reference["faces"].values()}
                    wav, mp3 = "roll one.wav", "cube & take.mp3"
                    self.assertEqual(queues, {((wav, wav), (mp3, wav, wav)), ((wav,), ()), ((), (mp3,)), ((wav,), (mp3, wav))})
                    check_native_notes(package, reference, playback=True)

    def test_local_reference_corpus(self):
        baseline = json.loads((ROOT / "tests/fixtures/anki-reference.json").read_text())
        folder = Path(os.environ.get("NEONDOJO_ANKI_CORPUS", ROOT / "assets/anki decks"))
        for name, expected in baseline.items():
            with self.subTest(package=name):
                package = folder / name
                if not package.is_file():
                    self.skipTest(f"local reference package absent: {name}")
                self.assertEqual(ANKI_VERSION, "25.9.4", "use the pinned Anki reference interpreter")
                reference = snapshot(package)
                self.assertEqual(summary(reference), expected)
                check_native_notes(package, reference, rendered=True)
