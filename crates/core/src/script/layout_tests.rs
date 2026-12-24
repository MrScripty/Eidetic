use super::*;

fn element(kind: Kind, text: &str) -> Element {
    Element {
        kind,
        text: text.into(),
    }
}

fn action(lines: usize) -> Element {
    element(Kind::Action, &vec!["Rain."; lines].join("\n"))
}

fn rows(page: &Page) -> Vec<(usize, usize, &str)> {
    page.lines
        .iter()
        .map(|line| (line.row, line.column, line.text.as_str()))
        .collect()
}

#[test]
fn elements_use_standard_columns_and_spacing() {
    let page = layout(&[
        element(Kind::SceneHeading, "int. cafe - night"),
        element(Kind::Action, "Mara waits."),
        element(Kind::Character, "Mara"),
        element(Kind::Parenthetical, "(quietly)"),
        element(Kind::Dialogue, "Six years."),
        element(Kind::Transition, "cut to:"),
    ]);
    assert_eq!(page.page_count, 1);
    assert_eq!(
        rows(&page.pages[0]),
        [
            (6, 15, "INT. CAFE - NIGHT"),
            (8, 15, "Mara waits."),
            (10, 37, "MARA"),
            (11, 31, "(quietly)"),
            (12, 25, "Six years."),
            (14, 68, "CUT TO:"),
        ]
    );
}

#[test]
fn dialogue_wraps_at_thirty_five_characters_with_utf16_offsets() {
    let text = "🌊 The tide has gone out further than anyone here remembers.";
    let wrapped = wrap(&[element(Kind::Dialogue, text)], 0);
    assert!(wrapped.iter().all(|line| line.text.chars().count() <= 35));
    let units: Vec<u16> = text.encode_utf16().collect();
    let second = String::from_utf16(&units[wrapped[1].offset..]).unwrap();
    assert!(second.starts_with(&wrapped[1].text));
}

#[test]
fn a_heading_is_never_the_last_thing_on_a_page() {
    let result = layout(&[
        action(50),
        element(Kind::SceneHeading, "EXT. PIER - DAWN"),
        element(Kind::Action, "Fog."),
    ]);
    assert_eq!(result.page_count, 2);
    assert_eq!(
        result.breaks,
        [PageBreak {
            page: 2,
            element: 1,
            offset: 0,
            speaker: None
        }]
    );
    assert_eq!(result.pages[1].lines[0].text, "2.");
    assert_eq!(result.pages[1].lines[1].row, TOP);
}

#[test]
fn a_speech_over_a_page_break_names_its_speaker_again() {
    let speech = ["Listen."; 10].join("\n");
    let result = layout(&[
        action(46),
        element(Kind::Character, "IVO (V.O.)"),
        element(Kind::Dialogue, &speech),
    ]);
    assert_eq!(result.page_count, 2);
    assert_eq!(result.pages[0].lines.last().unwrap().text, "(MORE)");
    assert_eq!(result.pages[0].lines.last().unwrap().row, TOP + ROWS - 1);
    assert_eq!(result.pages[1].lines[1].text, "IVO (V.O.) (CONT'D)");
    assert_eq!(
        result.breaks[0].speaker.as_deref(),
        Some("IVO (V.O.) (CONT'D)")
    );
    let words = |page: &Page| {
        page.lines
            .iter()
            .filter(|line| line.text == "Listen.")
            .count()
    };
    assert_eq!(words(&result.pages[0]) + words(&result.pages[1]), 10);
}

#[test]
fn a_cue_stays_with_its_words_and_no_line_is_left_alone() {
    let result = layout(&[
        action(51),
        element(Kind::Character, "IVO"),
        element(Kind::Dialogue, "One.\nTwo."),
    ]);
    assert_eq!(result.breaks[0].element, 1);
    let result = layout(&[action(51), action(3)]);
    assert_eq!((result.breaks[0].element, result.breaks[0].offset), (1, 0));
}

#[test]
fn a_speaker_who_resumes_after_action_is_continued() {
    let cue = |name: &str| element(Kind::Character, name);
    let line = || element(Kind::Dialogue, "Yes.");
    let result = layout(&[
        cue("MARA"),
        line(),
        element(Kind::Action, "She turns."),
        cue("Mara (O.S.)"),
        line(),
        cue("IVO"),
        line(),
        element(Kind::SceneHeading, "INT. SHED - DAY"),
        cue("IVO"),
        line(),
    ]);
    assert_eq!(result.continued, [3]);
    assert!(
        result.pages[0]
            .lines
            .iter()
            .any(|line| line.text == "MARA (O.S.) (CONT'D)")
    );
}

#[test]
fn notes_do_not_print_and_an_empty_script_has_no_pages() {
    assert_eq!(layout(&[element(Kind::Note, "Fix this.")]).page_count, 0);
    assert_eq!(layout(&[]).page_count, 0);
}

#[test]
fn a_speech_longer_than_a_page_still_ends() {
    let speech = vec!["Listen."; 200].join("\n");
    let result = layout(&[
        element(Kind::Character, "IVO"),
        element(Kind::Dialogue, &speech),
    ]);
    let printed = result
        .pages
        .iter()
        .flat_map(|page| &page.lines)
        .filter(|line| line.text == "Listen.")
        .count();
    assert_eq!(printed, 200);
    assert!(
        result
            .pages
            .iter()
            .flat_map(|page| &page.lines)
            .all(|line| line.row < TOP + ROWS)
    );
}

#[test]
fn scenes_are_measured_in_eighths() {
    let result = layout(&[
        element(Kind::SceneHeading, "INT. A - DAY"),
        action(26),
        element(Kind::SceneHeading, "INT. B - DAY"),
        action(2),
    ]);
    assert_eq!(result.scenes[0].eighths, 5);
    assert_eq!((result.scenes[1].page, result.scenes[1].eighths), (1, 1));
}
