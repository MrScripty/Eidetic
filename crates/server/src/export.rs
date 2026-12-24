//! Turns the saved screenplay into files other people can open.
use std::io::BufWriter;

use eidetic_core::contracts::ScriptSpanProvenance;
use eidetic_core::contracts::{ScriptBlockKind, ScriptBlockProjection, ScriptDocumentProjection};
use eidetic_core::script::layout::{Page, layout};
use eidetic_core::script::{Element, fdx, fountain};
use printpdf::{IndirectFontRef, Mm, PdfDocument, PdfLayerReference};
use serde::Deserialize;

const REGULAR: &[u8] = include_bytes!("../assets/fonts/CourierPrime-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../assets/fonts/CourierPrime-Bold.ttf");

const INCH: f64 = 25.4;
const LETTER: (f64, f64) = (8.5 * INCH, 11.0 * INCH);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Pdf,
    Fdx,
    Fountain,
}

impl ExportFormat {
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Fdx => "fdx",
            Self::Fountain => "fountain",
        }
    }
}

pub(crate) fn render(
    format: ExportFormat,
    title: &str,
    projection: &ScriptDocumentProjection,
) -> Result<Vec<u8>, String> {
    let elements = script_elements(projection);
    if elements.is_empty() {
        return Err("There is nothing to export yet. Write a scene first.".into());
    }
    match format {
        ExportFormat::Pdf => pdf(title, &layout(&elements).pages),
        ExportFormat::Fdx => Ok(fdx::write(title, &elements).into_bytes()),
        ExportFormat::Fountain => Ok(fountain::write(title, &elements).into_bytes()),
    }
}

pub(crate) fn script_elements(projection: &ScriptDocumentProjection) -> Vec<Element> {
    projection
        .segments
        .iter()
        .flat_map(|segment| &segment.blocks)
        .flat_map(block_elements)
        .collect()
}

fn block_elements(block: &ScriptBlockProjection) -> Vec<Element> {
    let generated = block
        .spans
        .iter()
        .any(|span| span.provenance == ScriptSpanProvenance::AiGenerated);
    read_block(&block.block.block_kind, &block.block.text, generated)
}

/// An AI passage is stored as one action block holding a whole scene of plain
/// screenplay text. Everything else already is a single element.
pub fn read_block(kind: &ScriptBlockKind, text: &str, generated: bool) -> Vec<Element> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let first = text.trim_start().lines().next().unwrap_or_default();
    let passage = *kind == ScriptBlockKind::Action
        && (generated
            || text.trim().contains("\n\n")
            || (text.trim().contains('\n') && fountain::is_heading(first)));
    if passage {
        return fountain::read_passage(text);
    }
    vec![Element {
        kind: kind.clone(),
        text: text.trim_matches('\n').to_owned(),
    }]
}

fn pdf(title: &str, pages: &[Page]) -> Result<Vec<u8>, String> {
    let (document, page, layer) = PdfDocument::new(title, Mm(LETTER.0), Mm(LETTER.1), "Script");
    let font = |bytes: &[u8]| {
        document
            .add_external_font(bytes)
            .map_err(|error| error.to_string())
    };
    let fonts = (font(REGULAR)?, font(BOLD)?);

    let title = title.to_uppercase();
    let column = 42usize.saturating_sub(title.chars().count() / 2);
    let layer = document.get_page(page).get_layer(layer);
    write_line(&layer, &fonts.1, 24, column, &title);

    for content in pages {
        let (page, layer) = document.add_page(Mm(LETTER.0), Mm(LETTER.1), "Script");
        let layer = document.get_page(page).get_layer(layer);
        for line in &content.lines {
            let font = if line.bold { &fonts.1 } else { &fonts.0 };
            write_line(&layer, font, line.row, line.column, &line.text);
        }
    }
    let mut bytes = Vec::new();
    document
        .save(&mut BufWriter::new(&mut bytes))
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

/// Rows are a sixth of an inch and columns a tenth, measured from the top left.
fn write_line(
    layer: &PdfLayerReference,
    font: &IndirectFontRef,
    row: usize,
    column: usize,
    text: &str,
) {
    let baseline = (row as f64 + 0.75) / 6.0 * INCH;
    layer.use_text(
        text,
        12.0,
        Mm(column as f64 / 10.0 * INCH),
        Mm(LETTER.1 - baseline),
        font,
    );
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
