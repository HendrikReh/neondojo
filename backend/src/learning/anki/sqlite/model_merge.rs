//! Reconcile the indexed fields/templates of two original Anki definitions.
use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

pub(super) fn elements<'a>(model: &'a Value, key: &str) -> Result<&'a [Value]> {
    model[key]
        .as_array()
        .map(Vec::as_slice)
        .context("Anki note type has no fields or templates")
}

pub(super) fn ordinal(item: &Value) -> Result<usize> {
    item["ord"]
        .as_u64()
        .and_then(|i| usize::try_from(i).ok())
        .context("Invalid Anki element ordinal")
}

pub(super) fn matches(a: &Value, b: &Value) -> bool {
    match (a["id"].as_i64(), b["id"].as_i64()) {
        (Some(a), Some(b)) => a == b,
        _ => a["name"]
            .as_str()
            .is_some_and(|name| Some(name) == b["name"].as_str()),
    }
}

fn renamed_template(template: &mut Value, names: &BTreeMap<String, String>) {
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{([^{}]+)\}\}").unwrap());
    if names.is_empty() {
        return;
    }
    for key in ["qfmt", "afmt", "bqfmt", "bafmt"] {
        let Some(text) = template[key].as_str() else {
            continue;
        };
        let revised = TOKENS.replace_all(text, |c: &regex::Captures<'_>| {
            let expression = c[1].trim();
            let stripped = expression.trim_start_matches(['#', '^', '/']);
            let last = stripped.rsplit(':').next().unwrap_or(stripped);
            let name = if names.contains_key(stripped) {
                stripped
            } else {
                last
            };
            if let Some(new) = names.get(name) {
                format!(
                    "{{{{{}{new}}}}}",
                    &expression[..expression.len() - name.len()]
                )
            } else {
                c[0].to_owned()
            }
        });
        if !matches!(revised, std::borrow::Cow::Borrowed(_)) {
            template[key] = revised.into_owned().into();
        }
    }
}

/// Keep preferred ordinals, append distinct secondary elements, and bind
/// retained secondary templates to the correct fields after a stable-ID rename.
pub(super) fn merge(preferred: &Value, secondary: &Value) -> Result<Value> {
    ensure!(
        preferred["type"] == secondary["type"],
        "Cannot merge a cloze note type with a standard note type"
    );
    let mut model = preferred.clone();
    let mut renamed = BTreeMap::new();
    for key in ["flds", "tmpls"] {
        let items = model[key]
            .as_array_mut()
            .context("Malformed Anki note type")?;
        let mut next = items
            .iter()
            .map(ordinal)
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .max()
            .map_or(0, |n| n + 1);
        let mut names: BTreeSet<String> = items
            .iter()
            .filter_map(|i| i["name"].as_str().map(str::to_owned))
            .collect();
        for other in elements(secondary, key)? {
            let from = other["name"]
                .as_str()
                .context("Missing Anki field or template name")?;
            if let Some(current) = items.iter().find(|item| matches(item, other)) {
                if key == "flds" && current["name"] != from {
                    renamed.insert(
                        from.to_owned(),
                        current["name"]
                            .as_str()
                            .context("Invalid field name")?
                            .to_owned(),
                    );
                }
                continue;
            }
            let mut item = other.clone();
            let mut name = from.to_owned();
            for suffix in 2.. {
                if names.insert(name.clone()) {
                    break;
                }
                name = format!("{from} ({suffix})");
            }
            if key == "flds" && name != from {
                renamed.insert(from.to_owned(), name.clone());
            }
            item["name"] = name.into();
            item["ord"] = next.into();
            next += 1;
            if key == "tmpls" {
                renamed_template(&mut item, &renamed);
            }
            items.push(item);
        }
    }
    Ok(model)
}

pub(super) fn values(
    target: &Value,
    primary: (&Value, &str),
    secondary: (&Value, &str),
) -> Result<String> {
    let source = |(model, raw): (&Value, &str)| -> Result<Vec<(Value, String)>> {
        let values = raw.split('\x1f').collect::<Vec<_>>();
        elements(model, "flds")?
            .iter()
            .map(|f| {
                Ok((
                    f.clone(),
                    values.get(ordinal(f)?).copied().unwrap_or("").to_owned(),
                ))
            })
            .collect()
    };
    let first = source(primary)?;
    let second = source(secondary)?;
    let mut values = Vec::new();
    for field in elements(target, "flds")? {
        let n = ordinal(field)?;
        ensure!(n < 32768, "Anki note has too many fields");
        if n >= values.len() {
            values.resize(n + 1, "");
        }
        values[n] = first
            .iter()
            .chain(&second)
            .find(|(f, _)| matches(f, field))
            .map(|(_, v)| v.as_str())
            .unwrap_or("");
    }
    Ok(values.join("\x1f"))
}
