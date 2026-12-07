#!/usr/bin/env python3
"""Compare stock Anki mask pixels and visibility with the native WK reviewer."""
import _aqt
import argparse
import base64
from contextlib import closing
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import time

from anki.collection import Collection
from anki.lang import set_lang
from PyQt6.QtCore import QEventLoop, QTimer, QUrl
from PyQt6.QtWebEngineWidgets import QWebEngineView
from PyQt6.QtWidgets import QApplication
from verify_xg2anki_display import LocalFilesOnly, ReferencePage, ROOT, run_js

# Centers, stroke-adjacent pixels, polygon origin and annotation background.
SAMPLES = {"background": [.04,.05], "rect": [.20,.2], "ellipse": [.70,.20],
           "polygon": [.19,.67], "polygon_second_offset": [.39,.87],
           "label": [.64,.62], "rotated": [.865,.63], "unused": [.96,.92]}
PROBE = """(()=>{
 const c=document.querySelector('canvas'), ctx=c.getContext('2d'), pixels={};
 const rgba=(x,y)=>[...ctx.getImageData(x,y,1,1).data].join(',');
 for(const [key,[x,y]] of Object.entries(SAMPLES)) pixels[key]=rgba(Math.floor(c.width*x),Math.floor(c.height*y));
 // Locate the revealed rectangle's colored border in a narrow strip at its left edge.
 let border=false; for(let x=Math.round(c.width*.095);x<=Math.ceil(c.width*.105);x++){
   if(ctx.getImageData(x,Math.floor(c.height*.2),1,1).data[3]>0)border=true;
 }
 const button=document.querySelector('#toggle');
 return JSON.stringify({pixels,border,toggle:!!button&&getComputedStyle(button).display!=='none'});
})()""".replace("SAMPLES",json.dumps(SAMPLES))


def shape(ordinal, attributes):
    return "{{c" + str(ordinal) + "::image-occlusion:" + attributes + "}}"


def cases(root):
    svg = ('<svg xmlns="http://www.w3.org/2000/svg" width="400" height="200">'
           '<rect width="400" height="200" fill="#05ada0"/></svg>')
    encoded = base64.b64encode(svg.encode()).decode()
    image = f'<img width="400" height="200" src="data:image/svg+xml;base64,{encoded}">'
    rect = "rect:left=.1:top=.1:width=.20:height=.22:fill=#994400"
    masks = {
        "single": [shape(1, rect)],
        "group": [
            shape(1, rect + ":oi=1"),
            shape(2, "ellipse:left=.6:top=.1:rx=.1:ry=.1:fill=#00bb66:oi=1"),
            shape(2, "polygon:left=.1:top=.55:points=.18,.1 .38,.1 .28,.39:oi=1"),
            shape(2, "rect:left=.90:top=.54:width=.18:height=.08:angle=2500:oi=1"),
            shape(2, "text:left=.61:top=.60:text=Score:fs=.09:scale=1:fill=#221133:oi=1"),
        ],
    }
    result = []
    with closing(Collection(str(root / "collection.anki2"))) as col:
        model = col.models.by_name("Image Occlusion")
        for label, geometry in masks.items():
            note = col.new_note(model)
            note["Image"] = image
            note["Occlusion"] = " ".join(geometry)
            col.add_note(note, col.decks.id("Geometry"))
            for card in note.cards():
                render = card.render_output()
                result.append(dict(name=f"{label}-{card.ord + 1}", css=render.css,
                                   front=render.question_text, back=render.answer_text))
    return result


def display(page, case, side):
    body_class = "card card1 mac"
    if side == "front":
        method, args = "_showQuestion", [case["front"], case["back"], body_class]
    else:
        method, args = "_showAnswer", [case["back"], body_class]
    call = method + "(" + ",".join(map(json.dumps, args)) + ")"
    # The stock mask setup runs after the reviewed image has loaded and
    # schedules its canvas draw on the next animation frame.
    run_js(page, "window.ready=false;" + call + ";"
           "_queueAction(()=>requestAnimationFrame(()=>requestAnimationFrame(()=>window.ready=true)))")
    deadline = time.monotonic() + 10
    while not run_js(page, "!!window.ready"):
        if time.monotonic() > deadline:
            raise RuntimeError("Anki reviewer timed out drawing the mask")


def qt_reference(root, cards):
    app = QApplication.instance() or QApplication(["occlusion-pixels"])
    view = QWebEngineView()
    view.resize(960, 720)
    view.show()
    page = ReferencePage(view)
    view.setPage(page)
    local = LocalFilesOnly()
    page.profile().setUrlRequestInterceptor(local)
    web = Path(next(iter(_aqt.__path__))) / "data/web"
    css = (web / "css/reviewer.css").as_uri()
    scripts = "".join(f'<script src="{(web / s).as_uri()}"></script>' for s in (
        "js/mathjax.js", "js/vendor/mathjax/tex-chtml-full.js", "js/reviewer.js"))
    reference = {}
    for case in cards:
        shell = root / "stock.html"
        shell.write_text(f'<link rel="stylesheet" href="{css}"><style>{case["css"]}</style>'
                         '<body class="card card1 mac"><div id="qa"></div>'
                         '<script>window.bridgeCommand=()=>{};</script>' + scripts)
        done = QEventLoop()
        view.loadFinished.connect(done.quit)
        view.load(QUrl.fromLocalFile(str(shell)))
        QTimer.singleShot(10000, done.quit)
        done.exec()
        view.loadFinished.disconnect(done.quit)
        for side in ("front", "back"):
            display(page, case, side)
            actions = ("shown",) if side == "front" else ("shown", "click", "keyboard")
            for action in actions:
                if action == "click":
                    run_js(page, "document.querySelector('#toggle').click()")
                if action == "keyboard":
                    run_js(page, "window.dispatchEvent(new KeyboardEvent('keydown',{key:'M'}))")
                key = "/".join([case["name"], side, action])
                reference[key] = json.loads(run_js(page, PROBE))
    view.close()
    return reference


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--renderer", type=Path,
                        default=ROOT / "crates/neondojo-desktop/src/anki_image_occlusion.js")
    args = parser.parse_args()
    set_lang("en")
    with TemporaryDirectory() as directory:
        root = Path(directory)
        cards = cases(root)
        fixture = root / "masks.json"
        fixture.write_text(json.dumps(dict(cards=cards, reference=qt_reference(root, cards),
                                           probe=PROBE, script=args.renderer.read_text())))
        result = subprocess.run(["swift", ROOT / "tools/verify_anki_occlusion_pixels.swift", fixture])
        raise SystemExit(result.returncode)


if __name__ == "__main__":
    main()
