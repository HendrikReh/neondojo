use super::*;
use anyhow::Result;
use sha2::{Digest, Sha256};

pub(super) fn namespace(tx: &WriteTx<'_>, primary: &str, secondary: &str) -> Result<String> {
    if primary == secondary {
        return Ok(primary.to_owned());
    }
    let mut sources = Vec::new();
    for package in [primary, secondary] {
        let mut stmt = tx.prepare_cached(
            "SELECT source FROM anki_media_layers WHERE namespace=? ORDER BY priority",
        )?;
        let mut row = stmt.query([package])?;
        let mut layered = false;
        while let Some(r) = row.next()? {
            layered = true;
            let source: String = r.get(0)?;
            if !sources.contains(&source) {
                sources.push(source);
            }
        }
        if !layered
            && !sources.iter().any(|s| s == package)
            && tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM anki_media WHERE package=?)",
                [package],
                |r| r.get::<_, bool>(0),
            )?
        {
            sources.push(package.to_owned());
        }
    }
    if sources.len() < 2 {
        return Ok(sources
            .into_iter()
            .next()
            .unwrap_or_else(|| primary.to_owned()));
    }
    let mut hash = Sha256::new();
    hash.update(b"NeonDojo merged media\0");
    for source in &sources {
        hash.update(source.as_bytes());
        hash.update([0]);
    }
    let namespace = format!("{:x}", hash.finalize());
    for (index, source) in sources.iter().enumerate() {
        tx.execute(
            "INSERT INTO anki_media_layers VALUES(?,?,?) ON CONFLICT DO NOTHING",
            params![namespace, index, source],
        )?;
    }
    Ok(namespace)
}

// .ndeck stores the resolved bytes under the derived namespace. The original
// package media remain immutable when either a library or a deck is restored.
pub(in crate::learning::anki) const EXPORT:&str = "WITH sources(package,priority) AS (
    SELECT ?1,-1 UNION ALL SELECT source,priority FROM anki_media_layers WHERE namespace=?1),
    names AS (SELECT m.name,s.package,row_number() OVER(PARTITION BY m.name ORDER BY s.priority) AS n
        FROM sources s JOIN anki_media m ON m.package=s.package)
    SELECT m.name,m.content_type,m.content FROM names JOIN anki_media m USING(package,name)
    WHERE names.n=1 ORDER BY m.name";
