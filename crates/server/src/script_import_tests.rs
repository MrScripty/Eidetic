use super::*;

fn request(file_name: &str, text: &str) -> ImportScriptRequest {
    ImportScriptRequest {
        file_name: file_name.into(),
        text: text.into(),
    }
}

#[test]
fn a_script_becomes_one_clip_for_each_heading() {
    let script = read(&request(
        "low tide.fountain",
        "Fog.\n\nEXT. PIER - DAWN\n\nMARA\nNow?\n\nINT. SHED - DAY\n\nEmpty.",
    ))
    .unwrap();
    let scenes = scenes(&script.elements);
    let found: Vec<_> = scenes
        .iter()
        .map(|scene| (scene.name.as_str(), scene.elements.len()))
        .collect();
    assert_eq!(
        found,
        [
            ("Opening", 1),
            ("EXT. PIER - DAWN", 3),
            ("INT. SHED - DAY", 2)
        ]
    );
    assert_eq!(scenes[0].range.start_ms, 0);
    assert!(
        scenes
            .windows(2)
            .all(|pair| pair[0].range.end_ms == pair[1].range.start_ms)
    );
    assert_eq!(project_name(&script, "low tide.fountain"), "low tide");
}

#[test]
fn unusable_files_are_explained() {
    let message =
        |file: &str, text: &str| read(&request(file, text)).unwrap_err().message().to_owned();
    assert!(message("draft.docx", "x").contains("Fountain"));
    assert!(message("draft.fdx", "x").contains("FDX"));
    assert!(message("draft.txt", " \n").contains("No screenplay"));
}

#[test]
fn imported_text_is_stored_exactly_as_the_writers_own() {
    let mut conn = Connection::open_in_memory().unwrap();
    let script = read(&request("a.txt", "INT. SHED\n\nMARA\n雨。")).unwrap();
    let node = NodeId(uuid::Uuid::new_v4());
    let scenes: Vec<_> = [node].into_iter().zip(scenes(&script.elements)).collect();
    store(&mut conn, "Low Tide", &scenes).unwrap();
    let id = ScriptDocumentId::new("script.document.main").unwrap();
    let document = script_store::load_document_projection(&conn, &id)
        .unwrap()
        .unwrap();
    let blocks = &document.segments[0].blocks;
    assert_eq!(
        blocks
            .iter()
            .map(|block| block.block.text.as_str())
            .collect::<Vec<_>>(),
        ["INT. SHED", "MARA", "雨。"]
    );
    assert!(
        blocks
            .iter()
            .all(|block| block.spans[0].provenance == ScriptSpanProvenance::Imported)
    );
}
