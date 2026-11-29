//! Decoder for the public XG2 RichGame/ZLIBArchive container and TSaveRec.
//! Format references and fixture provenance live in tests/fixtures/README.md.
mod analysis;
mod container;
mod convert;
mod rollout;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) use container::main_records;
pub(super) use container::{
    ARCHIVE_FOOTER_BYTES, MATCH_MAGIC, RECORD_BYTES, REGISTRY_ENTRY_BYTES, RICH_HEADER_BYTES,
    crc32, read_match_context,
};
pub(crate) use container::{xg_beaver_rule, xg_rollout_stream};
pub use convert::{convert_xg, xg_to_sgf};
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
