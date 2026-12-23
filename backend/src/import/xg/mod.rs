//! Decoder for the public XG2 RichGame/ZLIBArchive container and TSaveRec.
//! Format references and fixture provenance live in tests/fixtures/README.md.
mod analysis;
mod container;
mod convert;
mod rating;
pub(crate) use rating::{XgMatchRating, read_rating};
mod rollout;
#[cfg(test)]
mod tests;

pub(crate) use container::xg_rollout_stream;
pub(super) use container::{
    ARCHIVE_FOOTER_BYTES, MATCH_MAGIC, RECORD_BYTES, REGISTRY_ENTRY_BYTES, RICH_HEADER_BYTES, crc32,
};
#[cfg(test)]
pub(super) use container::{main_records, xg_beaver_rule};
pub use convert::convert_xg;
#[cfg(test)]
pub(crate) use convert::xg_to_sgf;
pub use rollout::XgRolloutDetail;
pub(crate) use rollout::decode_xg_rollout;

pub(crate) fn rollout_rules(input: &[u8]) -> anyhow::Result<(bool, i32)> {
    let records = container::main_records(input)?;
    let header = records
        .get(..RECORD_BYTES)
        .ok_or_else(|| anyhow::anyhow!("Truncated XG header"))?;
    anyhow::ensure!(
        header[8] == 0 && (24..=40).contains(&container::i32_at(header, 552)?),
        "Unsupported XG rules header"
    );
    let exponent = container::i32_at(header, 612)?;
    anyhow::ensure!((1..=15).contains(&exponent), "Unsupported XG cube limit");
    Ok((container::bool_at(header, 102)?, 1 << exponent))
}
