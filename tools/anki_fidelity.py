"""Developer-side fidelity checks for known Anki reference packages (issue #448)."""

import argparse
import base64
from contextlib import closing, redirect_stdout
from dataclasses import asdict
from datetime import datetime, timedelta
from hashlib import sha256
from importlib.metadata import version
import json
from pathlib import Path
import shutil
import sqlite3
import sys
import time
from tempfile import TemporaryDirectory
from zipfile import ZipFile


def text_hash(text):
    return sha256(text.encode("utf-8")).hexdigest()


def json_hash(value):
    return text_hash(json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")))


def file_hash(path):
    digest = sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def xg2anki_reference(note):
    """Independent XGID projection using the XG 2 Help field layout (pp. 146–147)."""
    if (note.note_type()["name"].split("[")[0].strip() != "Backgammon Position"
            or "XG2Anki Info" not in note or not note["XGID"].startswith("XGID=")):
        return None
    parts = note["XGID"][5:].split(":")
    if len(parts) != 10:
        return None
    points, cube, owner, turn, roll, xscore, oscore, flags, length, limit = parts
    board = [0 if c == "-" else (ord(c.lower()) - 96) * (1 if c.isupper() else -1) for c in points]
    on_roll = int(turn == "-1")
    response = roll == "D" or "x2a::actiontype::cube::tp" in {t.lower() for t in note.tags}
    kind = "cube_response" if response else "cube_offer" if roll == "00" else "checker"
    dice = [int(c) for c in roll] if kind == "checker" else [0, 0]
    score = [int(xscore), int(oscore)]
    length, flags = int(length), int(flags)
    actor = 1 - on_roll if response else on_roll
    # Position ID uses a unary encoding of the opponent's points followed by the mover's.
    bits = []
    for side in [1 - on_roll, on_roll]:
        for point in range(1, 26):
            count = max(0, -board[25-point] if side else board[point])
            bits.extend([1] * count + [0])
    position = sum(b << i for i, b in enumerate(bits)).to_bytes(10, "little")
    match_fields = ((0, int(cube)), (4, {"0": 3, "1": 0, "-1": 1}[owner]), (6, on_roll),
                    (7, int(length > 0 and bool(flags))), (8, 1), (11, actor), (12, int(response)),
                    (15, max(dice)), (18, min(dice)), (21, length), (36, score[0]), (51, score[1]),
                    (66, int(length > 0 or not flags & 1)))
    match_id = sum(v << n for n, v in match_fields).to_bytes(9, "little")
    best = note["Best Action"]
    if kind == "cube_offer":
        offer = best.split("/")[0].strip().lower()
        best = "double" if offer in ("double", "redouble") else "no double"
    elif response:
        best = "take" if best.split("/")[-1].strip().lower() == "take" else "drop"
    return dict(kind=kind, board=board, player=actor, dice=dice, xgid=note["XGID"], best=best,
                source_best=note["Best Action"], played=note["Action Done"], players=[note["Player's Name"], note["Opponent's Name"]],
                limit=2**int(limit), beaver=length == 0 and bool(flags & 2),
                position=base64.b64encode(position).decode().rstrip("="),
                match_id=base64.b64encode(match_id).decode())


def collect_reference(col):
    from import_anki_flashcards import render_typed_answer

    decks = {deck["id"]: deck for deck in col.decks.all()}
    models = {str(model["id"]): json_hash(model) for model in col.models.all()}
    notes = {}
    for nid in col.find_notes(""):
        note = col.get_note(nid)
        notes[str(nid)] = {
            "guid": note.guid, "model": note.mid, "modified": note.mod,
            "fields": [text_hash(field) for field in note.fields], "tags": sorted(note.tags),
        }

    faces = {}
    reviewer = {}
    schedules = {}
    xg2anki = {}
    for cid in col.find_cards(""):
        card = col.get_card(cid)
        note = notes[str(card.nid)]
        signature = f"anki:{note['guid']}:{card.ord + 1}"
        if signature in faces:
            raise ValueError(f"Duplicate note GUID and card ordinal: {signature}")
        recognized = xg2anki_reference(card.note())
        if recognized is not None:
            xg2anki[signature] = recognized
        rendered = card.render_output()
        reviewer[signature] = {
            side: text_hash(render_typed_answer(html, col, card, card.note(), show_answer=side == "back"))
            for side, html in (("front", rendered.question_text), ("back", rendered.answer_text))
        }
        faces[signature] = {
            "front": text_hash(rendered.question_text), "back": text_hash(rendered.answer_text),
            "css": text_hash(rendered.css), "decks": [decks[card.did]["name"]],
            "tags": note["tags"], "template_number": card.ord + 1,
            "front_audio": [asdict(tag) for tag in rendered.question_av_tags],
            "back_audio": [asdict(tag) for tag in rendered.answer_av_tags],
        }
    # Keep the original scheduler columns, including filtered-deck state and FSRS data.
    columns = ("nid", "did", "ord", "type", "queue", "due", "ivl", "factor", "reps", "lapses",
               "left", "odue", "odid", "flags", "data")
    for cid, *values in col.db.all("SELECT id," + ",".join(columns) + " FROM cards"):
        schedules[str(cid)] = dict(zip(columns, values, strict=True))
    # Project Anki day numbers through the reference scheduler's own clock.
    # This comparison is environment-specific and excluded from corpus digests.
    timing = col._backend.sched_timing_today()
    progress = {}
    for cid, modified, usn in col.db.all("SELECT id,mod,usn FROM cards"):
        card = col.get_card(cid)
        now = int(time.time())
        stats = col._backend.card_stats(cid)
        due = None
        if stats.HasField("due_date"):
            if stats.due_date in (card.due, card.odue):
                due = stats.due_date  # an exact learning timestamp
            else:
                # Card Info expresses a due day at the current time of day.
                days_ahead = round((stats.due_date - now) / 86400)
                next_rollover = datetime.fromtimestamp(timing.next_day_at)
                due = int((next_rollover + timedelta(days=days_ahead - 1)).timestamp())
        progress[str(cid)] = {
            "signature": f"anki:{card.note().guid}:{card.ord + 1}",
            "mod": modified, "usn": usn, "reviews": stats.reviews, "due_seconds": due, "new": card.type == 0,
            "source_memory": ([card.memory_state.stability, card.memory_state.difficulty]
                              if card.memory_state and card.type else None),
            "held_until": -1 if card.queue == -1 else timing.next_day_at if card.queue in (-2, -3) else None,
        }
    return {
        "xg2anki": xg2anki,
        "progress": progress,
        "creation_time": col.crt,  # review due days are relative to the collection epoch
        "notes": notes, "cards": schedules, "faces": faces, "reviewer": reviewer, "models": models,
        "decks": {str(did): json_hash(deck) for did, deck in decks.items()},
        "presets": {str(p["id"]): json_hash(p) for p in col.decks.all_config()},
        "tags": sorted(col.tags.all()),
        "revlog": {str(row[0]): row[1:] for row in col.db.all(
            "SELECT id,cid,usn,ease,ivl,lastIvl,factor,time,type FROM revlog"
        )},
        "media": {p.name: file_hash(p) for p in Path(col.media.dir()).iterdir() if p.is_file()},
    }


def model_projection(model):
    # Compare values both storage generations expose to a future renderer.
    return {
        "name": model["name"], "type": model["type"], "sortf": model["sortf"],
        "css": text_hash(model["css"]),
        "fields": [[f["ord"], f["name"], f.get("id")] for f in model["flds"]],
        "templates": [[t["ord"], t["name"], t.get("id"),
                       *[text_hash(t.get(key) or "") for key in ("qfmt", "afmt", "bqfmt", "bafmt")]]
                      for t in model["tmpls"]],
    }


def original_rows(path):
    # Capture storage details Anki normalizes when exposing the note model.
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        notes = {str(row[0]): json_hash(row[1:]) for row in db.execute(
            "SELECT id,guid,mid,mod,usn,csum,flags,sfld,data,tags,flds FROM notes"
        )}
        legacy = {}
        configs = {}
        if db.execute("SELECT ver FROM col").fetchone()[0] == 11:
            definitions = json.loads(db.execute("SELECT models FROM col").fetchone()[0])
            legacy = {key: json_hash(value) for key, value in definitions.items()}
        else:
            for part, sql in (
                ("model", "SELECT id,0,name,mtime_secs,usn,config FROM notetypes"),
                ("field", "SELECT ntid,ord,name,NULL,NULL,config FROM fields"),
                ("template", "SELECT ntid,ord,name,mtime_secs,usn,config FROM templates"),
            ):
                for mid, ordinal, name, modified, usn, data in db.execute(sql):
                    configs[f"{mid}/{part}/{ordinal}"] = [name, modified, usn, sha256(data).hexdigest()]
        return {"notes": notes, "legacy": legacy, "configs": configs}


def tag_directory(path, package=None):
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        db.create_collation("unicase", lambda a, b: (a.casefold() > b.casefold()) - (a.casefold() < b.casefold()))
        if package is not None:
            rows = db.execute("SELECT name,usn,collapsed,config FROM anki_package_tags WHERE package=?", (package,))
        elif db.execute("SELECT ver FROM col").fetchone()[0] == 11:
            rows = db.execute("SELECT key,value,NULL,NULL FROM col,json_each(col.tags)")
        else:
            rows = db.execute("SELECT tag,usn,collapsed,config FROM tags")
        tags = {name: [usn, collapsed, None if config is None else sha256(config).hexdigest()]
                for name, usn, collapsed, config in rows}
        if package is None:
            for (note_tags,) in db.execute("SELECT tags FROM notes"):
                for tag in note_tags.split():
                    tags.setdefault(tag, [None, None, None])
        return tags


def original_presets(path):
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        if db.execute("SELECT ver FROM col").fetchone()[0] == 11:
            presets = json.loads(db.execute("SELECT dconf FROM col").fetchone()[0])
            return {key: [p["name"], p.get("mod"), p.get("usn"), p, None] for key, p in presets.items()}

        from anki.deck_config_pb2 import DeckConfig
        from google.protobuf.json_format import MessageToDict
        result = {}
        for pid, name, modified, usn, blob in db.execute("SELECT id,name,mtime_secs,usn,config FROM deck_config"):
            config = DeckConfig.Config.FromString(blob)
            settings = MessageToDict(config, preserving_proto_field_name=True, use_integers_for_enums=True,
                                     always_print_fields_with_no_presence=True)
            settings["other"] = list(config.other)
            result[str(pid)] = [name, modified, usn, settings, sha256(blob).hexdigest()]
        return result


def stored_deck_options(path, package):
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        db.execute("BEGIN")
        presets = {str(pid): [name, modified, usn, json.loads(settings),
                              sha256(blob).hexdigest() if blob is not None else None]
                   for pid, name, modified, usn, settings, blob in db.execute(
                       "SELECT source_id,name,modified_secs,usn,settings,config FROM anki_deck_presets WHERE package=?",
                       (package,))}
        assignments = {str(did): [name, pid] for did, name, pid in db.execute(
            "SELECT source_id,name,preset_id FROM anki_package_decks WHERE package=?", (package,))}
        # The stable source-name link survives local renames. Independently
        # verify that each local deck points back to its own source deck.
        active = {name: did for name, did in db.execute(
            "SELECT l.source_name,a.source_id FROM anki_deck_preset_sources a "
            "JOIN anki_source_decks l ON l.deck_id=a.deck_id WHERE a.package=?", (package,))}
        return {"settings": presets, "assignments": assignments, "active": active}


def stored_model(path, package):
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        db.execute("BEGIN")
        notes = {str(row[0]): json_hash(row[1:]) for row in db.execute(
            "SELECT source_id,guid,model_id,modified_secs,usn,checksum,flags,sort_value,data,tags,fields "
            "FROM anki_notes WHERE package=?", (package,),
        )}
        configs = {f"{mid}/{part}/{ordinal}": [name, modified, usn, sha256(config).hexdigest()]
                   for mid, part, ordinal, name, modified, usn, config in db.execute(
                       "SELECT model_id,part,ordinal,name,modified_secs,usn,config FROM anki_note_type_configs WHERE package=?",
                       (package,))}
        models = {}
        legacy = {}
        for mid, definition in db.execute(
            "SELECT source_id,definition FROM anki_note_types WHERE package=?", (package,),
        ):
            model = json.loads(definition)
            models[str(mid)] = model_projection(model)
            if f"{mid}/model/0" not in configs:
                legacy[str(mid)] = json_hash(model)
        links = {signature: guid for signature, guid in db.execute(
            "SELECT c.signature,n.guid FROM anki_card_notes n JOIN learning_cards c ON c.id=n.card_id "
            "WHERE n.package=?", (package,),
        )}
        return {"notes": notes, "legacy": legacy, "configs": configs, "models": models, "links": links}


RATINGS = ("again", "hard", "good", "easy")


def answer_intervals(col, states):
    return [col.sched._interval_for_state(getattr(states, rating)) for rating in RATINGS]


def interval_witnesses(col, cid, states):
    """Observe Anki's card-ID-dependent fuzz without implementing its scheduler here."""
    intervals = [{value} for value in answer_intervals(col, states)]
    # Copies differ only in the ID used to seed Anki's interval fuzz. They live
    # in the restored, disposable reference DB and never enter the study queue.
    columns = [row[1] for row in col.db.all("PRAGMA table_info(cards)") if row[1] != "id"]
    fields = ",".join(columns)
    first = col.db.scalar("SELECT max(id)+1 FROM cards")
    col.db.execute(f"""WITH RECURSIVE ids(id) AS (
        SELECT ? UNION ALL SELECT id+1 FROM ids WHERE id<?)
        INSERT INTO cards(id,{fields}) SELECT ids.id,{fields} FROM ids,cards WHERE cards.id=?""",
        first, first + 127, cid)
    try:
        # Keep discrete observed values. Even a value inside the range must be
        # rejected when it is absent (e.g. a fractional number of review days).
        for clone in range(first, first + 128):
            values = answer_intervals(col, col._backend.get_scheduling_states(clone))
            for observed, value in zip(intervals, values):
                observed.add(value)
    finally:
        col.db.execute("DELETE FROM cards WHERE id BETWEEN ? AND ?", first, first + 127)
    return [sorted(values) for values in intervals]


def review_trace(col, deck, ratings, repeat_step):
    """Drive the same public Anki reviewer operations used by its desktop client."""
    from anki.scheduler.v3 import CardAnswer

    col.decks.select(col.decks.id_for_name(deck))
    actions = []
    previous = None
    for rating in [*ratings, None]:
        advance = previous is not None and repeat_step and rating is not None
        if advance:
            # Advance the disposable card's due timestamp to avoid waiting for
            # each real-time step. Preserve its interval, memory, and step cursor.
            if previous.queue != 1:
                raise ValueError(f"{deck} expected an intraday step, got queue {previous.queue}")
            previous.due = int(time.time()) - 1
            col.update_card(previous)
        queue = col.sched.get_queued_cards()
        action = {"new": queue.new_count, "due": queue.learning_count + queue.review_count,
                  "advance": advance, "rating": rating}
        actions.append(action)
        if bool(queue.cards) != (rating is not None):
            raise ValueError(f"Unexpected Anki queue for {deck}: {action}")
        if rating is None:
            continue
        entry = queue.cards[0]
        card = col.get_card(entry.card.id)
        card.start_timer()
        action["intervals"] = interval_witnesses(col, card.id, entry.states)
        answer = col.sched.build_answer(card=card, states=entry.states,
                                        rating=getattr(CardAnswer, rating.upper()))
        col.sched.answer_card(answer)
        previous = col.get_card(card.id)
        action["reps"] = previous.reps
        if previous.memory_state:
            action["memory"] = [previous.memory_state.stability, previous.memory_state.difficulty]
    return {"deck": deck, "actions": actions}


def snapshot(package, review_scenarios=()):
    # The optional reference interpreter is needed only to make a snapshot.
    from anki._backend import RustBackend
    from anki.collection import Collection
    from anki.lang import set_lang

    set_lang("en")
    with ZipFile(package) as archive:
        entries = set(archive.namelist())
        generation = next((name for name in ("collection.anki21b", "collection.anki21",
                                             "collection.anki2") if name in entries), None)
        if generation is None:
            raise ValueError(f"No Anki collection found in {package}")
    with TemporaryDirectory(prefix="neondojo-anki-reference-") as directory:
        root = Path(directory)
        path = root / "collection.anki2"
        # Restore the package itself. Merging into a new Anki collection can
        # remap IDs, shift due dates and omit unreferenced media or templates.
        RustBackend().import_collection_package(
            col_path=str(path), backup_path=str(package.resolve()),
            media_folder=str(root / "collection.media"), media_db=str(root / "collection.media.db2"),
        )
        if generation == "collection.anki21b":
            original = path
        else:
            # Even restore (before Collection opens) upgrades schema-11 models
            # to protobuf. Take the legacy JSON from the original ZIP member.
            legacy = root / "original.sqlite"
            with ZipFile(package) as archive, archive.open(generation) as member, legacy.open("wb") as target:
                shutil.copyfileobj(member, target)
            original = legacy
        source = original_rows(original)
        registered_tags = tag_directory(original)
        settings = original_presets(original)
        with closing(Collection(str(path))) as col:
            records = collect_reference(col)
            assignments = {str(d["id"]): [d["name"], int(d["conf"]) if "conf" in d else None]
                           for d in col.decks.all()}
            records["deck_options"] = {"settings": settings, "assignments": assignments,
                                       "active": {name: int(did) for did, (name, _) in assignments.items()}}
            source["models"] = {str(m["id"]): model_projection(m) for m in col.models.all()}
            if review_scenarios:
                records["fsrs_enabled"] = bool(col.get_config("fsrs"))
                traces = [review_trace(col, *scenario) for scenario in review_scenarios]
                records["review_traces"] = traces
                cutoff = datetime.fromtimestamp(col._backend.sched_timing_today().next_day_at)
                day_intervals = {seconds for trace in traces for action in trace["actions"]
                                 for outcomes in action.get("intervals", []) for seconds in outcomes
                                 if seconds >= 86400}
                records["review_cutoffs"] = {
                    seconds: int((cutoff + timedelta(days=seconds // 86400 - 1)).timestamp())
                    for seconds in sorted(day_intervals)
                }
        source["links"] = {sig: sig[5:].rsplit(":", 1)[0] for sig in records["faces"]}
    return {
        "format": 3, "source": source, "anki": version("anki"), "package": file_hash(package),
        "generation": generation, "tag_directory": registered_tags, **records,
        "counts": {
            "notes": len(records["notes"]), "cards": len(records["cards"]),
            "decks": len(records["decks"]), "media": len(records["media"]),
            "note_types": len(source["models"]),
            "fields": sum(len(m["fields"]) for m in source["models"].values()),
            "templates": sum(len(m["templates"]) for m in source["models"].values()),
            "field_values": sum(len(n["fields"]) for n in records["notes"].values()),
            "tags": len(set(records["tags"]).union(t for n in records["notes"].values() for t in n["tags"])),
        },
    }


def summary(reference):
    return {
        "package": reference["package"], "generation": reference["generation"],
        "creation_time": reference["creation_time"],
        **{key: len(reference[key]) for key in ("notes", "cards", "media", "xg2anki")},
        "sections": {key: json_hash(value) for key, value in reference.items()
                     if isinstance(value, (dict, list)) and key not in ("progress", "counts", "tag_directory")},
    }


def library_faces(path, package_hash):
    # Compare the package-local media and the independently numbered playback lists.
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        db.execute("BEGIN")
        faces = {}
        for signature, number, front, back, css, tags, audio in db.execute(
            "SELECT c.signature,f.template_number,f.front,f.back,f.css,c.tags,n.audio "
            "FROM anki_card_faces f JOIN learning_cards c ON c.id=f.card_id "
            "LEFT JOIN anki_card_notes n ON n.card_id=f.card_id WHERE f.package=?",
            (package_hash,),
        ):
            clips = json.loads(audio) if audio else {"question": [], "answer": []}
            faces[signature] = {
                "front": text_hash(front), "back": text_hash(back), "css": text_hash(css),
                "template_number": number, "tags": sorted(json.loads(tags)), "decks": [],
                "front_audio": [{"filename": name} for name in clips["question"]],
                "back_audio": [{"filename": name} for name in clips["answer"]],
            }
        for signature, deck in db.execute(
            "SELECT c.signature,d.name FROM anki_card_faces f JOIN learning_cards c ON c.id=f.card_id "
            "JOIN deck_cards dc ON dc.card_id=c.id JOIN decks d ON d.id=dc.deck_id "
            "WHERE f.package=? ORDER BY d.name", (package_hash,),
        ):
            faces[signature]["decks"].append(deck)
        media = {name: sha256(content).hexdigest() for name, content in db.execute(
            "SELECT name,content FROM anki_media WHERE package=?", (package_hash,),
        )}
    return {"faces": faces, "media": media}


def stored_scheduling(path, package):
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        db.execute("BEGIN")
        db.row_factory = sqlite3.Row
        cards, progress = {}, {}
        for row in db.execute("SELECT * FROM anki_card_schedules WHERE package=?", (package,)):
            values = dict(row)
            key = str(values.pop("id"))
            values.pop("package")
            progress[key] = {"mod": values.pop("mod"), "usn": values.pop("usn")}
            cards[key] = values
        for cid, signature, due, reviews, created, held, stability, difficulty, is_new in db.execute(
            "SELECT p.source_id,c.signature,c.due_at,c.review_count+c.anki_review_count,c.created_at,p.held_until,c.stability,c.difficulty,c.study_is_new "
            "FROM anki_imported_progress p JOIN study_card_availability c ON c.id=p.card_id WHERE p.package=?",
            (package,),
        ):
            raw = cards[str(cid)]
            try:
                extras = json.loads(raw["data"] or "{}")
            except ValueError:
                extras = {}
            has_source_memory = raw["type"] and isinstance(extras, dict) and {"s", "d"} <= extras.keys()
            progress[str(cid)].update(signature=signature, reviews=reviews, new=bool(is_new),
                                      source_memory=[stability, difficulty] if has_source_memory else None,
                                      held_until=-1 if held == 2**63 - 1 else held // 1_000_000 if held else None,
                                      due_seconds=None if due == created else due // 1_000_000)
        reviews = {str(row[0]): list(row[1:]) for row in db.execute(
            "SELECT id,cid,usn,ease,ivl,lastIvl,factor,time,type FROM anki_package_revlog WHERE package=?",
            (package,),
        )}
        creation = db.execute("SELECT created_secs FROM anki_collection_timing WHERE package=?", (package,)).fetchone()
        return {"creation_time": creation[0] if creation else None, "cards": cards, "revlog": reviews, "progress": progress}


def stored_xg2anki(path, package):
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        records = {}
        for signature, raw in db.execute("""
            SELECT c.signature,c.payload FROM learning_cards c JOIN anki_card_notes n ON c.id=n.card_id
            WHERE n.package=? AND json_type(c.payload,'$.source.xg2anki')='object'""", (package,)):
            card = json.loads(raw)
            pos, ctx = card["position"], card["source"]["xg2anki"]
            records[signature] = dict(kind=card["kind"], board=pos["board"], player=pos["player"],
                dice=pos["dice"], xgid=ctx["xgid"], best=card["solution"]["decision"]["best"],
                source_best=card["solution"]["imported_best_action"], played=card["played"], players=card["players"], limit=ctx["max_cube_value"], beaver=ctx["beaver"],
                position=pos["position_id"], match_id=pos["gnubg_match_id"])
        return records


def differences(expected, actual, path=()):
    if isinstance(expected, dict) and isinstance(actual, dict):
        for key in sorted(expected.keys() | actual.keys()):
            child = (*path, str(key))
            if key not in actual:
                yield f"missing {json.dumps(child, ensure_ascii=False)}"
            elif key not in expected:
                yield f"unexpected {json.dumps(child, ensure_ascii=False)}"
            else:
                yield from differences(expected[key], actual[key], child)
    elif expected != actual:
        yield f"changed {json.dumps(path, ensure_ascii=False)}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    capture = commands.add_parser("snapshot", help="write Anki's reference snapshot to stdout")
    capture.add_argument("package", type=Path)
    capture.add_argument("--summary", action="store_true", help="emit counts and per-section digests")
    for name in ("compare", "compare-library", "compare-source", "compare-scheduling", "compare-presets", "compare-xg2anki"):
        compare = commands.add_parser(name, help=(
            "compare native XG2Anki decisions, rules, and plays" if name == "compare-xg2anki" else
            "compare preset settings and deck assignments" if name == "compare-presets" else
            "compare full snapshots" if name == "compare" else
            "compare stored original notes, models and links" if name == "compare-source" else
            "compare scheduling, effective due dates, review counts and logs" if name == "compare-scheduling" else
            "compare stored faces, deck memberships, tags and media in a SQLite library"
        ))
        compare.add_argument("reference", type=Path)
        compare.add_argument("actual", type=Path)
    args = parser.parse_args()
    if args.command == "snapshot":
        # Anki prints slow-call diagnostics to stdout.
        with redirect_stdout(sys.stderr):
            reference = snapshot(args.package)
        if args.summary:
            reference = summary(reference)
        print(json.dumps(reference, ensure_ascii=False, indent=2, sort_keys=True))
        return 0
    expected = json.loads(args.reference.read_text(encoding="utf-8"))
    if args.command == "compare-xg2anki":
        actual = stored_xg2anki(args.actual, expected["package"])
        expected = expected["xg2anki"]
    elif args.command == "compare-source":
        actual = stored_model(args.actual, expected["package"])
        if "tag_directory" in expected:
            actual["tag_directory"] = tag_directory(args.actual, expected["package"])
            expected["source"]["tag_directory"] = expected["tag_directory"]
        expected = expected["source"]
    elif args.command == "compare-presets":
        if "deck_options" not in expected:
            parser.error("Regenerate the Anki snapshot to check deck presets.")
        actual = stored_deck_options(args.actual, expected["package"])
        expected = expected["deck_options"]
    elif args.command == "compare-scheduling":
        if "progress" not in expected:
            parser.error("Regenerate the Anki snapshot to check effective due dates and review counts.")
        actual = stored_scheduling(args.actual, expected["package"])
        expected = {key: expected[key] for key in actual}
    elif args.command == "compare-library":
        actual = library_faces(args.actual, expected["package"])
        expected = {key: expected[key] for key in ("faces", "media")}
    else:
        actual = json.loads(args.actual.read_text(encoding="utf-8"))
    count = 0
    for difference in differences(expected, actual):
        if count < 20:
            print(difference)
        count += 1
    print(f"{count} differences")
    return int(count != 0)


if __name__ == "__main__":
    raise SystemExit(main())
