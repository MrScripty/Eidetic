//! Final Draft's FDX format: XML paragraphs with an element type.
use roxmltree::{Document, Node};

use super::{Element, Imported};
use crate::contracts::ScriptBlockKind as Kind;

pub fn read(xml: &str) -> Result<Imported, String> {
    let xml = xml.trim_start_matches('\u{feff}');
    let document = Document::parse(xml).map_err(|_| "This is not a readable FDX file.")?;
    let root = document.root_element();
    if !root.has_tag_name("FinalDraft") {
        return Err("This file is not a Final Draft script.".into());
    }
    let mut result = Imported::default();
    let content = child(root, "Content").ok_or("This Final Draft file has no script.")?;
    for paragraph in content
        .descendants()
        .filter(|node| node.has_tag_name("Paragraph"))
    {
        if paragraph
            .children()
            .any(|node| node.has_tag_name("DualDialogue"))
        {
            result.notice("Side-by-side dialogue was kept as one speech after the other.");
            continue;
        }
        let text = paragraph_text(paragraph, &mut result);
        if text.trim().is_empty() {
            continue;
        }
        let kind = match paragraph.attribute("Type").unwrap_or("Action") {
            "Scene Heading" => Kind::SceneHeading,
            "Action" => Kind::Action,
            "Character" => Kind::Character,
            "Parenthetical" => Kind::Parenthetical,
            "Dialogue" => Kind::Dialogue,
            "Transition" => Kind::Transition,
            "Shot" => Kind::Shot,
            other => {
                result.notice(&format!("\"{other}\" paragraphs were kept as action."));
                Kind::Action
            }
        };
        if paragraph.attribute("Number").is_some() {
            result.notice("Scene numbers were left out.");
        }
        result.elements.push(Element::new(kind, text));
    }
    result.title = child(root, "TitlePage")
        .and_then(|page| child(page, "Content"))
        .and_then(|content| {
            content
                .children()
                .filter(|node| node.has_tag_name("Paragraph"))
                .map(|node| paragraph_text(node, &mut Imported::default()))
                .map(|text| text.trim().to_owned())
                .find(|text| !text.is_empty())
        });
    Ok(result)
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|node| node.has_tag_name(name))
}

fn paragraph_text(paragraph: Node<'_, '_>, result: &mut Imported) -> String {
    paragraph
        .children()
        .filter(|node| node.has_tag_name("Text"))
        .map(|node| {
            if node
                .attribute("Style")
                .is_some_and(|style| !style.is_empty())
            {
                result.notice("Bold, italic and underline were removed.");
            }
            node.text().unwrap_or_default()
        })
        .collect()
}

pub fn write(title: &str, elements: &[Element]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\" ?>\n<FinalDraft DocumentType=\"Script\" Template=\"No\" Version=\"5\">\n  <Content>\n",
    );
    for element in elements {
        let text = element.text.trim_matches('\n');
        if text.trim().is_empty() {
            continue;
        }
        let (kind, capitals) = match element.kind {
            Kind::SceneHeading => ("Scene Heading", true),
            Kind::Action => ("Action", false),
            Kind::Character => ("Character", true),
            Kind::Parenthetical => ("Parenthetical", false),
            Kind::Dialogue => ("Dialogue", false),
            Kind::Transition => ("Transition", true),
            Kind::Shot => ("Shot", true),
            // Private notes stay in Eidetic. Final Draft would print them.
            Kind::Note => continue,
        };
        let text = if capitals {
            text.to_uppercase()
        } else {
            text.to_owned()
        };
        out.push_str(&paragraph(&format!(" Type=\"{kind}\""), &text));
    }
    out.push_str("  </Content>\n  <TitlePage>\n    <Content>\n");
    out.push_str(&paragraph(" Alignment=\"Center\"", title));
    out.push_str("    </Content>\n  </TitlePage>\n</FinalDraft>\n");
    out
}

fn paragraph(attributes: &str, text: &str) -> String {
    format!(
        "    <Paragraph{attributes}>\n      <Text>{}</Text>\n    </Paragraph>\n",
        escape(text)
    )
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for value in text.chars() {
        match value {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\n' | '\t' => out.push(value),
            // XML 1.0 has no way to write other control characters.
            value if value.is_control() => {}
            value => out.push(value),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_written_reads_back_the_same_except_notes() {
        let elements = vec![
            Element::new(Kind::SceneHeading, "INT. CAFE - NIGHT"),
            Element::new(Kind::Action, "Salt & <vinegar>.\nRain."),
            Element::new(Kind::Character, "MARA"),
            Element::new(Kind::Parenthetical, "(beat)"),
            Element::new(Kind::Dialogue, "雨\u{1}."),
            Element::new(Kind::Note, "private"),
            Element::new(Kind::Shot, "CLOSE ON THE DIAL"),
            Element::new(Kind::Transition, "CUT TO:"),
        ];
        let script = read(&write("Low & Tide", &elements)).unwrap();
        assert_eq!(script.title.as_deref(), Some("Low & Tide"));
        let mut expected = elements;
        expected.remove(5);
        expected[4].text = "雨.".into();
        assert_eq!(script.elements, expected);
    }

    #[test]
    fn reads_styled_runs_and_side_by_side_dialogue() {
        let script = read(
            r#"<FinalDraft DocumentType="Script"><Content>
            <Paragraph Number="4" Type="Scene Heading"><Text>INT. SHED</Text></Paragraph>
            <Paragraph><DualDialogue>
              <Paragraph Type="Character"><Text>IVO</Text></Paragraph>
              <Paragraph Type="Dialogue"><Text>No</Text><Text Style="Italic">w</Text><Text>.</Text></Paragraph>
            </DualDialogue></Paragraph>
            <Paragraph Type="Cast List"><Text>Ivo</Text></Paragraph>
            </Content></FinalDraft>"#,
        )
        .unwrap();
        let text: Vec<_> = script.elements.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(text, ["INT. SHED", "IVO", "Now.", "Ivo"]);
        assert_eq!(script.notices.len(), 4);
    }

    #[test]
    fn other_files_are_refused() {
        assert!(read("Title: Low Tide").is_err());
        assert!(read("<html/>").is_err());
        let bomb = "<!DOCTYPE x [<!ENTITY a \"aaaa\">]><FinalDraft><Content/></FinalDraft>";
        assert!(read(bomb).is_err());
    }
}
