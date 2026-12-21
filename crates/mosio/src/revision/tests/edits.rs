use super::*;

#[test]
fn runs_are_text_nodes_and_inline_children() {
    let d = title(HL);
    let r = text_runs(&d, "a/title").unwrap();
    assert_eq!(
        (r["has_children"].as_bool(), r["editable"].as_bool(), r["text"].as_str()),
        (Some(true), Some(true), Some("Make videos faster"))
    );
    assert_eq!(r["runs"][1], json!({ "kind": "child", "tag": "span", "id": "a/hl", "class": "hl", "text": "videos" }));
    assert_eq!(r["runs"].as_array().unwrap().len(), 3);
    let plain = title("Hello");
    assert_eq!(text_runs(&plain, "a/title").unwrap()["has_children"], false);
}

#[test]
fn edit_by_runs_keeps_the_child_exactly() {
    let d = title(HL);
    edit_text_with(&d, "a/title", None, Some(&strs(&["Bikin ", "video", " lebih cepat"]))).unwrap();
    assert_eq!(h1(&d), r#"Bikin <span class="hl" data-mosio-id="a/hl">video</span> lebih cepat"#);
    // wrong run count is a structure error and writes nothing
    let e = edit_text_with(&d, "a/title", None, Some(&strs(&["x"]))).unwrap_err();
    assert!(e.to_string().starts_with("E_EDIT_TEXT_STRUCTURE"));
    assert!(h1(&d).starts_with("Bikin "));
}

#[test]
fn plain_text_maps_only_when_unambiguous() {
    let d = title(HL);
    // the child text is unchanged and occurs once: the text around it fills the text runs
    edit_text(&d, "a/title", "Bikin videos cepat").unwrap();
    assert_eq!(h1(&d), r#"Bikin <span class="hl" data-mosio-id="a/hl">videos</span> cepat"#);
    // the child text is gone: refused, the runs are listed
    let e = edit_text(&d, "a/title", "Bikin video cepat").unwrap_err().to_string();
    assert!(e.starts_with("E_EDIT_TEXT:") && e.contains("--runs") && e.contains("<span.hl>\"videos\""), "{e}");
    // the child text occurs twice: ambiguous
    let e = edit_text(&d, "a/title", "videos and videos").unwrap_err().to_string();
    assert!(e.starts_with("E_EDIT_TEXT:"), "{e}");
    assert!(h1(&d).contains("Bikin "));
}

#[test]
fn text_without_a_leading_run_cannot_gain_one() {
    let d = title(r#"<span class="hl">Hot</span> deal"#);
    let e = edit_text(&d, "a/title", "Big Hot sale").unwrap_err().to_string();
    assert!(e.starts_with("E_EDIT_TEXT:"), "{e}");
    edit_text(&d, "a/title", "Hot sale").unwrap();
    edit_text_with(&d, "a/title", None, Some(&strs(&["Hot", " sale"]))).unwrap();
    assert_eq!(h1(&d), r#"<span class="hl">Hot</span> sale"#);
}

#[test]
fn structure_changes_are_refused() {
    for inner in
        ["A <div>block</div> B", "A <span>x <b>nested</b></span> B", "A<br>B", "A <span/> B", "A <!-- c --> B", "A <script>x()</script>"]
    {
        let d = title(inner);
        let e = edit_text(&d, "a/title", "new").unwrap_err().to_string();
        assert!(e.starts_with("E_EDIT_TEXT_STRUCTURE"), "{inner}: {e}");
        let r = text_runs(&d, "a/title").unwrap();
        assert_eq!(r["editable"], false, "{inner}");
        assert!(std::fs::read_to_string(d.join("scenes/a.html")).unwrap().contains(inner));
    }
}

#[test]
fn text_is_escaped_and_untouched_runs_keep_their_bytes() {
    let d = title(r#"Tom &amp; <span class="hl">Jerry</span> &lt;3"#);
    // `Tom &amp; ` and the child are unchanged: their source bytes stay
    edit_text_with(&d, "a/title", None, Some(&strs(&["Tom & ", "Jerry", " </h1><script>alert(1)</script>"]))).unwrap();
    assert_eq!(h1(&d), r#"Tom &amp; <span class="hl">Jerry</span> &lt;/h1&gt;&lt;script&gt;alert(1)&lt;/script&gt;"#);
    let d = title(HL);
    edit_text_with(&d, "a/title", None, Some(&strs(&["a", "<img src=x onerror=1>", "b"]))).unwrap();
    assert_eq!(h1(&d), r#"a<span class="hl" data-mosio-id="a/hl">&lt;img src=x onerror=1&gt;</span>b"#);
    // an element without children takes the text escaped as before
    let d = title("Hello");
    edit_text(&d, "a/title", "<b>&</b>").unwrap();
    assert_eq!(h1(&d), "&lt;b&gt;&amp;&lt;/b&gt;");
}

#[test]
fn entities_decode_and_empty_elements_take_one_run() {
    assert_eq!(
        decode("a &amp;amp; &lt;b&gt; &#233; &#xE9; &eacute; &copy; &mdash; &"),
        "a &amp; <b> \u{e9} \u{e9} &eacute; \u{a9} \u{2014} &"
    );
    let d = title(r#"caf&#233; <span class="hl">x</span>"#);
    assert_eq!(text_runs(&d, "a/title").unwrap()["runs"][0]["text"], "caf\u{e9} ");
    let d = title("");
    edit_text_with(&d, "a/title", None, Some(&strs(&["Hi & bye"]))).unwrap();
    assert_eq!(h1(&d), "Hi &amp; bye");
    let e = edit_text_with(&d, "a/title", None, Some(&strs(&["a", "b"]))).unwrap_err().to_string();
    assert!(e.starts_with("E_EDIT_TEXT_STRUCTURE"), "{e}");
}

#[test]
fn element_facts_key_on_semantic_id_and_see_nesting() {
    let f = crate::merge::html::facts(
        r#"<div><h1 data-mosio-id="hook/title">Faster <b>now</b></h1><p class="x" style="top: 1px" data-mosio-id="hook/sub"><i data-mosio-id="hook/em">Now</i></p></div>"#,
    );
    assert_eq!(describe(&f["hook/title"]), "Faster now");
    assert_eq!(describe(&f["hook/sub"]), " [class=\"x\" style=\"top: 1px\"]", "no text of its own: the brackets come after an empty text");
    assert_eq!((f["hook/em"].parent.as_str(), f["hook/em"].text.as_str()), ("hook/sub", "Now"));
}

#[test]
fn changed_fields_name_text_attributes_style_and_moves() {
    let facts = crate::merge::html::facts;
    let a = facts(
        r#"<div data-mosio-id="a"><p data-mosio-id="p" class="x" style="top:1px;left:2px">Hi</p><p data-mosio-id="q">Q</p></div><div data-mosio-id="b"></div>"#,
    );
    let b = facts(
        r#"<div data-mosio-id="a"><p data-mosio-id="q">Q</p></div><div data-mosio-id="b"><p data-mosio-id="p" class="y" style="top:3px;left:2px">Hello</p></div>"#,
    );
    assert_eq!(changed_fields(a.get("p"), b.get("p")), ["text", "attr:class", "style:top", "parent"]);
    assert!(changed_fields(a.get("q"), b.get("q")).is_empty(), "an unchanged element after a removed sibling is not an order change");
    assert_eq!(changed_fields(None, b.get("p")), ["exists"]);
}

#[test]
fn json_diff_reports_pointers() {
    let mut out = Vec::new();
    json_diff("", &serde_json::json!({"scenes":[{"frames":315}]}), &serde_json::json!({"scenes":[{"frames":345}]}), &mut out);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].0, "/scenes/0/frames");
}
