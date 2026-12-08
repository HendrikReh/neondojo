from contextlib import closing
from importlib.metadata import PackageNotFoundError, version
import json
import os
import sqlite3
import subprocess
from pathlib import Path
import tempfile
import time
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
    from anki.collection import Collection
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
        export_reference_packages(root, col)


def make_preset_packages(root):
    from anki.collection import Collection
    from anki.lang import set_lang

    set_lang("en")
    with closing(Collection(str(root / "collection.anki2"))) as col:
        deck = col.decks.id("Study::Generated")
        shared = col.decks.add_config("Shared")
        shared["new"].update(perDay=37, delays=[0.5, 6, 43])
        shared["rev"]["perDay"] = 321
        shared["lapse"]["delays"] = [5, 21]
        shared["autoplay"] = False
        shared["desiredRetention"] = 0.93
        shared["extensionOption"] = {"intervals": [2, 9]}
        col.decks.update_config(shared)
        for did in [deck, col.decks.id("Study")]:
            col.decks.set_config_id_for_deck_dict(col.decks.get(did), shared["id"])
        slow = col.decks.add_config("Slow")
        slow["new"]["perDay"] = 3
        col.decks.update_config(slow)
        empty = col.decks.id("Empty")
        col.decks.set_config_id_for_deck_dict(col.decks.get(empty), slow["id"])
        col.decks.add_config("Unused")
        col.decks.new_filtered("Preview")
        note = col.new_note(col.models.by_name("Basic"))
        note["Front"], note["Back"] = "Cube value", "Two"
        col.add_note(note, deck)
        export_reference_packages(root, col)


REVIEW_SCENARIOS = [
    ("New budget", ["easy", "easy"], False),
    ("Review budget", ["good", "good"], False),
    ("Mixed budget", ["good", "easy"], False),
    ("Learning steps", ["hard", "good", "again", "good", "good", "good"], True),
    ("Relearning steps", ["again", "good", "good"], True),
]


def make_review_packages(root, fsrs):
    from anki.collection import Collection
    from anki.lang import set_lang

    set_lang("en")
    with closing(Collection(str(root / "collection.anki2"))) as col:
        col.set_config("fsrs", fsrs)
        col.set_config("collapseTime", 0)
        col.set_config("rollover", (time.localtime().tm_hour - 1) % 24)
        preset = col.decks.add_config("Review experiment")
        preset["new"].update(perDay=2, delays=[0.5, 6, 43], ints=[3, 8, 0], initialFactor=2100)
        preset["rev"].update(perDay=5, ease4=1.6, ivlFct=1.25, hardFactor=1.1, maxIvl=29)
        preset["lapse"].update(delays=[5, 21], minInt=2, mult=0.1)
        preset["desiredRetention"] = 0.94
        params = list(col._backend.get_deck_configs_for_update(1).defaults.config.fsrs_params_6)
        params[:4] = [0.35, 1.8, 4.1, 13.2]
        preset["fsrsParams6"] = params
        preset["newMix"] = 1  # new cards after reviews
        col.decks.update_config(preset)
        limited = col.decks.add_config("Review budget", clone_from=preset)
        limited["rev"]["perDay"] = 2
        col.decks.update_config(limited)
        last_review = int(time.time()) - 9 * 86400
        for deck_name, _, _ in REVIEW_SCENARIOS:
            did = col.decks.id(deck_name)
            options = limited if deck_name in ("Review budget", "Mixed budget") else preset
            col.decks.set_config_id_for_deck_dict(col.decks.get(did), options["id"])
            for index in range(4 if deck_name.endswith("budget") else 1):
                note = col.new_note(col.models.by_name("Basic"))
                note["Front"], note["Back"] = f"{deck_name} {index}", "Roll the dice"
                col.add_note(note, did)
                if deck_name in ("Review budget", "Relearning steps") or (deck_name == "Mixed budget" and index == 0):
                    cid = note.cards()[0].id
                    data = {"lrt": last_review}
                    if fsrs:
                        data.update(s=6.23, d=6.91)
                    col.db.execute("""UPDATE cards SET type=2,queue=2,due=?,ivl=9,reps=7,
                                      factor=2150,lapses=1,data=? WHERE id=?""",
                                   col.sched.today, json.dumps(data), cid)
                    col.db.execute("""INSERT INTO revlog VALUES(?,?,-1,3,9,4,2150,3800,1)""",
                                   (last_review * 1000) + col.db.scalar("SELECT count(*) FROM revlog"), cid)
        export_reference_packages(root, col)
    with closing(Collection(str(root / "collection.anki2"))) as col:
        col.export_collection_package(str(root / "legacy.colpkg"), include_media=True, legacy=True)


def export_reference_packages(root, col):
    from anki.collection import ExportAnkiPackageOptions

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


def check_native_import(package, reference, mode="--notes-only"):
    executable = os.environ.get("NEONDOJO_ANKI_FIDELITY")
    if executable:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "reference.json"
            path.write_text(json.dumps(reference), encoding="utf-8")
            env = {**os.environ, "NEONDOJO_ANKI_PYTHON": str(path.parent / "no-anki")}
            if mode == "--review":
                env["PATH"] = str(path.parent / "no-executables")
            subprocess.run([Path(executable).resolve(), mode, package, path], check=True, env=env)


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
    def test_xg2anki_decisions_and_local_alternatives(self):
        from anki.collection import Collection
        from anki.lang import set_lang

        set_lang("en")
        opening = "-b----E-C---eE---c-e----B-"
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with closing(Collection(str(root / "collection.anki2"))) as col:
                model = col.models.new("Backgammon Position [B]")
                for field in ("XGID", "XG2Anki Info", "Best Action", "Action Done", "Player's Name", "Opponent's Name"):
                    col.models.add_field(model, col.models.new_field(field))
                template = col.models.new_template("Position")
                template.update(qfmt="{{XGID}}", afmt="{{FrontSide}} / {{Best Action}}")
                col.models.add_template(model, template)
                col.models.add(model)
                for name, suffix, action in [
                    ("Checker best", ":0:0:1:31:2:4:0:7:8", "8/5 6/5"),
                    ("Checker alternative", ":0:0:1:31:0:0:3:0:8", "8/5 6/5"),
                    ("Cube response", ":1:-1:-1:00:0:1:0:7:8", "Redouble / Pass"),
                    ("Cube alternative", ":1:1:1:00:0:0:2:0:3", "No redouble / Take"),
                ]:
                    note = col.new_note(model)
                    note["XGID"], note["Best Action"] = "XGID=" + opening + suffix, action
                    note["XG2Anki Info"] = "Generated source context"
                    note["Player's Name"], note["Opponent's Name"] = "Bottom", "Top"
                    if name == "Cube response":
                        note.tags = ["X2A::ActionType::Cube::TP"]
                    col.add_note(note, col.decks.id(name))
                export_reference_packages(root, col)
            for name in ("v2.apkg", "modern.apkg"):
                with self.subTest(package=name):
                    reference = snapshot(root / name)
                    self.assertCountEqual([c["kind"] for c in reference["xg2anki"].values()],
                                          ["checker", "checker", "cube_response", "cube_offer"])
                    check_native_import(root / name, reference, "--xg2anki-play")

    @unittest.skipUnless(os.environ.get("NEONDOJO_ANKI_FIDELITY"), "requires built SQLite import verifier")
    def test_reimport_conflict_choices_against_anki(self):
        from anki.collection import Collection, ExportAnkiPackageOptions
        from anki.import_export_pb2 import ImportAnkiPackageRequest, ImportAnkiPackageOptions
        from anki.lang import set_lang

        set_lang("en")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            def export(col, name, stamp):
                col.db.execute("UPDATE notes SET mod=?", stamp)
                col.export_anki_package(out_path=str(root / name), limit=None,
                                        options=ExportAnkiPackageOptions(with_media=False))
            with closing(Collection(str(root / "source.anki2"))) as col:
                model = col.models.new("Conflict fixture")
                for name in ("Prompt", "Local"):
                    col.models.add_field(model, col.models.new_field(name))
                template = col.models.new_template("Card")
                template.update(qfmt="{{Prompt}}", afmt="answer to {{Prompt}}")
                col.models.add_template(model, template)
                col.models.add(model)
                note = col.new_note(model)
                note["Prompt"], note["Local"] = "original", "my field"
                col.add_note(note, col.decks.id("Conflict fixture"))
                export(col, "first.apkg", 1700000000)
                note["Prompt"] = "revised"
                col.update_note(note)
                export(col, "updated.apkg", 1700000200)
                model = note.note_type()
                col.models.remove_field(model, model["flds"][1])
                col.models.add_field(model, col.models.new_field("Incoming"))
                model["tmpls"][0]["qfmt"] = "{{Prompt}} / {{Incoming}}"
                col.models.update_dict(model)
                note = col.get_note(note.id)
                note["Incoming"] = "new field"
                col.update_note(note)
                col.db.execute("UPDATE notetypes SET mtime_secs=mtime_secs+60 WHERE id=?", model["id"])
                # Anki advances the destination note timestamp when merging schemas.
                # Place this revision after that merge to exercise the newer-field path.
                export(col, "changed-type.apkg", int(time.time()) + 600)
            for mode in ("update", "keep", "merge"):
                with self.subTest(mode=mode), closing(Collection(str(root / f"{mode}.anki2"))) as oracle:
                    database = root / f"{mode}.sqlite"
                    packages = ["first.apkg", "updated.apkg", "first.apkg"]
                    if mode == "merge":
                        packages.append("changed-type.apkg")
                    for name in packages:
                        package = root / name
                        oracle.import_anki_package(ImportAnkiPackageRequest(package_path=str(package),
                            options=ImportAnkiPackageOptions(merge_notetypes=mode == "merge",
                                update_notes=2 if mode == "keep" else 0,
                                update_notetypes=2 if mode == "keep" else 0)))
                        subprocess.run([os.environ["NEONDOJO_ANKI_FIDELITY"], "--reimport", database, mode, package],
                                       check=True)
                        (cid,) = oracle.find_cards("")
                        face = oracle.get_card(cid).render_output()
                        with closing(sqlite3.connect(database)) as db:
                            self.assertEqual(db.execute("SELECT front,back FROM anki_card_faces").fetchall(),
                                             [(face.question_text, face.answer_text)], (mode, name))

    def test_native_review_against_anki_scheduler(self):
        self.assertEqual(ANKI_VERSION, "25.9.4")
        for fsrs in (False, True):
            with tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                make_review_packages(root, fsrs)
                for name in ("v2.apkg", "modern.apkg", "legacy.colpkg", "modern.colpkg"):
                    with self.subTest(fsrs=fsrs, package=name):
                        # Deck packages omit the collection clock and FSRS switch.
                        # Use collection exports for the repeated intraday steps.
                        scenarios = REVIEW_SCENARIOS if name.endswith(".colpkg") else REVIEW_SCENARIOS[:3]
                        data = snapshot(root / name, scenarios)
                        traces = {t["deck"]: t["actions"] for t in data["review_traces"]}
                        self.assertEqual([a["new"] for a in traces["New budget"]], [2, 1, 0])
                        self.assertEqual([a["due"] for a in traces["Review budget"]], [2, 1, 0])
                        self.assertEqual([(a["new"], a["due"]) for a in traces["Mixed budget"]],
                                         [(1, 1), (1, 0), (0, 0)])
                        check_native_import(root / name, data, "--review")
                        if not name.endswith(".colpkg"):
                            self.assertFalse(data["fsrs_enabled"])
                            continue
                        learning = traces["Learning steps"]
                        self.assertEqual([a["intervals"][2] for a in learning[:5]],
                                         [[360], [360], [2580], [360], [2580]])
                        self.assertEqual(traces["Relearning steps"][0]["intervals"][0], [300])
                        self.assertEqual(traces["Relearning steps"][1]["intervals"][2], [1260])
                        self.assertEqual(data["fsrs_enabled"], fsrs)
                        if data["fsrs_enabled"]:
                            self.assertAlmostEqual(learning[0]["memory"][0], 1.8, places=3)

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
                    check_native_import(root / name, data, "--rendered")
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
    def test_import_preset_settings_and_deck_assignments(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            make_preset_packages(root)
            for name in ("v1.apkg", "v2.apkg", "modern.apkg", "modern.colpkg"):
                with self.subTest(package=name):
                    data = snapshot(root / name)
                    check_native_import(root / name, data, "--presets")
                    options = data["deck_options"]
                    by_name = {v[0]: (int(pid), v[3]) for pid, v in options["settings"].items()}
                    shared, settings = by_name["Shared"]
                    self.assertEqual(dict(options["assignments"].values())["Study::Generated"], shared)
                    if data["generation"].endswith("b"):
                        self.assertEqual((settings["new_per_day"], settings["reviews_per_day"], settings["learn_steps"],
                                          settings["relearn_steps"], settings["disable_autoplay"]),
                                         (37, 321, [0.5, 6, 43], [5, 21], True))
                        self.assertAlmostEqual(settings["desired_retention"], 0.93, places=5)
                        self.assertEqual(json.loads(bytes(settings["other"]))["extensionOption"], {"intervals": [2, 9]})
                    else:
                        self.assertEqual((settings["new"]["perDay"], settings["rev"]["perDay"], settings["new"]["delays"],
                                          settings["lapse"]["delays"], settings["autoplay"]),
                                         (37, 321, [0.5, 6, 43], [5, 21], False))
                        self.assertAlmostEqual(settings["desiredRetention"], 0.93, places=5)
                        self.assertEqual(settings["extensionOption"], {"intervals": [2, 9]})
                    if name.endswith(".colpkg"):
                        self.assertIn("Unused", by_name)
                        assigned = dict(options["assignments"].values())
                        self.assertEqual(assigned["Empty"], by_name["Slow"][0])
                        self.assertEqual(assigned["Study"], shared)
                        self.assertIsNone(assigned["Preview"])

    @unittest.skipUnless(os.environ.get("NEONDOJO_ANKI_FIDELITY"), "requires built SQLite import verifier")
    def test_import_scheduling_and_full_review_log(self):
        from anki.collection import Collection, ExportAnkiPackageOptions
        from anki.lang import set_lang

        set_lang("en")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with closing(Collection(str(root / "collection.anki2"))) as col:
                col.set_config("rollover", 6)
                deck = col.decks.id("Progress")
                now = int(time.time())
                day = col.sched.today
                for title, kind, queue, due, reps in [
                    ("New", 0, 0, 47, 0), ("Reset with history", 0, 0, 48, 6),
                    ("Learning", 1, 1, now + 600, 1),
                    ("Day learning", 1, 3, day + 1, 1), ("Relearning", 3, 1, now + 3600, 8),
                    ("SM2", 2, 2, day + 12, 9), ("FSRS", 2, 2, day + 180, 11),
                    ("Filtered", 2, 2, day + 7, 5),
                    ("Suspended", 2, -1, day, 3), ("Buried", 2, -3, day, 4),
                ]:
                    note = col.new_note(col.models.by_name("Basic"))
                    note["Front"], note["Back"] = title, "answer"
                    col.add_note(note, deck)
                    cid = note.cards()[0].id
                    data = json.dumps({"s": 17.235, "d": 3.71, "lrt": now - 86400}) if title == "FSRS" else ""
                    col.db.execute("UPDATE cards SET type=?,queue=?,due=?,reps=?,data=?,ivl=?,lapses=1,factor=2450 WHERE id=?",
                                   kind, queue, due, reps, data, 14 if reps else 0, cid)
                    if title == "Filtered":
                        filtered = col.decks.new_filtered("Preview")
                        col.db.execute("UPDATE cards SET odid=did,odue=due,did=?,due=-100000 WHERE id=?", filtered, cid)
                    if title == "SM2":
                        for offset, ease, ivl, previous, factor, duration, log_kind in [
                            (50000, 1, -60, 0, 0, 1324, 0),
                            (40000, 3, 2, -60, 2500, 1024, 1),
                            (30000, 2, -600, 2, 2300, 450, 2),
                            (20000, 4, 3, -600, 2400, 870, 3),
                            (10000, 0, 14, 3, 0, 0, 4),
                        ]:
                            col.db.execute("INSERT INTO revlog VALUES (?,?,?,?,?,?,?,?,?)",
                                           (now-offset)*1000, cid, -1, ease, ivl, previous, factor, duration, log_kind)
                for name, legacy in [("v2.apkg", True), ("modern.apkg", False)]:
                    col.export_anki_package(out_path=str(root / name), limit=None,
                        options=ExportAnkiPackageOptions(with_scheduling=True, with_deck_configs=True, legacy=legacy))
                col.export_collection_package(str(root / "progress.colpkg"), include_media=True, legacy=False)
            with ZipFile(root / "v2.apkg") as source, ZipFile(root / "v1.apkg", "w") as legacy:
                for name in source.namelist():
                    if name not in ("collection.anki2", "meta"):
                        legacy.writestr("collection.anki2" if name == "collection.anki21" else name, source.read(name))
            for name in ["v1.apkg", "v2.apkg", "modern.apkg", "progress.colpkg"]:
                with self.subTest(package=name):
                    reference = snapshot(root / name)
                    self.assertEqual(len(reference["revlog"]), 5)
                    self.assertEqual(sorted(c["reps"] for c in reference["cards"].values()), [0, 1, 1, 3, 4, 5, 6, 8, 9, 11])
                    check_native_import(root / name, reference, "--scheduling")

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
                col.models.add_field(model, col.models.new_field("Reading"))
                model["tmpls"][0]["qfmt"] = (
                    "{{#Back}}{{Front}} {{type:Back}} / {{CardID}} / {{hint:Back}} / "
                    "{{furigana:Reading}} / {{kana:Reading}} / {{kanji:Reading}} / "
                    "{{addon:text:Back}} / {{text:addon:Back}}{{/Back}}"
                )
                model["tmpls"][0]["afmt"] = "{{FrontSide}} / {{text:Back}}"
                col.models.save(model)
                note = col.new_note(model)
                (Path(col.media.dir()) / "point.png").write_bytes(
                    bytes.fromhex("89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c489"
                                  "0000000b49444154789c636000020000050001a5f645400000000049454e44ae426082"))
                note["Front"] = '<b>Point 6</b> <img src="point.png">'
                note["Back"] = "<b>Cube &amp; score</b>"
                note["Reading"] = "prefix&nbsp;日本[にほん] 語[ご] <i>試[し]</i>"
                note.tags = ["MixedCase::A,B"]
                col.add_note(note, col.decks.id("Model"))
                cloze = col.models.by_name("Cloze")
                cloze["tmpls"][0]["qfmt"] = "{{#c1}}First: {{/c1}}{{cloze:Text}} {{type:cloze:Text}}"
                cloze["tmpls"][0]["afmt"] = "{{FrontSide}} / {{cloze:Text}}"
                col.models.save(cloze)
                note = col.new_note(cloze)
                note["Text"] = (
                    "One {{c1::a &amp; b::hint}}, {{c1::c}}, {{c1::a &amp; b}} "
                    "and {{c2::outer {{c1::inner::inner hint}} tail::outer hint}}."
                )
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
                    check_native_import(package, reference, "--rendered")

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
                    check_native_import(package, reference, "--playback")

    def test_local_reference_corpus(self):
        baseline = json.loads((ROOT / "tests/fixtures/anki-reference.json").read_text())
        folder = Path(os.environ.get("NEONDOJO_ANKI_CORPUS", ROOT / "assets/anki decks"))
        templates = set()
        recognized_packages = 0
        for name, expected in baseline.items():
            with self.subTest(package=name):
                package = folder / name
                if not package.is_file():
                    self.skipTest(f"local reference package absent: {name}")
                self.assertEqual(ANKI_VERSION, "25.9.4", "use the pinned Anki reference interpreter")
                reference = snapshot(package)
                self.assertEqual(summary(reference), expected)
                if reference["xg2anki"]:
                    recognized_packages += 1
                    model = next(m for m in reference["source"]["models"].values()
                                 if m["name"] == "Backgammon Position")
                    templates.add((model["css"], tuple(model["templates"][0][3:5])))
                check_native_import(package, reference, "--rendered")
                check_native_import(package, reference, "--scheduling")
        # One parameter matrix covers the eight packages only while the original
        # CSS and executable front/back templates actually match.
        self.assertEqual(recognized_packages, 8)
        self.assertEqual(len(templates), 1)
