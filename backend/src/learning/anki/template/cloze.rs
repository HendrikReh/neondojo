//! Parse and render Anki clozes, including image occlusion and typed answers.
use super::{Side, append, escape};
use anyhow::Result;
use regex::Regex;
use std::{borrow::Cow, sync::LazyLock};

const MAX_NESTING: usize = 10;
const IMAGE_OCCLUSION: &str = "image-occlusion:";

static MARKER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{c([0-9]+)::|\}\}").expect("valid pattern"));

enum Part<'a> {
    Text(&'a str),
    Deletion(Deletion<'a>),
}

struct Deletion<'a> {
    ordinal: u16,
    body: Vec<Part<'a>>,
    hint: Option<&'a str>,
}

impl Deletion<'_> {
    fn is_active(&self, number: i32) -> bool {
        i32::from(self.ordinal) == number
    }

    fn image_shape(&self) -> Option<&str> {
        if let Some(Part::Text(text)) = self.body.first() {
            text.strip_prefix(IMAGE_OCCLUSION)
        } else {
            None
        }
    }
}

fn add_text<'a>(mut text: &'a str, stack: &mut [Deletion<'a>], parts: &mut Vec<Part<'a>>) {
    if text.is_empty() {
        return;
    }
    let target = if let Some(cloze) = stack.last_mut() {
        // Image occlusion stores colon-delimited shape attributes in the body.
        if !text.starts_with(IMAGE_OCCLUSION)
            && let Some((body, hint)) = text.split_once("::")
        {
            text = body;
            cloze.hint = Some(hint);
        }
        &mut cloze.body
    } else {
        parts
    };
    target.push(Part::Text(text));
}

fn parse(text: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut stack: Vec<Deletion<'_>> = Vec::new();
    let mut end = 0;
    for marker in MARKER.captures_iter(text) {
        let span = marker.get_match();
        let ordinal = if let Some(digits) = marker.get(1) {
            let Ok(ordinal) = digits.as_str().parse::<u16>() else {
                continue;
            };
            Some(ordinal)
        } else {
            None
        };
        add_text(&text[end..span.start()], &mut stack, &mut parts);
        end = span.end();
        if let Some(ordinal) = ordinal {
            // Anki ignores open markers past this depth and emits any
            // unmatched closing markers as literal text.
            if stack.len() < MAX_NESTING {
                stack.push(Deletion {
                    ordinal,
                    body: Vec::new(),
                    hint: None,
                });
            }
        } else if let Some(cloze) = stack.pop() {
            let target = stack
                .last_mut()
                .map_or(&mut parts, |parent| &mut parent.body);
            target.push(Part::Deletion(cloze));
        } else {
            parts.push(Part::Text(span.as_str()));
        }
    }
    add_text(&text[end..], &mut stack, &mut parts);
    // Anki discards unfinished deletions.
    parts
}

fn contains_active(parts: &[Part<'_>], number: i32) -> bool {
    parts.iter().any(|part| match part {
        Part::Text(_) => false,
        Part::Deletion(cloze) => {
            cloze.is_active(number)
                || (cloze.image_shape().is_none() && contains_active(&cloze.body, number))
        }
    })
}

pub(super) fn render(text: &str, number: i32, side: Side) -> Result<String> {
    let parts = parse(text);
    let mut output = String::new();
    if contains_active(&parts, number) {
        render_parts(&mut output, &parts, number, side)?;
    }
    Ok(output)
}

fn render_parts(out: &mut String, parts: &[Part<'_>], number: i32, side: Side) -> Result<()> {
    for part in parts {
        let cloze = match part {
            Part::Text(text) => {
                append(out, text)?;
                continue;
            }
            Part::Deletion(cloze) => cloze,
        };
        let ordinal = cloze.ordinal;
        let active = cloze.is_active(number);
        if let Some(shape) = cloze.image_shape() {
            append(out, &occlusion(shape, ordinal, active, side)?)?;
        } else if active && side == Side::Front {
            let mut answer = String::new();
            render_parts(&mut answer, &cloze.body, number, side)?;
            append(out, r#"<span class="cloze" data-cloze=""#)?;
            append_cloze_attribute(out, &answer)?;
            append(out, &format!(r#"" data-ordinal="{ordinal}">["#))?;
            append(out, cloze.hint.unwrap_or("..."))?;
            append(out, "]</span>")?;
        } else {
            let class = if active { "cloze" } else { "cloze-inactive" };
            append(
                out,
                &format!(r#"<span class="{class}" data-ordinal="{ordinal}">"#),
            )?;
            render_parts(out, &cloze.body, number, side)?;
            append(out, "</span>")?;
        }
    }
    Ok(())
}

pub(super) fn typed_answer(text: &str, number: i32) -> Result<String> {
    let mut answers = Vec::new();
    collect_typed_answers(&parse(text), number, &mut answers)?;
    if answers.windows(2).all(|pair| pair[0] == pair[1]) {
        return Ok(answers.pop().unwrap_or_default());
    }
    let mut output = String::new();
    for (index, answer) in answers.iter().enumerate() {
        if index != 0 {
            append(&mut output, ", ")?;
        }
        append(&mut output, answer)?;
    }
    Ok(output)
}

fn collect_typed_answers(parts: &[Part<'_>], number: i32, answers: &mut Vec<String>) -> Result<()> {
    for part in parts {
        let Part::Deletion(cloze) = part else {
            continue;
        };
        if cloze.is_active(number) {
            let mut answer = String::new();
            append_body_text(&cloze.body, &mut answer)?;
            answers.push(answer);
        }
        collect_typed_answers(&cloze.body, number, answers)?;
    }
    Ok(())
}

fn append_body_text(parts: &[Part<'_>], output: &mut String) -> Result<()> {
    for part in parts {
        match part {
            Part::Text(text) => append(output, text)?,
            Part::Deletion(cloze) => append_body_text(&cloze.body, output)?,
        }
    }
    Ok(())
}

fn append_cloze_attribute(out: &mut String, text: &str) -> Result<()> {
    let mut start = 0;
    for (index, ch) in text.char_indices() {
        let encoded = match ch {
            '&' => Cow::Borrowed("&amp;"),
            '<' => Cow::Borrowed("&lt;"),
            '>' => Cow::Borrowed("&gt;"),
            '"' => Cow::Borrowed("&quot;"),
            c if !c.is_ascii_alphanumeric() && (c as u32) <= 255 => {
                Cow::Owned(format!("&#x{:X};", c as u32))
            }
            _ => continue,
        };
        append(out, &text[start..index])?;
        append(out, &encoded)?;
        start = index + ch.len_utf8();
    }
    append(out, &text[start..])
}

fn occlusion(shape: &str, ordinal: u16, active: bool, side: Side) -> Result<String> {
    let class = match (ordinal, active, side) {
        (0, _, _) | (_, true, Side::Front) => "cloze",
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
        append(&mut html, &format!(r#"data-{key}=""#))?;
        if key == "text" {
            append_cloze_attribute(&mut html, value)?;
        } else {
            append(&mut html, &escape(value))?;
        }
        append(&mut html, "\" ")?;
    }
    append(&mut html, "></div>")?;
    Ok(html)
}
