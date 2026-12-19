//! Named instructions shared by all profiles on this Mac. The text files
//! seed a new library and can be restored explicitly in Settings.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

/// Immutable grounding rules prepended to every AI assessment prompt (default
/// and user-defined). Kept static at byte 0 of the system prompt so Splash's
/// KV prefix cache reuses it across every decision and match.
pub const BASE_SYSTEM_PROMPT: &str = include_str!("base_system_prompt.txt");

/// Version tag identifying the immutable base grounding layer.
pub const BASE_SYSTEM_PROMPT_VERSION: &str = "base-v1";

/// Combine the immutable [`BASE_SYSTEM_PROMPT`] prefix with a default or
/// user-defined coaching prompt.
pub fn compose_system_prompt(coaching_prompt: &str) -> String {
    let coaching = coaching_prompt.trim();
    if coaching.is_empty() {
        BASE_SYSTEM_PROMPT.trim().to_owned()
    } else {
        format!(
            "{}\n\n[COACHING_INSTRUCTIONS]\n{}",
            BASE_SYSTEM_PROMPT.trim(),
            coaching
        )
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredPrompt")]
pub struct AssessmentPrompt {
    pub id: Uuid,
    pub name: String,
    pub text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredPrompt {
    id: Option<Uuid>,
    name: String,
    text: String,
}

impl From<StoredPrompt> for AssessmentPrompt {
    fn from(entry: StoredPrompt) -> Self {
        // Old prompt files and first-run defaults need repeatable IDs even
        // before the next Apply. After that, renames keep the persisted ID.
        let id = entry.id.unwrap_or_else(|| {
            let mut bytes = [0; 16];
            blake3::Hasher::new_derive_key("NeonDojo assessment prompt")
                .update(entry.name.trim().to_lowercase().as_bytes())
                .finalize_xof()
                .fill(&mut bytes);
            Uuid::from_bytes(bytes)
        });
        Self {
            id,
            name: entry.name,
            text: entry.text,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssessmentPrompts {
    pub selected: usize,
    pub entries: Vec<AssessmentPrompt>,
}

impl Default for AssessmentPrompts {
    fn default() -> Self {
        Self {
            selected: 0,
            entries: [
                ("Match coach", include_str!("prompt.txt")),
                ("Quick review", include_str!("quick_review.txt")),
                ("Practice plan", include_str!("practice_plan.txt")),
            ]
            .into_iter()
            .map(|(name, text)| {
                StoredPrompt {
                    id: None,
                    name: name.into(),
                    text: text.into(),
                }
                .into()
            })
            .collect(),
        }
    }
}

impl AssessmentPrompts {
    pub const MAX_NAME_CHARS: usize = 80;
    pub const MAX_TEXT_CHARS: usize = 16_000;

    pub fn active(&self) -> Option<&AssessmentPrompt> {
        self.entries.get(self.selected)
    }

    /// An intentionally empty library disables new assessments. A missing
    /// settings file, by contrast, starts with the editable examples.
    pub fn valid(&self) -> bool {
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        self.selected < self.entries.len().max(1)
            && self.entries.iter().all(|entry| {
                let name = entry.name.trim();
                !entry.id.is_nil()
                    && ids.insert(entry.id)
                    && !name.is_empty()
                    && entry.name.chars().count() <= Self::MAX_NAME_CHARS
                    && !entry.name.chars().any(char::is_control)
                    && names.insert(name.to_lowercase())
                    && !entry.text.trim().is_empty()
                    && entry.text.chars().count() <= Self::MAX_TEXT_CHARS
                    && !entry.text.contains('\0')
            })
    }
}
