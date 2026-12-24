//! Pages with odd and broken markup, read as text and as pieces.

#![allow(clippy::unwrap_used)]

use super::*;

fn base() -> Url {
    Url::parse("https://example.com/dir/page.html").unwrap()
}

fn body(html: &str) -> String {
    to_text(html, &base()).body
}

#[test]
fn what_only_looks_like_markup_stays_as_text() {
    assert_eq!(body("a < b <3 </ > </1> <"), "a < b <3 </ > </1> <");
    assert_eq!(body("<!DOCTYPE html><?xml v?>x<!>y"), "xy");
    // Cut off inside a declaration, a comment or a closing tag.
    for page in ["ok<!", "ok<!--", "ok<?", "ok</p", "ok<p", "ok<!x"] {
        let got = body(page);
        assert!(got.starts_with("ok"), "{page}: {got}");
    }
    assert_eq!(body("<x:y_z-1>inside</x:y_z-1>"), "inside");
}

#[test]
fn a_page_of_tags_that_never_end_is_read_as_text_in_bounded_time() {
    // The one whole tag is further on than any of them may reach.
    let page = "<a ".repeat(2000) + &"x".repeat(70_000) + "<b>end";
    let got = body(&page);
    assert!(got.starts_with("<a <a"), "{}", &got[..20]);
    // Once the allowance is used up even a whole tag is read as text.
    assert!(got.ends_with("<b>end"), "{}", &got[got.len() - 20..]);
    let pieces = tokens(&page);
    assert!(!pieces.iter().any(|t| matches!(t, Tok::Open(..))));
}

#[test]
fn titles_hidden_parts_and_text_areas() {
    let t = to_text(
        "<title> </title><title>One</title><title>Two</title><p>x</p>",
        &base(),
    );
    assert_eq!(t.title.as_deref(), Some("One"));
    assert_eq!(body("a<textarea>typed <p>here</textarea>b"), "ab");
    assert_eq!(
        body("<div style='visibility: hidden'>no</div><br hidden><p style='color:red'>yes</p>"),
        "yes"
    );
}

#[test]
fn rules_quotes_images_and_links_with_little_in_them() {
    assert_eq!(body("a<hr>b"), "a\n\n---\n\nb");
    assert_eq!(body("<blockquote>said</blockquote>"), "> said");
    assert_eq!(body("<img src=x><img alt='  '>t"), "t");
    assert_eq!(
        body("<a href=''>empty</a> <a href='http://['>bad</a>"),
        "empty bad"
    );
    assert_eq!(
        body("<a href='/a'>word </a>next"),
        "[word](https://example.com/a) next"
    );
    let long = format!("<a href='/l'>{}<b>more</b></a>", "w".repeat(450));
    let got = body(&long);
    assert!(got.len() < 500 && !got.contains("more"), "{got}");
    assert_eq!(
        body("<pre><a href='/p'>in  pre</a> x\r\ny</pre>"),
        "[in pre](https://example.com/p) x\ny"
    );
    assert_eq!(
        body("<p> </p><p> lead</p><br><br><br><br>end"),
        "lead\n\nend"
    );
}

#[test]
fn attributes_are_read_however_they_are_written() {
    let pieces = tokens("<a  HREF = /x  title\t= 'T' lone data-x=\"1>2\"/>");
    let Tok::Open(name, attrs) = &pieces[0] else {
        panic!("{pieces:?}")
    };
    assert_eq!(name, "a");
    let got: Vec<(&str, &str)> = attrs.iter().map(|(a, b)| (&**a, &**b)).collect();
    assert_eq!(
        got,
        [
            ("href", "/x"),
            ("title", "T"),
            ("lone", ""),
            ("data-x", "1>2")
        ]
    );
    // Cut off anywhere inside: no tag.
    for page in [
        "<a", "<a x", "<a x ", "<a x=", "<a x= ", "<a x=y", "<a x='y",
    ] {
        assert_eq!(tokens(page)[0], Tok::Text("<".into()), "{page}");
    }
}

#[test]
fn pieces_leave_out_comments_declarations_and_scripts() {
    use Tok::{Close, Open, Text};
    let open = |n: &str| Open(n.into(), Vec::new());
    assert_eq!(
        tokens("<!-- c --><!d><?p?><p>t</P ></ ><script><p></scripts></script>u"),
        [
            open("p"),
            Text("t".into()),
            Close("p".into()),
            Text("<".into()),
            Text("/ >".into()),
            Text("u".into()),
        ]
    );
    // Nothing ends: the rest of the page belongs to what began.
    for page in ["<!-- c", "<!d", "<?p", "</p", "<style>x", "<style></sty"] {
        let got = tokens(page);
        assert!(
            got.is_empty() || got == [Close("p".into())],
            "{page}: {got:?}"
        );
    }
    assert_eq!(tokens("<x:a_b")[0], Text("<".into()));
    let many = "<i>".repeat(MAX_TOKENS + 10);
    assert_eq!(tokens(&many).len(), MAX_TOKENS);
}

#[test]
fn a_hidden_element_without_an_end_hides_the_rest() {
    assert_eq!(body("seen<div hidden>no"), "seen");
    assert_eq!(body("seen<div hidden><div>no</div>still"), "seen");
    assert_eq!(body("a<svg><svg/><svg></svg></svg>b"), "ab");
}

#[test]
fn every_named_character_is_decoded() {
    assert_eq!(
        decode(
            "&lt;&gt;&quot;&apos;&nbsp;&copy;&reg;&trade;&hellip;&mdash;&ndash;&lsquo;&rsquo;\
             &ldquo;&rdquo;&laquo;&raquo;&middot;&bull;&euro;&pound;&yen;&cent;&deg;&plusmn;\
             &times;&divide;&larr;&rarr;"
        ),
        "<>\"' \u{a9}\u{ae}\u{2122}\u{2026}\u{2014}\u{2013}\u{2018}\u{2019}\u{201c}\u{201d}\u{ab}\u{bb}\u{b7}\u{2022}\u{20ac}\u{a3}\u{a5}\u{a2}\u{b0}\u{b1}\u{d7}\u{f7}\u{2190}\u{2192}"
    );
    // A soft hyphen, and references that are not numbers, stay as written.
    assert_eq!(decode("&shy;&#xZ;&#1a;"), "&shy;&#xZ;&#1a;");
}

#[test]
fn a_line_break_after_a_tag_inside_preformatted_text_stays() {
    assert_eq!(
        body("<pre><span>let a;</span>\n<span>let b;</span></pre>"),
        "let a;\nlet b;"
    );
}

#[test]
fn a_space_that_was_cut_off_the_label_of_a_link_is_kept_after_it() {
    // The label holds 400 characters: here the space fits and the word
    // after it does not.
    let label = "a".repeat(399);
    let got = body(&format!("<a href=/x>{label} b</a>c"));
    assert_eq!(got, format!("[{label}](https://example.com/x) c"));
}

#[test]
fn a_line_does_not_begin_with_a_space_left_over_from_a_link() {
    let got = body("<pre><a href=/y> z </a>\n\n<a href=/w>w</a></pre>");
    assert_eq!(
        got,
        "[z](https://example.com/y)\n[w](https://example.com/w)"
    );
}

#[test]
fn blank_lines_are_not_kept_at_the_start_and_not_doubled() {
    assert_eq!(
        body("<pre>\n\n\nfirst\n\n\n\nsecond</pre>"),
        "first\n\nsecond"
    );
}
