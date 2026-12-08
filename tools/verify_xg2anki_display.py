#!/usr/bin/env python3
"""Compare the released XG2Anki template in Anki's Qt WebEngine and sandboxed WKWebView."""
import argparse
import _aqt
import time
import sys
from contextlib import closing
from importlib.metadata import version
import json
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory

from anki._backend import RustBackend
from anki.collection import Collection, ExportAnkiPackageOptions
from anki.lang import set_lang
from PyQt6.QtCore import QEventLoop, QTimer, QUrl
from PyQt6.QtWebEngineCore import QWebEnginePage, QWebEngineUrlRequestInterceptor
from PyQt6.QtWebEngineWidgets import QWebEngineView
from PyQt6.QtWidgets import QApplication

from import_anki_flashcards import render_typed_answer

ROOT = Path(__file__).resolve().parents[1]
# Include parameters with arguments, both built-in presets, and the per-card editor.
ARGUMENTS = {"z": "z68", "Z": "Z43", "C": "C:12:1:1:1", "W": "Wd", "F": "F60", "f": "f70"}
TYPED = "n;C:17:1:1:1;z61;Z45;B;d;e"


class ReferencePage(QWebEnginePage):
    def __init__(self, parent):
        super().__init__(parent)
        self.messages = set()

    def javaScriptConsoleMessage(self, level, message, line, source):
        if message not in self.messages:
            self.messages.add(message)
            print(f"Anki Qt: {message}", file=sys.stderr)


class LocalFilesOnly(QWebEngineUrlRequestInterceptor):
    def interceptRequest(self, info):
        if info.requestUrl().scheme() not in ("file", "data", "about"):
            info.block(True)


def fixtures(source, root, parameters=None):
    path = root / "collection.anki2"
    media = root / "collection.media"
    RustBackend().import_collection_package(col_path=str(path), backup_path=str(source.resolve()),
        media_folder=str(media), media_db=str(root / "media.db2"))
    package = root / "options.apkg"
    cases = {}
    with closing(Collection(str(path))) as col:
        model = col.models.by_name("Backgammon Position")
        template = model["tmpls"][0]
        options = set(re.findall(r'optionarray\[i\](?:\.substring\(0,1\))?\s*==\s*"([^"]+)"',
                                 template["qfmt"] + template["afmt"]))
        assert {"$", "a", "b", "B", "C", "d", "e", "f", "p", "q", "z", "Z"} <= options
        options = sorted(ARGUMENTS.get(opt, opt) for opt in options) + [
            "k7", "C", "q1;P;h;j;k;n;r;t", "C;P;h;k;r;t;p2", "", "typed"]
        samples = {}
        original = col.find_notes("")
        for nid in original:
            note = col.get_note(nid)
            if note.mid != model["id"] or not note["Multiple Choice Answer"]:
                continue
            kind = "cube" if note["XGID"].split(":")[4] in ("00", "D") else "checker"
            rank = sum(bool(field) for field in note.fields)
            if kind not in samples or samples[kind][0] < rank:
                samples[kind] = (rank, list(note.fields), list(note.tags))
        assert set(samples) == {"checker", "cube"}, "Choose a corpus package with checker and cube cards."
        col.remove_notes(original)
        model["name"] += " [r;n]"
        col.models.update_dict(model)
        for idx, option in enumerate(options):
            if parameters and option not in parameters:
                continue
            name = f"XG2Anki {idx} [{option}]" if option and option != "typed" else "XG2Anki"
            deck = col.decks.id(name)
            for kind, (_, fields, tags) in samples.items():
                note = col.new_note(model)
                note.fields = fields.copy()
                note.tags = tags.copy()
                col.add_note(note, deck)
                card = note.cards()[0]
                output = card.render_output()
                cases[note.guid] = dict(option=option, kind=kind, css=output.css,
                    front=render_typed_answer(output.question_text, col, card, note, show_answer=False),
                    back=render_typed_answer(output.answer_text, col, card, note, show_answer=True))
        col.export_anki_package(out_path=str(package), limit=None,
            options=ExportAnkiPackageOptions(with_scheduling=False, with_deck_configs=True, with_media=True))
    return cases, media, package


def run_js(page, script):
    loop = QEventLoop()
    result = []
    def ready(value):
        result.append(value)
        loop.quit()
    page.runJavaScript(script, ready)
    QTimer.singleShot(10000, loop.quit)
    loop.exec()
    if not result:
        raise RuntimeError("Qt reviewer timed out evaluating display state")
    return result[0]


def qt_reference(root, media, cases, probe):
    app = QApplication.instance() or QApplication(["verify_xg2anki_display"])
    view = QWebEngineView()
    view.resize(960, 720)
    view.show()
    page = ReferencePage(view)
    view.setPage(page)
    local = LocalFilesOnly()
    page.profile().setUrlRequestInterceptor(local)
    documents = root / "pages"
    documents.mkdir()
    snapshots = {}
    assets = Path(next(iter(_aqt.__path__))) / "data/web"
    scripts = "".join(f'<script src="{(assets / script).as_uri()}"></script>' for script in (
        "js/mathjax.js", "js/vendor/mathjax/tex-chtml-full.js", "js/reviewer.js"))
    for guid, case in cases.items():
        state = {}
        for side in ("front", "back"):
            # Run the installed desktop reviewer's normal question/answer functions.
            html = ('<!doctype html><meta charset="utf-8"><base href="'+media.as_uri()+'/"><style>'
                    + case["css"] + '</style><body class="card card1 mac"><div id="_mark" hidden></div>'
                    '<div id="_flag" hidden></div><div id="qa"></div><script>'
                    'window.bridgeCommand=window.pycmd=(c)=>{if(c==="ans")window.lastReviewCommand=c};</script>'
                    + scripts + '</body>')
            path = documents / "card.html"
            path.write_text(html, encoding="utf-8")
            loop = QEventLoop()
            done = []
            def loaded(ok):
                done.append(ok)
                loop.quit()
            if side == "front":
                view.loadFinished.connect(loaded)
                view.load(QUrl.fromLocalFile(str(path)))
                QTimer.singleShot(15000, loop.quit)
                loop.exec()
                view.loadFinished.disconnect(loaded)
                assert done == [True], (case["option"], "Qt could not load Anki reviewer")
                args = [case["front"], case["back"], "card card1 mac"]
                call = "_showQuestion(" + ",".join(json.dumps(a) for a in args) + ")"
            else:
                call = "_showAnswer(" + json.dumps(case["back"]) + ",'card card1 mac')"
            status = run_js(page, "try {window.reviewReady=false;" + call + ";"
                           "_queueAction(()=>window.reviewReady=true); 'started'}catch(e){String(e)}")
            assert status == "started", status
            deadline = time.monotonic() + 10
            while not run_js(page, "window.reviewReady === true"):
                if time.monotonic() > deadline:
                    raise RuntimeError(f"Anki did not display {case['option']} {side}")
                app.processEvents()
            result = json.loads(run_js(page, probe))
            expected = TYPED if side == "back" and case["option"] == "typed" else case["option"]
            if expected in ("", "typed"):
                expected = "r;n"
            assert result["settings"] == expected, (case["option"], side, result["settings"], expected)
            snapshots[f"{guid}/{side}"] = result
            if case["option"] == "typed" and side == "front":
                state = json.loads(run_js(page, typed_action()))
                assert state["choice"] == "a" and state["settings"] == TYPED
                assert run_js(page, "window.lastReviewCommand") == "ans"
    # Verify that the corpus samples exercise both sides and real parameter
    # effects, including zoom, candidate timing, and optional result sections.
    expected_options = {
        ("$", "front"): ("option_answerbuttons", "false"),
        ("a", "front"): ("option_awayscore", "false"),
        ("b", "front"): ("option_bothscores", "true"),
        ("B", "back"): ("option_show_bgblitz", "true"),
        ("C:12:1:1:1", "front"): ("option_candidatelist_timer", "12"),
        ("d", "back"): ("option_dicedistribution", "true"),
        ("e", "back"): ("option_showcomparablepositions", "true"),
        ("f70", "back"): ("option_fixedposinit", "true"),
        ("p", "front"): ("option_pipcountrainer", "true"),
        ("q", "front"): ("option_multiplechoice_checker", "false"),
        ("z68", "front"): ("option_zoom", "68"),
        ("Z43", "back"): ("option_zoom2", "43"),
    }
    for guid, case in cases.items():
        if case["kind"] != "checker":
            continue
        for side in ("front", "back"):
            effects = expected_options.get((case["option"], side))
            if effects:
                key, value = effects
                assert snapshots[f"{guid}/{side}"]["options"].get(key) == value, (side, key, value)
    view.close()
    return snapshots


def typed_action():
    return f"""(()=>{{document.querySelector('#options').value={json.dumps(TYPED)};
        SaveOptions(); SetAnswer('a','0','');
        return JSON.stringify(document.body.dataset);}})()"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path, help="UBC Final 2024.apkg from the optional corpus")
    parser.add_argument("verifier", type=Path, help="built verify_anki_fidelity example")
    parser.add_argument("--parameter", action="append", help="limit the check to these display settings")
    args = parser.parse_args()
    if not args.package.exists():
        print(f"Skipped optional corpus display check: {args.package} is absent")
        return
    assert version("anki") == "25.9.4"
    set_lang("en")
    with TemporaryDirectory(prefix="neondojo-xg-display-") as directory:
        root = Path(directory)
        cases, media, pkg = fixtures(args.package, root, args.parameter)
        if not cases:
            parser.error("no matching display parameters")
        native = root / "native.json"
        subprocess.run([args.verifier.resolve(), "--xg2anki-display", pkg, native], check=True)
        imported = json.loads(native.read_text())
        assert imported.keys() == cases.keys()
        probe = (ROOT / "tools/xg2anki_display_probe.js").read_text()
        expected = qt_reference(root, media, cases, probe)
        pages = []
        for guid, case in cases.items():
            for side in ("front", "back"):
                key = f"{guid}/{side}"
                pages.append(dict(key=key, option=case["option"], kind=case["kind"], side=side,
                    body=imported[guid][side], css=imported[guid]["css"], expected=expected[key]))
        native.write_text(json.dumps(dict(pages=pages, probe=probe, action=typed_action(),
            media=str(media), bridge=(ROOT / "crates/neondojo-desktop/src/anki_webview/xg2anki_reviewer.js").read_text())))
        subprocess.run(["swift", ROOT / "tools/verify_xg2anki_display.swift", native], check=True)


if __name__ == "__main__":
    main()
