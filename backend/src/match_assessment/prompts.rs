//! Named instructions shared by all profiles on this Mac. The text files
//! seed a new library and can be restored explicitly in Settings.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssessmentPrompt {
    pub name: String,
    pub text: String,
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
            .map(|(name, text)| AssessmentPrompt {
                name: name.into(),
                text: text.into(),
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
        self.selected < self.entries.len().max(1)
            && self.entries.iter().all(|entry| {
                let name = entry.name.trim();
                !name.is_empty()
                    && entry.name.chars().count() <= Self::MAX_NAME_CHARS
                    && !entry.name.chars().any(char::is_control)
                    && names.insert(name.to_lowercase())
                    && !entry.text.trim().is_empty()
                    && entry.text.chars().count() <= Self::MAX_TEXT_CHARS
                    && !entry.text.contains('\0')
            })
    }
}
