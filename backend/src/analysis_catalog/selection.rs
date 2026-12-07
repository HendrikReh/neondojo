use crate::model::Job;
use uuid::Uuid;

#[derive(Debug)]
pub(crate) enum SelectedAnalysis {
    Job(Box<Job>),
    Imported { match_id: Uuid },
}
impl SelectedAnalysis {
    pub(crate) fn id(&self) -> String {
        match self {
            Self::Job(job) => format!("job:{}", job.id),
            Self::Imported { match_id } => format!("imported:{match_id}"),
        }
    }
}


