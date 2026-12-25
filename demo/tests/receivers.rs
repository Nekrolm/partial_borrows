//! Receivers other than plain `&self` / `&mut self`.
#![deny(warnings)]
#![forbid(unsafe_code)]
// The odd receivers are the point of this file.
#![allow(clippy::needless_arbitrary_self_type, clippy::needless_lifetimes, clippy::borrowed_box, clippy::boxed_local)]

use partial_borrows::{partial, partial_borrows};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

#[partial_borrows]
#[derive(Default)]
struct Doc {
    title: String,
    lines: Vec<String>,
    edits: u32,
}

#[partial_borrows]
impl Doc {
    // Typed forms of the ordinary receivers.
    #[borrows(title)]
    fn title(self: &Self) -> &str {
        &self.title
    }

    #[borrows(mut lines)]
    fn lines_mut(self: &mut Self) -> &mut Vec<String> {
        &mut self.lines
    }

    #[borrows(mut edits)]
    fn edited<'a>(self: &'a mut Self) -> &'a mut u32 {
        self.edits += 1;
        &mut self.edits
    }

    // A reference to a smart pointer: the method is called on a `Box<Doc>` /
    // `Rc<Doc>`, and through a view it borrows just its fields.
    #[borrows(mut lines, mut edits)]
    fn push(self: &mut Box<Self>, line: &str) -> &mut String {
        self.edited();
        self.lines.push(line.to_string());
        self.lines.last_mut().unwrap()
    }

    #[borrows(lines)]
    fn first(self: &Box<Self>, _other: &str) -> Option<&String> {
        self.lines.first()
    }

    #[borrows(edits)]
    fn edits(self: &Rc<Self>) -> u32 {
        self.edits
    }

    #[borrows(title, lines)]
    fn summary(self: &Arc<Self>) -> (&str, usize) {
        (self.title(), self.lines.len())
    }

    // Pinned receivers. `Doc` is `Unpin`, so `self.title` may be written to.
    #[borrows(mut title, lines)]
    fn retitle(mut self: Pin<&mut Self>, title: &str) -> usize {
        self.title.clear();
        self.title.push_str(title);
        self.title.len() + self.lines.len()
    }

    #[borrows(lines)]
    fn len(self: Pin<&Self>) -> usize {
        self.lines.len()
    }

    // By-value receivers consume the object: they need the whole `self`.
    #[borrows(*)]
    fn into_lines(self) -> Vec<String> {
        self.lines
    }

    #[borrows(*)]
    fn into_title(self: Box<Self>) -> String {
        self.title
    }

    #[borrows(*)]
    fn shared_title(self: Rc<Self>) -> String {
        self.title.clone()
    }
}

#[test]
fn typed_reference_receivers() {
    let mut d = Doc { title: "t".into(), ..Doc::default() };
    partial!(d: Doc => {
        let title = d.title();          // title
        let lines = d.lines_mut();      // mut lines
        let edits = d.edited();         // mut edits
        lines.push(format!("{title}{edits}"));
        *edits += 10;
    });
    assert_eq!((d.lines.as_slice(), d.edits), (&["t1".to_string()][..], 11));
}

#[test]
fn smart_pointer_receivers() {
    // Ordinary calls go through the pointer, as the signatures say.
    let mut boxed = Box::new(Doc::default());
    boxed.push("a").push('!');
    assert_eq!(boxed.first(""), Some(&"a!".to_string()));
    assert_eq!(Rc::new(Doc::default()).edits(), 0);
    assert_eq!(Arc::new(Doc::default()).summary(), ("", 0));

    // Through a view the same methods borrow only their fields, whatever
    // owns the object: a `Box`, a plain value or a `&mut`.
    partial!(boxed: Doc => {
        let line = boxed.push("b");         // mut lines + mut edits
        let title = boxed.title();          // title
        line.push_str(title);
        assert_eq!(boxed.edits(), 2);
        assert_eq!(boxed.summary(), ("", 2));
    });
    let mut plain = Doc::default();
    let (first, edits) = partial!(plain: Doc => {
        plain.push("x");
        (plain.first("ignored"), plain.edited())
    });
    assert_eq!((first.map(String::as_str), *edits), (Some("x"), 2));
    assert_eq!(boxed.into_title(), "");
}

#[test]
fn pinned_receivers() {
    let mut d = Doc::default();
    Pin::new(&mut d).retitle("pinned");
    assert_eq!(Pin::new(&d).len(), 0);
    partial!(d: Doc => {
        let edits = d.edited();             // mut edits
        *edits += d.retitle("view") as u32; // mut title + lines
        let lines = d.lines_mut();          // mut lines
        lines.push(d.title().to_string());
        assert_eq!((d.len(), *edits), (1, 5));
    });
    assert_eq!((d.title.as_str(), d.len_plain()), ("view", 1));
    assert_eq!(Rc::new(Doc::default()).shared_title(), "");
    assert_eq!(d.into_lines(), ["view"]);
}

impl Doc {
    fn len_plain(&self) -> usize {
        Pin::new(self).len()
    }
}
