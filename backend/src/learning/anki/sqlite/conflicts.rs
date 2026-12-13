//! Resolve a GUID once before publishing any of its sibling cards.
use super::{model_merge as merge, *};
use crate::learning::AnkiReimportPolicy;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

pub(super) struct Definition {
    raw: Value,
    pub view: super::super::template::Model,
    pub(super) digest: String,
}
impl Definition {
    fn number(&self, source: &Definition, source_number: i32) -> Result<Option<i32>> {
        if self.raw["type"] == 1 && source.raw["type"] == 1 {
            return Ok(Some(source_number));
        }
        let Some(other) = merge::elements(&source.raw, "tmpls")?
            .iter()
            .find(|t| t["ord"].as_i64() == Some(i64::from(source_number) - 1))
        else {
            return Ok(None);
        };
        let found = merge::elements(&self.raw, "tmpls")?
            .iter()
            .filter(|t| merge::matches(t, other))
            .collect::<Vec<_>>();
        ensure!(found.len() <= 1, "Ambiguous Anki template identity");
        found
            .first()
            .map(|t| Ok(i32::try_from(merge::ordinal(t)? + 1)?))
            .transpose()
    }
    fn modified(&self) -> i64 {
        self.raw["mod"].as_i64().unwrap_or(0)
    }
}

#[derive(Default)]
pub(super) struct Definitions {
    sources: BTreeMap<(String, i64), Rc<Definition>>,
    by_hash: BTreeMap<String, Rc<Definition>>,
}
impl Definitions {
    pub(super) fn intern(&mut self, raw: Value) -> Result<Rc<Definition>> {
        let json = serde_json::to_string(&raw)?;
        let digest = format!("{:x}", Sha256::digest(json.as_bytes()));
        if let Some(model) = self.by_hash.get(&digest) {
            return Ok(model.clone());
        }
        let model = Rc::new(Definition {
            view: serde_json::from_str(&json)?,
            raw,
            digest: digest.clone(),
        });
        self.by_hash.insert(digest, model.clone());
        Ok(model)
    }
    fn source(&mut self, tx: &WriteTx<'_>, package: &str, id: i64) -> Result<Rc<Definition>> {
        let key = (package.to_owned(), id);
        if let Some(m) = self.sources.get(&key) {
            return Ok(m.clone());
        }
        let raw: String = tx
            .prepare_cached(
                "SELECT definition FROM anki_note_types WHERE package=?1 AND source_id=?2",
            )?
            .query_row(params![package, id], |r| r.get(0))?;
        let model = self.intern(serde_json::from_str(&raw)?)?;
        self.sources.insert(key, model.clone());
        Ok(model)
    }
    fn previous(
        &mut self,
        tx: &WriteTx<'_>,
        package: &str,
        id: i64,
        merged: Option<String>,
    ) -> Result<Rc<Definition>> {
        if let Some(hash) = merged {
            if let Some(m) = self.by_hash.get(&hash) {
                return Ok(m.clone());
            }
            let raw: String = tx
                .prepare_cached("SELECT definition FROM anki_merged_models WHERE digest=?1")?
                .query_row([hash], |r| r.get(0))?;
            return self.intern(serde_json::from_str(&raw)?);
        }
        self.source(tx, package, id)
    }
}

pub(super) struct Previous {
    pub id: Uuid,
    pub signature: String,
    pub package: String,
    pub source_number: i32,
    pub source_id: i64,
    from_portable_snapshot: bool,
    media: String,
    number: i32,
    model: Rc<Definition>,
    fields: String,
    tags: String,
    modified: i64,
    pub flags: i64,
    pub deck: String,
}
pub(super) struct Plan {
    incoming: Rc<Definition>,
    pub model: Rc<Definition>,
    pub media: String,
    pub fields: String,
    pub tags: String,
    modified: i64,
    projection: bool,
    refresh_original: bool,
    keep: bool,
    incompatible: bool,
    existing: Vec<Previous>,
    claimed: BTreeSet<Uuid>,
    signatures: BTreeSet<String>,
}
pub(super) struct Retained<'a> {
    pub card: &'a Previous,
    pub number: i32,
}
pub(super) enum Choice {
    Skip,
    Keep(Uuid),
    Render { signature: String, number: i32 },
}

impl Plan {
    pub fn load(
        tx: &WriteTx<'_>,
        package: &str,
        guid: &str,
        policy: AnkiReimportPolicy,
        models: &mut Definitions,
    ) -> Result<Self> {
        let (id, fields,tags,modified):(i64,String,String,i64)=tx.prepare_cached("SELECT model_id,fields,tags,modified_secs FROM anki_notes WHERE package=?1 AND guid=?2")?
            .query_row(params![package,guid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
        let incoming = models.source(tx, package, id)?;
        let mut existing = Vec::new();
        let mut statement=tx.prepare_cached("SELECT c.id,c.signature,l.package,f.template_number,coalesce(p.template_number,f.template_number),
            n.model_id,p.model_digest,coalesce(p.fields,n.fields),coalesce(p.tags,n.tags),coalesce(p.modified_secs,n.modified_secs),
            coalesce(p.display_deck,d.name,(SELECT sd.name FROM decks sd JOIN deck_cards dc ON sd.id=dc.deck_id WHERE dc.card_id=c.id ORDER BY sd.name LIMIT 1),''), f.package,coalesce(p.flags,0),
            coalesce(h.source_card_id,(SELECT s.id FROM anki_card_schedules s
                WHERE (s.package,s.nid,s.ord)=(l.package,n.source_id,f.template_number-1)),0)
            FROM anki_card_notes l JOIN learning_cards c ON c.id=l.card_id JOIN anki_card_faces f ON f.card_id=c.id
            JOIN anki_notes n USING(package,guid) LEFT JOIN anki_merged_cards p ON p.card_id=c.id
            LEFT JOIN anki_card_homes h ON h.card_id=c.id LEFT JOIN anki_package_decks d ON (d.package,d.source_id)=(h.package,h.source_id)
            WHERE l.guid=?1 ORDER BY coalesce(p.modified_secs,n.modified_secs) DESC,c.signature")?;
        let mut rows = statement.query([guid])?;
        while let Some(row) = rows.next()? {
            let previous_package: String = row.get(2)?;
            let from_portable_snapshot =
                super::super::flashcards::portable_source_hash(&previous_package)
                    .is_some_and(|source| source.eq_ignore_ascii_case(package));
            let model = models.previous(tx, &previous_package, row.get(5)?, row.get(6)?)?;
            existing.push(Previous {
                id: row.get::<_, Id>(0)?.0,
                signature: row.get(1)?,
                package: previous_package,
                source_number: row.get(3)?,
                source_id: row.get(13)?,
                from_portable_snapshot,
                number: row.get(4)?,
                model,
                fields: row.get(7)?,
                tags: row.get(8)?,
                modified: row.get(9)?,
                deck: row.get(10)?,
                media: row.get(11)?,
                flags: row.get(12)?,
            });
        }
        let signatures = existing.iter().map(|c| c.signature.clone()).collect();
        let mut plan = Self {
            model: incoming.clone(),
            media: package.to_owned(),
            incoming,
            fields,
            tags,
            modified,
            projection: false,
            refresh_original: false,
            keep: false,
            incompatible: false,
            existing,
            claimed: BTreeSet::new(),
            signatures,
        };
        let Some(old) = plan.existing.first() else {
            return Ok(plan);
        };
        // The original archive is authoritative for a portable snapshot of it.
        // The explicit Keep and Merge policies still operate on local content.
        plan.refresh_original = policy == AnkiReimportPolicy::Update && old.from_portable_snapshot;
        // A cloze number identifies a deletion, while a regular card number
        // identifies a template. Anki cannot reconcile these identities.
        if !plan.refresh_original && plan.incoming.raw["type"] != old.model.raw["type"] {
            ensure!(
                policy != AnkiReimportPolicy::MergeNoteTypes,
                "Cannot merge a cloze note type with a standard note type"
            );
            plan.incompatible = true;
            return Ok(plan);
        }
        let keep_mine = policy == AnkiReimportPolicy::KeepMine;
        let new_note = plan.refresh_original || (!keep_mine && plan.modified > old.modified);
        let new_model = plan.refresh_original
            || (!keep_mine && plan.incoming.modified() > old.model.modified());
        let same_revision = old.package == package;
        plan.keep = keep_mine
            || (!same_revision && !new_note && !new_model && policy == AnkiReimportPolicy::Update);
        let (primary, secondary) = if new_model {
            (&plan.incoming, &old.model)
        } else {
            (&old.model, &plan.incoming)
        };
        plan.model = if policy == AnkiReimportPolicy::MergeNoteTypes || keep_mine {
            if primary.digest == secondary.digest {
                primary.clone()
            } else {
                models.intern(merge::merge(&primary.raw, &secondary.raw)?)?
            }
        } else {
            primary.clone()
        };
        let from_incoming = (&plan.incoming.raw, plan.fields.as_str());
        let from_old = (&old.model.raw, old.fields.as_str());
        let values = if new_note {
            if plan.model.digest == plan.incoming.digest {
                plan.fields.clone()
            } else {
                merge::values(&plan.model.raw, from_incoming, from_old)?
            }
        } else if plan.model.digest == old.model.digest {
            old.fields.clone()
        } else {
            merge::values(&plan.model.raw, from_old, from_incoming)?
        };
        plan.projection = plan.model.digest != plan.incoming.digest
            || values != plan.fields
            || (!new_note && (plan.tags != old.tags || plan.modified != old.modified));
        if plan.projection || policy == AnkiReimportPolicy::MergeNoteTypes {
            let (primary, other) = if new_note {
                (package, old.media.as_str())
            } else {
                (old.media.as_str(), package)
            };
            plan.media = super::merged_media::namespace(tx, primary, other)?;
        }
        plan.fields = values;
        if !new_note {
            plan.tags = old.tags.clone();
            plan.modified = old.modified;
        }
        Ok(plan)
    }

    pub fn original(
        &self,
        tx: &WriteTx<'_>,
        package: &str,
        c: &super::super::native_package::SourceCard,
    ) -> Result<PreparedCard> {
        let (fields, tags): (String, String) = tx
            .prepare_cached("SELECT fields,tags FROM anki_notes WHERE package=?1 AND guid=?2")?
            .query_row(params![package, c.guid], |r| Ok((r.get(0)?, r.get(1)?)))?;
        render_card(
            &self.incoming.view,
            &fields,
            &tags,
            RenderCard {
                guid: &c.guid,
                deck: &c.deck,
                number: c.number,
                flags: c.flags,
                source_id: c.source_id,
            },
        )
    }

    pub fn select(&mut self, guid: &str, number: i32) -> Result<Choice> {
        if self.incompatible {
            return Ok(Choice::Skip);
        }
        let mut matched = None;
        for old in &self.existing {
            let same_card = if self.refresh_original && old.from_portable_snapshot {
                old.source_number == number
            } else {
                old.model.number(&self.incoming, number)? == Some(old.number)
            };
            if same_card {
                ensure!(
                    matched.is_none(),
                    "Multiple local cards match an Anki template"
                );
                matched = Some(old);
            }
        }
        let signature = if let Some(old) = matched {
            self.claimed.insert(old.id);
            if self.keep {
                return Ok(Choice::Keep(old.id));
            }
            old.signature.clone()
        } else {
            let direct = format!("anki:{guid}:{number}");
            if self.signatures.insert(direct.clone()) {
                direct
            } else {
                let max = self
                    .signatures
                    .iter()
                    .filter_map(|s| s.rsplit(':').next()?.parse::<i64>().ok())
                    .max()
                    .unwrap_or(0);
                let free = format!(
                    "anki:{guid}:{}",
                    max.checked_add(1).context("Anki card ordinal overflow")?
                );
                self.signatures.insert(free.clone());
                free
            }
        };
        // A hitherto unseen card from an older package can have a template
        // absent in a later model. Its original face is still importable.
        let number = self.model.number(&self.incoming, number)?.unwrap_or(0);
        Ok(Choice::Render { signature, number })
    }
    pub fn store(
        &self,
        tx: &WriteTx<'_>,
        id: Uuid,
        number: i32,
        force: bool,
        deck: &str,
        flags: i64,
    ) -> Result<()> {
        if !self.projection && !force && flags == 0 || number == 0 {
            tx.prepare_cached("DELETE FROM anki_merged_cards WHERE card_id=?1")?
                .execute([Id(id)])?;
            return Ok(());
        }
        tx.prepare_cached("INSERT INTO anki_merged_models VALUES(?1,?2) ON CONFLICT DO NOTHING")?
            .execute(params![self.model.digest, Json(&self.model.raw)])?;
        tx.prepare_cached("INSERT INTO anki_merged_cards VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(card_id) DO UPDATE SET
            model_digest=excluded.model_digest,fields=excluded.fields,tags=excluded.tags,modified_secs=excluded.modified_secs,template_number=excluded.template_number,display_deck=excluded.display_deck,flags=excluded.flags")?.execute(
            params![Id(id),self.model.digest,self.fields,self.tags,self.modified,number,deck,flags])?;
        Ok(())
    }
    pub fn retained(&self) -> Result<Vec<Retained<'_>>> {
        let mut saved = Vec::new();
        for old in &self.existing {
            if !self.claimed.contains(&old.id)
                && let Some(number) = self.model.number(&old.model, old.number)?
            {
                saved.push(Retained { card: old, number });
            }
        }
        Ok(saved)
    }
}
