//! Versioned, engine-free classification of saved immutable position contexts.
use crate::game_plan::GamePlan;
pub(crate) mod sqlite;


pub(crate) fn label(plan: GamePlan) -> &'static str {
    match plan {
        GamePlan::Opening => "opening",
        GamePlan::PureRace => "pure_race",
        GamePlan::Racing => "racing",
        GamePlan::Attacking => "attacking",
        GamePlan::Priming => "priming",
        GamePlan::Anchoring => "anchoring",
    }
}

