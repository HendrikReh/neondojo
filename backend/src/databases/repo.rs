use super::*;





#[derive(Clone, Copy)]
pub(super) enum DatabaseRemoval {
    Clear,
    Delete { delete_matches: bool },
}











pub(super) type ExportFile = (Uuid, String, Vec<u8>);

pub(super) struct XgSource {
    pub(super) id: Uuid,
    pub(super) filename: String,
    pub(super) sgf: String,
    pub(super) played_on: Option<NaiveDate>,
    pub(super) tournament: Option<String>,
    pub(super) round: Option<String>,
    pub(super) place: Option<String>,
}

pub(super) enum ExportSources {
    Files(Vec<ExportFile>),
    Xg(Vec<XgSource>),
}

