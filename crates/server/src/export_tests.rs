use super::*;

#[test]
fn only_ai_and_combined_passages_are_read_as_screenplay_text() {
    let read = |kind, text, generated| {
        read_block(&kind, text, generated)
            .into_iter()
            .map(|element| element.kind)
            .collect::<Vec<_>>()
    };
    use ScriptBlockKind::*;
    // A writer who chose action gets action, whatever it looks like.
    assert_eq!(read(Action, "MARA\nwaves.", false), [Action]);
    assert_eq!(read(Action, "MARA\nWait.", true), [Character, Dialogue]);
    assert_eq!(
        read(Action, "EXT. BEACH - DAY\n\nAda runs.", false),
        [SceneHeading, Action]
    );
    assert_eq!(read(Dialogue, "One.\n\nTwo.", false), [Dialogue]);
    assert_eq!(read(Action, "  \n", false), []);
}

#[test]
fn a_pdf_has_a_title_page_and_embedded_fonts() {
    let page = layout(&[Element {
        kind: ScriptBlockKind::Action,
        text: "Ada runs.".into(),
    }]);
    let bytes = pdf("Low Tide", &page.pages).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    let text = String::from_utf8_lossy(&bytes);
    assert_eq!(text.matches("/Type/Page/").count(), 2);
    assert!(text.contains("FontFile2"));
}
