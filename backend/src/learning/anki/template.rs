//! Render a stored Anki template without evaluating deck JavaScript. Keep the
//! intermediate type-answer marker until the reviewer chooses a side.
use super::{
    audio::{self, CardAudio},
    flashcards::Side,
};
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde::Deserialize;
use std::{collections::HashMap, sync::LazyLock};

pub(super) const MAX_FACE: usize = 2 * 1024 * 1024;

#[derive(Deserialize)]
pub(super) struct Model {
    pub name: String,
    #[serde(rename = "type")]
    kind: u8,
    pub css: String,
    flds: Vec<Field>,
    tmpls: Vec<Template>,
}

#[derive(Deserialize)]
struct Field {
    name: String,
    ord: usize,
}
#[derive(Deserialize)]
struct Template {
    name: String,
    ord: usize,
    qfmt: String,
    afmt: String,
}

pub(super) struct RenderedFaces {
    pub front: String,
    pub back: String,
    pub prompt: String,
    pub audio: CardAudio,
}

impl Model {
    pub fn fields<'a>(&'a self, raw: &'a str) -> HashMap<&'a str, &'a str> {
        let values: Vec<_> = raw.split('\x1f').take(self.flds.len()).collect();
        self.flds
            .iter()
            .map(|f| (f.name.as_str(), values.get(f.ord).copied().unwrap_or("")))
            .collect()
    }

    pub fn render(
        &self,
        raw: &str,
        tags: &str,
        deck: &str,
        number: i32,
        flags: i64,
    ) -> Result<RenderedFaces> {
        let ord = if self.kind == 1 {
            0
        } else {
            usize::try_from(number - 1)?
        };
        let template = self
            .tmpls
            .iter()
            .find(|t| t.ord == ord)
            .context("Missing Anki card template")?;
        ensure!(self.css.len() <= 1024 * 1024, "Anki card CSS is too large");
        let mut fields = self.fields(raw);
        let prompt = fields
            .get("Title")
            .map(|v| v.trim())
            .filter(|v| !v.is_empty() && !v.contains('<') && v.len() <= 500)
            .unwrap_or(&self.name)
            .to_string();
        let tags = tags.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
        let flag = format!("flag{}", flags & 7);
        let card_condition = format!("c{number}");
        fields.entry(&card_condition).or_insert("1");
        fields.entry("FrontSide").or_insert("");
        for (key, value) in [
            ("Tags", tags.as_str()),
            ("Type", &self.name),
            ("Deck", deck),
            ("Subdeck", deck.rsplit("::").next().unwrap_or(deck)),
            ("Card", &template.name),
            ("CardFlag", &flag),
        ] {
            fields.entry(key).or_insert(value);
        }
        let front = expand(&template.qfmt, &fields, number, Side::Front)?;
        let mut audio = CardAudio::default();
        let front = audio::extract(front, 'q', &mut audio.question)?;
        fields.insert("FrontSide", &front);
        let back = expand(&template.afmt, &fields, number, Side::Back)?;
        let back = audio::extract(back, 'a', &mut audio.answer)?;
        for (face, side) in [(&front, Side::Front), (&back, Side::Back)] {
            ensure!(
                !face.contains("[anki:tts"),
                "Anki text-to-speech is unsupported"
            );
            if face.contains("[[type:") {
                reviewer(face, &fields, number, side)?;
            }
        }
        Ok(RenderedFaces {
            front,
            back,
            prompt,
            audio,
        })
    }
}

pub(super) fn append(out: &mut String, text: &str) -> Result<()> {
    ensure!(
        text.len() <= MAX_FACE - out.len(),
        "Anki card face is too large"
    );
    out.push_str(text);
    Ok(())
}

static EMPTY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:\s|</?(?:br|div)\s*/?>)*$").unwrap());

fn expand(
    mut input: &str,
    fields: &HashMap<&str, &str>,
    number: i32,
    side: Side,
) -> Result<String> {
    let mut out = String::new();
    let mut sections = Vec::new();
    let mut visible = true;
    let (open, close) = if let Some(tail) = input.strip_prefix("{{=<% %>=}}") {
        input = tail;
        ("<%", "%>")
    } else {
        ("{{", "}}")
    };
    let mut empty = HashMap::new();
    while let Some((literal, rest)) = input.split_once(open) {
        if visible {
            append(&mut out, literal)?;
        }
        let (token, tail) = rest
            .split_once(close)
            .context("Unclosed Anki template replacement")?;
        input = tail;
        let token = token.trim();
        if let Some(name) = token.strip_prefix('/') {
            let (opened, parent) = sections.pop().context("Unexpected Anki section end")?;
            ensure!(
                opened == name.trim(),
                "Mismatched Anki template section {name}"
            );
            visible = parent;
        } else if let Some(name) = token.strip_prefix(['#', '^']) {
            let name = name.trim();
            ensure!(
                sections.len() < 128,
                "Too many nested Anki template sections"
            );
            sections.push((name, visible));
            let value = fields.get(name).copied().unwrap_or("");
            if visible {
                visible = *empty.entry(name).or_insert_with(|| EMPTY.is_match(value))
                    == token.starts_with('^');
            }
        } else if visible && !token.starts_with('!') {
            let mut filters = token.rsplit(':');
            let name = filters.next().unwrap();
            let value = fields
                .get(name)
                .copied()
                .with_context(|| format!("Unknown Anki field {name}"))?;
            let mut value = std::borrow::Cow::Borrowed(value);
            for filter in filters {
                ensure!(value.len() <= MAX_FACE, "Anki filter input is too large");
                value = match filter {
                    "type" => format!("[[{}]]", token).into(),
                    "text" => plain_text(&value).into(),
                    "cloze" if token.starts_with("type:") => value,
                    "cloze" => cloze(&value, number, side)?.into(),
                    "nc" if token.starts_with("type:") => value,
                    _ => bail!("Unsupported Anki template filter {filter}"),
                };
            }
            append(&mut out, &value)?;
        }
    }
    ensure!(sections.is_empty(), "Unclosed Anki template section");
    append(&mut out, input)?;
    Ok(out)
}

static HTML: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)<!--.*?-->|<style\b[^>]*>.*?</style>|<script\b[^>]*>.*?</script>|<[^>]*>")
        .unwrap()
});
static ENTITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"&(#x[\da-fA-F]+|#\d+|[A-Za-z][A-Za-z0-9]+);").unwrap());
fn plain_text(html: &str) -> String {
    decode_entities(&HTML.replace_all(html, ""))
}

pub(super) fn decode_entities(text: &str) -> String {
    ENTITY
        .replace_all(text, |c: &regex::Captures<'_>| {
            let key = &c[1];
            let codes = if let Some(n) = key.strip_prefix("#x") {
                u32::from_str_radix(n, 16).ok().map(|n| (n, 0))
            } else if let Some(n) = key.strip_prefix('#') {
                n.parse().ok().map(|n| (n, 0))
            } else {
                markup5ever::data::NAMED_ENTITIES.get(&c[0][1..]).copied()
            };
            match codes {
                Some((160, 0)) => " ".into(),
                Some((a, b)) => [a, b]
                    .into_iter()
                    .filter(|n| *n != 0)
                    .filter_map(char::from_u32)
                    .collect(),
                None => c[0].to_owned(),
            }
        })
        .into_owned()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

static CLOZE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)\{\{c(\d+)::(.*?)\}\}").unwrap());
fn cloze_attribute(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            c if !c.is_ascii_alphanumeric() && (c as u32) <= 255 => format!("&#x{:X};", c as u32),
            c => c.to_string(),
        })
        .collect()
}

fn occlusion(shape: &str, ordinal: &str, active: bool, side: Side) -> Result<String> {
    let class = match (ordinal, active, side) {
        ("0", _, _) | (_, true, Side::Front) => "cloze",
        (_, true, Side::Back) => "cloze-highlight",
        _ => "cloze-inactive",
    };
    let mut html = format!(r#"<div class="{class}" data-ordinal="{ordinal}" "#);
    let mut parts = shape.split(':');
    if let Some(kind @ ("rect" | "ellipse" | "polygon" | "text")) = parts.next() {
        append(&mut html, &format!(r#"data-shape="{kind}" "#))?;
    }
    for pair in parts {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        let key = match key {
            "oi" => "occludeInactive",
            "fs" => "font-size",
            "left" | "top" | "width" | "height" | "rx" | "ry" | "angle" | "points" | "text"
            | "scale" | "fill" => key,
            _ => continue,
        };
        let value = if key == "text" {
            cloze_attribute(value)
        } else {
            escape(value)
        };
        append(&mut html, &format!(r#"data-{key}="{value}" "#))?;
    }
    append(&mut html, "></div>")?;
    Ok(html)
}

fn cloze(text: &str, number: i32, side: Side) -> Result<String> {
    let mut out = String::new();
    let mut end = 0;
    for c in CLOZE.captures_iter(text) {
        let m = c.get(0).unwrap();
        append(&mut out, &text[end..m.start()])?;
        ensure!(!c[2].contains("{{c"), "Nested Anki clozes are unsupported");
        let (answer, hint) = c[2].split_once("::").unwrap_or((&c[2], "..."));
        let active = c[1].parse::<i32>()? == number;
        let html = if let Some(shape) = answer.strip_prefix("image-occlusion:") {
            occlusion(shape, &c[1], active, side)?
        } else if active && side == Side::Front {
            let encoded = cloze_attribute(answer);
            format!(
                r#"<span class="cloze" data-cloze="{encoded}" data-ordinal="{}">[{hint}]</span>"#,
                &c[1]
            )
        } else {
            let class = if active { "cloze" } else { "cloze-inactive" };
            format!(
                r#"<span class="{class}" data-ordinal="{}">{answer}</span>"#,
                &c[1]
            )
        };
        append(&mut out, &html)?;
        end = m.end();
    }
    append(&mut out, &text[end..])?;
    Ok(out)
}

static TYPED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\[type:([^\]\n]+)\]\]").unwrap());
pub(super) fn reviewer(
    html: &str,
    fields: &HashMap<&str, &str>,
    number: i32,
    side: Side,
) -> Result<String> {
    let mut out = String::new();
    let mut end = 0;
    for c in TYPED.captures_iter(html) {
        let m = c.get(0).unwrap();
        append(&mut out, &html[end..m.start()])?;
        let filter = &c[1];
        let name = filter
            .strip_prefix("cloze:")
            .or_else(|| filter.strip_prefix("nc:"))
            .unwrap_or(filter);
        let value = fields.get(name).copied().unwrap_or("");
        ensure!(value.len() <= MAX_FACE, "Anki typed answer is too large");
        let value = if filter.starts_with("cloze:") {
            let mut answers = Vec::new();
            for c in CLOZE
                .captures_iter(value)
                .filter(|c| c[1].parse::<i32>() == Ok(number))
            {
                let v = c.get(2).unwrap().as_str().split("::").next().unwrap();
                answers.push(v);
            }
            if answers.windows(2).all(|pair| pair[0] == pair[1]) {
                answers.truncate(1);
            }
            answers.join(", ")
        } else {
            value.to_string()
        };
        if !value.is_empty() {
            match side {
                Side::Front => append(
                    &mut out,
                    r#"<input type="text" id="typeans" autocomplete="off">"#,
                )?,
                Side::Back => {
                    append(&mut out, r#"<div class="typeGood">"#)?;
                    append(&mut out, &escape(&plain_text(&value)))?;
                    append(&mut out, "</div>")?;
                }
            }
        }
        end = m.end();
    }
    append(&mut out, &html[end..])?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_sections_preserve_literal_field_text_and_whitespace() -> Result<()> {
        let fields = HashMap::from([("A", "{{B}}"), ("B", " <DIV><br></DIV> ")]);
        assert_eq!(
            expand(
                "{{#A}} <b>{{A}}</b>{{^B}}!{{/B}} {{/A}}",
                &fields,
                1,
                Side::Front
            )?,
            " <b>{{B}}</b>! "
        );
        assert_eq!(
            expand("{{=<% %>=}}<%A%> {{B}}", &fields, 1, Side::Front)?,
            "{{B}} {{B}}"
        );
        assert!(expand("{{#A}}{{/B}}", &fields, 1, Side::Front).is_err());
        assert!(expand("{{missing-filter:A}}", &fields, 1, Side::Front).is_err());
        Ok(())
    }

    #[test]
    fn typed_answer_widgets_use_plain_escaped_text_and_omit_empty_fields() -> Result<()> {
        let fields = HashMap::from([("Term", "<b>A &amp; &lt;x&gt;</b>"), ("Empty", "")]);
        let raw = " before [[type:Term]] / [[type:Empty]] after ";
        assert_eq!(
            reviewer(raw, &fields, 1, Side::Front)?,
            " before <input type=\"text\" id=\"typeans\" autocomplete=\"off\"> /  after "
        );
        assert_eq!(
            reviewer(raw, &fields, 1, Side::Back)?,
            " before <div class=\"typeGood\">A &amp; &lt;x&gt;</div> /  after "
        );
        Ok(())
    }

    #[test]
    fn expansion_limits_apply_to_repeated_fields_and_frontside() {
        let big = "x".repeat(MAX_FACE / 2 + 1);
        let fields = HashMap::from([("FrontSide", big.as_str())]);
        assert!(expand("{{FrontSide}}{{FrontSide}}", &fields, 1, Side::Back).is_err());
    }
}
