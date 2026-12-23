//! Render a stored Anki template without evaluating deck JavaScript. Keep the
//! intermediate type-answer marker until the reviewer chooses a side.
use super::{
    audio::{self, CardAudio},
    flashcards::Side,
};
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde::Deserialize;
use std::{borrow::Cow, collections::HashMap, sync::LazyLock};

mod cloze;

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
        source_id: i64,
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
        let card_id = source_id.to_string();
        let card_condition = format!("c{number}");
        fields.entry(&card_condition).or_insert("1");
        fields.entry("FrontSide").or_insert("");
        for (key, value) in [
            ("Tags", tags.as_str()),
            ("Type", &self.name),
            ("Deck", deck),
            ("Subdeck", deck.rsplit("::").next().unwrap_or(deck)),
            ("Card", &template.name),
            ("CardID", &card_id),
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
    LazyLock::new(|| Regex::new(r"(?i)^(?:\s|</?(?:br|div)\s*/?>)*$").expect("valid pattern"));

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
            let (filters, name) = token.rsplit_once(':').unwrap_or(("", token));
            let value = fields
                .get(name)
                .copied()
                .with_context(|| format!("Unknown Anki field {name}"))?;
            let value = apply_filters(value, filters, name, number, side)?;
            append(&mut out, &value)?;
        }
    }
    ensure!(sections.is_empty(), "Unclosed Anki template section");
    append(&mut out, input)?;
    Ok(out)
}

fn apply_filters<'a>(
    text: &'a str,
    filters: &str,
    name: &str,
    number: i32,
    side: Side,
) -> Result<Cow<'a, str>> {
    ensure!(text.len() <= MAX_FACE, "Anki filter input is too large");
    let typed = match filters {
        "type:cloze" | "type-cloze" => Some("cloze:"),
        "type:nc" | "type-nc" => Some("nc:"),
        _ if filters.split(':').any(|filter| filter == "type") => Some(""),
        _ => None,
    };
    if let Some(prefix) = typed {
        return Ok(format!("[[type:{prefix}{name}]]").into());
    }
    let mut value = Cow::Borrowed(text);
    for filter in filters.rsplit(':') {
        ensure!(value.len() <= MAX_FACE, "Anki filter input is too large");
        value = match filter {
            "" => value,
            "text" => plain_text(&value).into(),
            "cloze" => cloze::render(&value, number, side)?.into(),
            "hint" if value.trim().is_empty() => value,
            "hint" => hint(&value, name).into(),
            "furigana" | "kana" | "kanji" => japanese_reading(&value, filter).into(),
            _ if filter.starts_with("tts ") => bail!("Anki text-to-speech is unsupported"),
            // From the first add-on filter onward Anki defers to Python hooks,
            // which preserve the intermediate HTML when no add-on handles them.
            _ => break,
        };
    }
    Ok(value)
}

static READING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r" ?([^> ]+?)\[(.+?)\]").expect("valid pattern"));

fn japanese_reading(text: &str, filter: &str) -> String {
    let text = text.replace("&nbsp;", " ");
    READING
        .replace_all(&text, |caps: &regex::Captures<'_>| {
            let word = &caps[1];
            let reading = &caps[2];
            if reading.starts_with("sound:") {
                return caps[0].to_owned();
            }
            match filter {
                "kana" => reading.to_owned(),
                "kanji" => word.to_owned(),
                _ => format!("<ruby><rb>{word}</rb><rt>{reading}</rt></ruby>"),
            }
        })
        .into_owned()
}

fn hint(text: &str, name: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(text.as_bytes());
    hasher.update(name.as_bytes());
    let hex = hasher.finalize().to_hex();
    let id = &hex.as_str()[..16];
    format!(
        r##"
<a class=hint href="#"
onclick="this.style.display='none';
document.getElementById('hint{id}').style.display='block';
return false;" draggable=false>
{name}</a>
<div id="hint{id}" class=hint style="display: none">{text}</div>
"##
    )
}

static HTML: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)<!--.*?-->|<style\b[^>]*>.*?</style>|<script\b[^>]*>.*?</script>|<[^>]*>")
        .expect("valid pattern")
});
static ENTITY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"&(#x[\da-fA-F]+|#\d+|[A-Za-z][A-Za-z0-9]+);").expect("valid pattern")
});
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

static TYPED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[type:([^\]\n]+)\]\]").expect("valid pattern"));
pub(super) fn reviewer(
    html: &str,
    fields: &HashMap<&str, &str>,
    number: i32,
    side: Side,
) -> Result<String> {
    let mut out = String::new();
    let mut end = 0;
    for c in TYPED.captures_iter(html) {
        let m = c.get_match();
        append(&mut out, &html[end..m.start()])?;
        let filter = &c[1];
        let name = filter
            .strip_prefix("cloze:")
            .or_else(|| filter.strip_prefix("nc:"))
            .unwrap_or(filter);
        let value = fields.get(name).copied().unwrap_or("");
        ensure!(value.len() <= MAX_FACE, "Anki typed answer is too large");
        let value = if filter.starts_with("cloze:") {
            cloze::typed_answer(value, number)?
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
        Ok(())
    }

    #[test]
    fn japanese_reading_filters_preserve_sound_markers() -> Result<()> {
        let term = "prefix&nbsp;日本[にほん] 語[ご] [sound:a.mp3] <i>試[し]</i>";
        let fields = HashMap::from([("Term", term)]);
        for (template, expected) in [
            (
                "{{furigana:Term}}",
                "prefix<ruby><rb>日本</rb><rt>にほん</rt></ruby><ruby><rb>語</rb><rt>ご</rt></ruby> [sound:a.mp3] <i><ruby><rb>試</rb><rt>し</rt></ruby></i>",
            ),
            ("{{kana:Term}}", "prefixにほんご [sound:a.mp3] <i>し</i>"),
            ("{{kanji:Term}}", "prefix日本語 [sound:a.mp3] <i>試</i>"),
        ] {
            assert_eq!(expand(template, &fields, 1, Side::Front)?, expected);
        }
        Ok(())
    }

    #[test]
    fn unknown_filters_preserve_the_last_builtin_output() -> Result<()> {
        let fields = HashMap::from([("Back", "<b>foo</b>")]);
        assert_eq!(
            expand(
                "{{addon:Back}}|{{text:addon:Back}}|{{addon:text:Back}}",
                &fields,
                1,
                Side::Front,
            )?,
            "<b>foo</b>|<b>foo</b>|foo"
        );
        assert!(expand("{{addon:Unknown}}", &fields, 1, Side::Front).is_err());
        Ok(())
    }

    #[test]
    fn hint_filters_use_anki_html_and_leave_blank_fields_empty() -> Result<()> {
        let fields = HashMap::from([("Back", "<b>foo</b>"), ("Empty", " ")]);
        let expected = r##"
<a class=hint href="#"
onclick="this.style.display='none';
document.getElementById('hint2e771c84e8b44ad0').style.display='block';
return false;" draggable=false>
Back</a>
<div id="hint2e771c84e8b44ad0" class=hint style="display: none"><b>foo</b></div>
"##;
        for side in [Side::Front, Side::Back] {
            assert_eq!(expand("{{hint:Back}}", &fields, 1, side)?, expected);
            assert_eq!(expand("{{hint:Empty}}", &fields, 1, side)?, " ");
        }
        Ok(())
    }

    #[test]
    fn stored_anki_card_id_is_visible_on_both_faces() -> Result<()> {
        let model: Model = serde_json::from_value(serde_json::json!({
            "name": "Basic", "type": 0, "css": "",
            "flds": [{"name": "Front", "ord": 0}],
            "tmpls": [{
                "name": "Card", "ord": 0,
                "qfmt": "{{Front}} {{#CardID}}{{CardID}}{{/CardID}}",
                "afmt": "{{CardID}} {{FrontSide}}",
            }],
        }))?;
        let faces = model.render("Front", "", "Deck", 1, 0, 1700000000007)?;
        assert_eq!(faces.front, "Front 1700000000007");
        assert_eq!(faces.back, "1700000000007 Front 1700000000007");
        Ok(())
    }

    #[test]
    fn nested_clozes_match_anki_on_each_side() -> Result<()> {
        let text = "Say {{c1::outer {{c2::inner & <i>x</i>::inner hint}} tail::outer hint}}!";
        let fields = HashMap::from([("Text", text)]);
        for (number, side, expected) in [
            (
                1,
                Side::Front,
                concat!(
                    r#"Say <span class="cloze" data-cloze="outer&#x20;&lt;span&#x20;class&#x3D;&quot;cloze&#x2D;inactive&quot;&#x20;data&#x2D;ordinal&#x3D;&quot;2&quot;&gt;"#,
                    r#"inner&#x20;&amp;&#x20;&lt;i&gt;x&lt;&#x2F;i&gt;&lt;&#x2F;span&gt;&#x20;tail" data-ordinal="1">[outer hint]</span>!"#,
                ),
            ),
            (
                1,
                Side::Back,
                r#"Say <span class="cloze" data-ordinal="1">outer <span class="cloze-inactive" data-ordinal="2">inner & <i>x</i></span> tail</span>!"#,
            ),
            (
                2,
                Side::Front,
                r#"Say <span class="cloze-inactive" data-ordinal="1">outer <span class="cloze" data-cloze="inner&#x20;&amp;&#x20;&lt;i&gt;x&lt;&#x2F;i&gt;" data-ordinal="2">[inner hint]</span> tail</span>!"#,
            ),
            (
                2,
                Side::Back,
                r#"Say <span class="cloze-inactive" data-ordinal="1">outer <span class="cloze" data-ordinal="2">inner & <i>x</i></span> tail</span>!"#,
            ),
            (3, Side::Front, ""),
        ] {
            assert_eq!(expand("{{cloze:Text}}", &fields, number, side)?, expected);
        }
        assert_eq!(
            reviewer("[[type:cloze:Text]]", &fields, 1, Side::Back)?,
            r#"<div class="typeGood">outer inner &amp; x tail</div>"#
        );
        assert_eq!(
            reviewer("[[type:cloze:Text]]", &fields, 2, Side::Back)?,
            r#"<div class="typeGood">inner &amp; x</div>"#
        );
        Ok(())
    }

    #[test]
    fn image_occlusion_classes_match_anki_on_each_side() -> Result<()> {
        let fields = HashMap::from([(
            "Occlusion",
            concat!(
                "{{c1::image-occlusion:rect:left=.1:top=.1:width=.4:height=.4}} ",
                "{{c0::image-occlusion:ellipse:left=.1:top=.2:rx=.1:ry=.1:oi=1}} ",
                "{{c2::image-occlusion:text:text=À & <hello>:fs=12}}",
            ),
        )]);
        for (side, class) in [(Side::Front, "cloze"), (Side::Back, "cloze-highlight")] {
            assert_eq!(
                expand("{{cloze:Occlusion}}", &fields, 1, side)?,
                format!(
                    concat!(
                        r#"<div class="{}" data-ordinal="1" data-shape="rect" data-left=".1" data-top=".1" data-width=".4" data-height=".4" ></div> "#,
                        r#"<div class="cloze" data-ordinal="0" data-shape="ellipse" data-left=".1" data-top=".2" data-rx=".1" data-ry=".1" data-occludeInactive="1" ></div> "#,
                        r#"<div class="cloze-inactive" data-ordinal="2" data-shape="text" data-text="&#xC0;&#x20;&amp;&#x20;&lt;hello&gt;" data-font-size="12" ></div>"#,
                    ),
                    class,
                )
            );
        }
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
