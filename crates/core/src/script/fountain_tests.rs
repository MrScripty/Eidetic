use super::*;

fn element(kind: Kind, text: &str) -> Element {
    Element::new(kind, text)
}

#[test]
fn reads_the_common_elements() {
    let script = read(
        "Title: _**Low Tide**_\nAuthor: A Writer\n\nEXT. PIER - DUSK #1A#\n\nFog.\nA lamp turns.\n\nMARA (O.S.)\n(quietly)\nIt was *his* boat.\n  \nHis.\n\nCUT TO:\n\n.THE LAMP ROOM\n\n@McAvoy\nYes.\n\n[[check the tide]]\n\n> FADE OUT.\n",
    );
    assert_eq!(script.title.as_deref(), Some("Low Tide"));
    assert_eq!(
        script.elements,
        [
            element(Kind::SceneHeading, "EXT. PIER - DUSK"),
            element(Kind::Action, "Fog.\nA lamp turns."),
            element(Kind::Character, "MARA (O.S.)"),
            element(Kind::Parenthetical, "(quietly)"),
            element(Kind::Dialogue, "It was his boat.\n\nHis."),
            element(Kind::Transition, "CUT TO:"),
            element(Kind::SceneHeading, "THE LAMP ROOM"),
            element(Kind::Character, "McAvoy"),
            element(Kind::Dialogue, "Yes."),
            element(Kind::Note, "check the tide"),
            element(Kind::Transition, "FADE OUT."),
        ]
    );
    assert_eq!(script.notices.len(), 3);
}

#[test]
fn everything_written_reads_back_the_same() {
    let elements = vec![
        element(Kind::SceneHeading, "INT. CAFE - NIGHT"),
        element(
            Kind::Action,
            "EXIT SIGN\nA 5 * 3 grid of snake_case labels.",
        ),
        element(Kind::Action, "!Bang.\n    indented"),
        element(Kind::Action, "INT. is not a heading here"),
        element(Kind::Character, "MARA"),
        element(Kind::Parenthetical, "(beat)"),
        element(Kind::Dialogue, "C:\\tide.\n\nAnd *that*."),
        element(Kind::Character, "Voice on the radio."),
        element(Kind::Dialogue, "雨。"),
        element(Kind::Note, "Is this true?"),
        element(Kind::Transition, "SMASH CUT:"),
        element(Kind::SceneHeading, "THE SEA"),
        element(Kind::Action, "Nothing."),
    ];
    let script = read(&write("Low Tide", &elements));
    assert_eq!(script.title.as_deref(), Some("Low Tide"));
    assert_eq!(script.elements, elements);
    assert_eq!(script.notices, Vec::<String>::new());
}

#[test]
fn a_generated_passage_keeps_every_word_and_mark() {
    let passage = "INT. LAMP ROOM - NIGHT\n\nIvo admits he *kept* the log.\n\nSLAM!\n\nMARA\nWhy?\n(beat)\nTell me.\n\nThe lamp_turns.";
    let elements = read_passage(passage);
    let words = |text: &str| {
        text.split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        elements
            .iter()
            .flat_map(|element| words(&element.text))
            .collect::<Vec<_>>(),
        words(passage)
    );
    let kinds: Vec<_> = elements.into_iter().map(|element| element.kind).collect();
    assert_eq!(
        kinds,
        [
            Kind::SceneHeading,
            Kind::Action,
            Kind::Action,
            Kind::Character,
            Kind::Dialogue,
            Kind::Parenthetical,
            Kind::Dialogue,
            Kind::Action,
        ]
    );
}

#[test]
fn ordinary_words_are_not_headings() {
    assert!(is_heading("int. shed - day"));
    assert!(is_heading("I/E. CAR - DAY"));
    assert!(!is_heading("Interior light fades."));
    assert!(!is_heading("Extra chairs."));
}
