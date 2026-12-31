use crate::ui::pages;

/// The page as text.
fn page() -> String {
    String::from_utf8_lossy(pages::INDEX).into_owned()
}

#[test]
fn the_page_loads_its_script_and_its_style_from_next_to_it() {
    let page = page();
    assert!(page.contains("src=\"./app.js\""), "{page}");
    assert!(page.contains("href=\"./app.css\""), "{page}");
    assert!(!pages::SCRIPT.is_empty());
    assert!(!pages::STYLE.is_empty());
}

#[test]
fn the_page_runs_and_styles_nothing_inline() {
    let page = page();
    let (_, rest) = page.split_once("<script").expect("a script tag");
    let (attributes, _) = rest.split_once("</script>").expect("the tag closes");
    let (_, code) = attributes.split_once('>').expect("the opening tag ends");
    assert!(code.trim().is_empty(), "{code}");
    assert!(!page.contains("<style"), "{page}");
    assert!(!page.contains("style=\""), "{page}");
}
