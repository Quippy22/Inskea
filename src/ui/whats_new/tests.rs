use super::markdown::{parse_inline_formatting, parse_updates, InlineNode, MdBlock};
use super::UPDATES_MD;

#[test]
fn parses_updates_markdown_correctly() {
    let md = r#"
# What's New

## v3.1.1
### Fast Image Rendering
- Blob URL caching: In-memory **Blob URLs** prevent lag.
- Downscaled `raster` decodes smoothly.

### Export Scopes
- Fine-grained export options.

## v3.1.0
### Snippet Catalogue
- Reusable snippet storage.
"#;
    let updates = parse_updates(md, "3.1.1");
    assert_eq!(updates.len(), 2);

    let u0 = &updates[0];
    assert_eq!(u0.version, "v3.1.1");
    assert!(u0.is_current);
    assert_eq!(u0.sections.len(), 2);
    assert_eq!(
        u0.sections[0].title,
        vec![InlineNode::Text("Fast Image Rendering".into())]
    );
    match &u0.sections[0].blocks[0] {
        MdBlock::List { ordered, items, .. } => {
            assert!(!ordered);
            assert_eq!(items.len(), 2);
        }
        other => panic!("Expected list block, got {other:?}"),
    }
    assert_eq!(
        u0.sections[1].title,
        vec![InlineNode::Text("Export Scopes".into())]
    );

    let u1 = &updates[1];
    assert_eq!(u1.version, "v3.1.0");
    assert!(!u1.is_current);
    assert_eq!(u1.sections.len(), 1);
    assert_eq!(
        u1.sections[0].title,
        vec![InlineNode::Text("Snippet Catalogue".into())]
    );
}

#[test]
fn parses_release_dates_nested_lists_code_quotes_and_tasks() {
    let md = r###"
## [v3.4.0] - 2026-05-01
Intro paragraph spanning
two lines.

> Important release note.

### Highlights
1. First ordered item
   - Nested bullet with `inline code`
2. Second ordered item
- [x] Shipped feature
- [ ] Upcoming polish

```rust
fn hello() {
    println!("## not a heading");
}
```
"###;
    let updates = parse_updates(md, "3.4.0");
    assert_eq!(updates.len(), 1);
    let rel = &updates[0];
    assert_eq!(rel.version, "v3.4.0");
    assert_eq!(rel.date.as_deref(), Some("2026-05-01"));
    assert!(rel.is_current);

    assert_eq!(rel.intro.len(), 2);
    assert_eq!(
        rel.intro[0],
        MdBlock::Paragraph(vec![InlineNode::Text(
            "Intro paragraph spanning two lines.".into()
        )])
    );
    assert!(matches!(rel.intro[1], MdBlock::Blockquote(_)));

    assert_eq!(rel.sections.len(), 1);
    let blocks = &rel.sections[0].blocks;
    assert!(matches!(
        &blocks[0],
        MdBlock::List { ordered: true, start: 1, items } if items.len() == 2 && items[0].children.len() == 1
    ));
    assert!(matches!(
        &blocks[1],
        MdBlock::List { ordered: false, items, .. }
            if items.len() == 2 && items[0].checked == Some(true) && items[1].checked == Some(false)
    ));
    assert_eq!(
        blocks[2],
        MdBlock::CodeBlock {
            language: Some("rust".into()),
            code: "fn hello() {\n    println!(\"## not a heading\");\n}".into(),
        }
    );
}

#[test]
fn parses_rich_inline_formatting() {
    let segs = parse_inline_formatting(
        "Hello **world**, *italic*, ~~old~~, `code_here`, snake_case, and [docs](https://example.com)!",
    );
    assert_eq!(
        segs,
        vec![
            InlineNode::Text("Hello ".into()),
            InlineNode::Bold(vec![InlineNode::Text("world".into())]),
            InlineNode::Text(", ".into()),
            InlineNode::Italic(vec![InlineNode::Text("italic".into())]),
            InlineNode::Text(", ".into()),
            InlineNode::Strike(vec![InlineNode::Text("old".into())]),
            InlineNode::Text(", ".into()),
            InlineNode::Code("code_here".into()),
            InlineNode::Text(", snake_case, and ".into()),
            InlineNode::Link {
                label: vec![InlineNode::Text("docs".into())],
                url: "https://example.com".into(),
            },
            InlineNode::Text("!".into()),
        ]
    );
}

#[test]
fn rejects_unsafe_link_schemes_and_preserves_escaped_chars() {
    let segs = parse_inline_formatting(r#"Bad [xss](javascript:alert(1)) and \*literal\*"#);
    assert_eq!(
        segs,
        vec![InlineNode::Text(
            "Bad [xss](javascript:alert(1)) and *literal*".into()
        )]
    );
}

#[test]
fn embedded_updates_md_is_valid() {
    let current_version = env!("CARGO_PKG_VERSION");
    let updates = parse_updates(UPDATES_MD, current_version);
    assert!(
        !updates.is_empty(),
        "Embedded updates.md must contain releases"
    );
    assert!(
        updates.iter().any(|u| u.is_current),
        "Embedded updates.md must contain an entry for current version {current_version}"
    );
}
