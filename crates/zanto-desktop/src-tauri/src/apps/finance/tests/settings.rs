use crate::apps::finance::settings::{default_widgets, WIDGET_KINDS};

#[test]
fn every_default_widget_kind_is_saveable() {
    let defaults = default_widgets();
    for w in defaults.as_array().unwrap() {
        let kind = w.get("kind").and_then(|v| v.as_str()).unwrap();
        assert!(
            WIDGET_KINDS.contains(&kind),
            "default widget kind '{kind}' is not saveable"
        );
    }
}
