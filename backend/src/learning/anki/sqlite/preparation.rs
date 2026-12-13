use super::super::{flashcards::PackageCard, source_model::SourceModel};
use super::*;
use std::collections::HashMap;

/// Speculative faces are valid only for the exact inputs chosen by the writer.
/// Keep the original note index instead of copying fields for every sibling.
pub(super) struct PreparedSource {
    pub source: SourceModel,
    faces: Vec<Option<Box<Face>>>,
}

struct Face {
    note: usize,
    model_digest: String,
    card: PreparedCard,
}

impl PreparedSource {
    pub fn new(source: SourceModel, cards: &[PackageCard]) -> Self {
        let mut notes = HashMap::new();
        for (index, note) in source.notes.iter().enumerate() {
            // The first occurrence wins, as in SourceModel::save.
            notes.entry(note.guid.as_str()).or_insert(index);
        }
        let mut models = conflicts::Definitions::default();
        let mut decoded = HashMap::new();
        let mut remaining = super::super::flashcards::MAX_CARD_RECORDS_BYTES;
        let mut faces = Vec::with_capacity(cards.len());
        // A conflict may keep or skip a card with an invalid incoming
        // template. Defer such errors to the actual selection in the write.
        let mut prepare = |card: &PackageCard| -> Option<Box<Face>> {
            let PackageCard::Source(card) = card else {
                return None;
            };
            let index = *notes.get(card.guid.as_str())?;
            let note = &source.notes[index];
            let model = decoded
                .entry(note.model)
                .or_insert_with(|| {
                    let raw = serde_json::from_str(source.models.get(&note.model)?).ok()?;
                    models.intern(raw).ok()
                })
                .as_ref()?;
            let card = render_card(
                &model.view,
                &note.fields,
                &note.tags,
                RenderCard {
                    guid: &card.guid,
                    deck: &card.deck,
                    number: card.number,
                    flags: card.flags,
                    source_id: card.source_id,
                },
            )
            .ok()?;
            Some(Box::new(Face {
                note: index,
                model_digest: model.digest.clone(),
                card,
            }))
        };
        for card in cards {
            let face = prepare(card);
            if let Some(face) = &face
                && charge_card(&mut remaining, &face.card).is_err()
            {
                // Publication charges the actual selected faces, including
                // retained cards, against the package limit.
                break;
            }
            faces.push(face);
        }
        Self { source, faces }
    }

    pub fn take(
        &mut self,
        index: usize,
        plan: &conflicts::Plan,
        number: i32,
    ) -> Option<PreparedCard> {
        let face = self.faces.get_mut(index)?.take()?;
        let note = &self.source.notes[face.note];
        (face.card.template_number == number
            && face.model_digest == plan.model.digest
            && note.fields == plan.fields
            && note.tags == plan.tags)
            .then_some(face.card)
    }
}
