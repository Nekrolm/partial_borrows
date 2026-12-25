//! A method called in the ordinary way: it hands its fields to the helper,
//! which has the only copy of the body.
#![deny(warnings)]
// The odd receivers and signatures are the point of this file.
#![allow(clippy::needless_arbitrary_self_type, clippy::needless_lifetimes, clippy::borrowed_box, clippy::boxed_local)]
#![allow(clippy::toplevel_ref_arg, clippy::redundant_allocation)]

use partial_borrows::{partial, partial_borrows};
use std::future::Future;
use std::marker::PhantomPinned;
use std::pin::{pin, Pin};
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

fn ready<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    match fut.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(out) => out,
        Poll::Pending => unreachable!(),
    }
}

#[partial_borrows]
#[derive(Default)]
struct Log {
    lines: Vec<String>,
    calls: u32,
    level: u8,
}

trait Named {
    const NAME: &'static str;
}
impl Named for u8 {
    const NAME: &'static str = "u8";
}

#[partial_borrows]
impl Log {
    #[borrows(mut lines, mut calls)]
    fn push(&mut self, line: &str) -> &mut String {
        self.calls += 1;
        self.lines.push(line.to_string());
        self.lines.last_mut().unwrap()
    }

    #[borrows(lines)]
    fn last(&self) -> Option<&String> {
        self.lines.last()
    }

    // A `&mut self` method that changes nothing splits a shared reference.
    #[borrows(lines, level)]
    fn peek(&mut self) -> (&[String], u8) {
        (&self.lines, self.level)
    }

    #[borrows()]
    fn nothing(&self, x: u8) -> u8 {
        x + 1
    }

    // Patterns are matched in the helper; the method gives them names.
    #[borrows(mut calls, level)]
    fn patterns(&mut self, (a, b): (u32, u32), mut c: u32, ref d: u32, _: u8, &[e, ..]: &[u32; 2]) -> u32 {
        c += a + b + *d + e + self.level as u32;
        self.calls += c;
        self.calls
    }

    // Generic parameters go to the helper by name: `T` and `N` are in no argument.
    #[borrows(level)]
    fn name_of<T: Named>(&self) -> (&'static str, u8) {
        (T::NAME, self.level)
    }

    #[borrows(level)]
    fn repeat<const N: usize>(&self) -> [u8; N] {
        [self.level; N]
    }

    #[borrows(mut lines)]
    fn extend<'a, I>(&mut self, items: I, sep: impl AsRef<str>, fallback: &'a str) -> &'a str
    where
        I: IntoIterator,
        I::Item: ToString,
    {
        let line = items.into_iter().map(|i| i.to_string()).collect::<Vec<_>>().join(sep.as_ref());
        self.lines.push(line);
        fallback
    }

    #[borrows(mut calls)]
    fn countdown(&mut self, n: u32) -> u32 {
        self.calls += 1;
        if n == 0 {
            self.calls
        } else {
            self.countdown(n - 1)
        }
    }

    #[borrows(mut calls)]
    const fn bump(&mut self) -> u32 {
        self.calls += 1;
        self.calls
    }

    #[borrows(calls)]
    const fn calls(&self) -> u32 {
        self.calls
    }

    #[borrows(mut level)]
    unsafe fn set_level(&mut self, from: *const u8) -> u8 {
        self.level = unsafe { *from };
        self.level
    }

    #[borrows(mut lines, level)]
    async fn push_later(&mut self, line: impl Future<Output = String>) -> usize {
        let line = line.await;
        self.lines.push(format!("{}:{line}", self.level));
        self.lines.len()
    }

    #[borrows(level)]
    #[deprecated]
    #[must_use]
    #[inline(never)]
    fn old_level(&self) -> u8 {
        self.level
    }

    #[borrows(lines)]
    fn long_lines(&self, min: usize) -> impl Iterator<Item = &str> + '_ {
        self.lines.iter().map(String::as_str).filter(move |l| l.len() >= min)
    }

    // Attributes are on the method and on the helper, so this one reaches the body.
    #[borrows(level)]
    #[track_caller]
    fn caller_line(&self) -> u32 {
        std::panic::Location::caller().line() + self.level as u32
    }

    // An attribute on a parameter: the method keeps its own copy of the body.
    #[borrows(level)]
    fn with_attribute(&self, #[allow(unused_variables)] unused: u8) -> u8 {
        self.level
    }
}

#[test]
fn the_body_runs_once() {
    let mut log = Log::default();
    log.push("a").push('!');
    assert_eq!(log.calls, 1);
    assert_eq!(log.last().map(String::as_str), Some("a!"));
    let (lines, level) = log.peek();
    assert_eq!((lines.len(), level), (1, 0));
    assert_eq!(log.nothing(1), 2);
    assert_eq!(log.countdown(3), 5);
    // Both ways of calling a method end up in the same helper.
    partial!(log: Log => {
        let level = log.name_of::<u8>().1;
        let last = log.push("b");           // mut lines, mut calls
        last.push(if level == 0 { '?' } else { '.' });
        assert_eq!(log.countdown(0), 7);
    });
    assert_eq!(log.lines, ["a!", "b?"]);
}

#[test]
fn parameters_are_forwarded() {
    let mut log = Log { level: 1, ..Log::default() };
    assert_eq!(log.patterns((1, 2), 3, 4, 0, &[5, 6]), 16);
    assert_eq!(log.name_of::<u8>(), ("u8", 1));
    assert_eq!(log.repeat::<3>(), [1, 1, 1]);
    let fallback = String::from("none");
    let kept = log.extend([1, 2, 3], "-", &fallback);
    assert_eq!((kept, log.lines[0].as_str()), ("none", "1-2-3"));
    assert_eq!(log.with_attribute(0), 1);
    assert_eq!(log.long_lines(2).collect::<Vec<_>>(), ["1-2-3"]);
    assert_eq!(log.caller_line(), line!() + 1);
    assert_eq!(partial!(log: Log => log.caller_line()), line!() + 1);
}

#[test]
fn qualified_methods() {
    const CALLS: (u32, u32) = {
        let mut log = Log { lines: Vec::new(), calls: 0, level: 0 };
        log.bump();
        // The split is a `const fn`, so `partial!` works in constants too.
        let twice = partial!(log: Log => {
            log.bump();
            log.calls()
        });
        let calls = log.calls();
        std::mem::forget(log);
        (twice, calls)
    };
    assert_eq!(CALLS, (2, 2));

    let mut log = Log::default();
    assert_eq!(unsafe { log.set_level(&7) }, 7);
    assert_eq!(ready(log.push_later(async { String::from("x") })), 1);
    assert_eq!(log.lines, ["7:x"]);
    #[allow(deprecated)]
    let level = log.old_level();
    assert_eq!(level, 7);
}

// The future of an `async` method holds on to the fields it lists and to no
// other: with `raw`, which is not `Send`, left out, the future is `Send`.
#[partial_borrows]
struct Remote {
    raw: *mut u8,
    sent: u32,
}
unsafe impl Send for Remote {}
unsafe impl Sync for Remote {}

#[partial_borrows]
impl Remote {
    #[borrows(mut sent)]
    async fn send(&mut self, n: u32) -> u32 {
        std::future::ready(()).await;
        self.sent += n;
        self.sent
    }

    #[borrows(sent)]
    async fn sent(&self) -> u32 {
        std::future::ready(self.sent).await
    }
}

#[test]
fn async_method_future_is_send() {
    fn sendable<F: Future + Send>(fut: F) -> F::Output {
        ready(fut)
    }
    let mut remote = Remote { raw: std::ptr::null_mut(), sent: 0 };
    assert_eq!(sendable(remote.send(2)), 2);
    assert_eq!(sendable(remote.sent()), 2);
    assert!(remote.raw.is_null());
}

// A shared handle is the field itself, interior mutability included.
#[partial_borrows]
struct Counter {
    ticks: std::cell::Cell<u32>,
    name: String,
    unit: (),
}

#[partial_borrows]
impl Counter {
    #[borrows(ticks, unit)]
    fn tick(&self) -> u32 {
        self.ticks.set(self.ticks.get() + 1);
        let () = self.unit;
        self.ticks.get()
    }

    #[borrows(name)]
    fn name(&self) -> &str {
        &self.name
    }

    #[borrows(ticks)]
    fn ticks(&self) -> &std::cell::Cell<u32> {
        &self.ticks
    }
}

#[test]
fn shared_handles_and_cells() {
    let counter = Counter { ticks: Default::default(), name: String::from("c"), unit: () };
    let (name, ticks) = (counter.name(), counter.ticks());
    assert_eq!(counter.tick(), 1);
    ticks.set(10);
    assert_eq!((counter.tick(), name, counter.ticks.get()), (11, "c", 11));
}

// A struct with parameters, bounds and a field that mentions none of them.
#[partial_borrows]
struct Pair<'a, T: Clone, const N: usize>
where
    T: PartialEq,
{
    items: [T; N],
    name: &'a str,
    hits: u32,
}

#[partial_borrows]
impl<'a, T: Clone + PartialEq, const N: usize> Pair<'a, T, N> {
    #[borrows(items, mut hits)]
    fn find(&mut self, item: &T) -> Option<&T> {
        self.hits += 1;
        self.items.iter().find(|i| *i == item)
    }

    #[borrows(name)]
    fn name(&self) -> &'a str {
        self.name
    }

    #[borrows(items)]
    fn first(&self) -> T {
        self.items[0].clone()
    }
}

#[test]
fn generic_struct() {
    let name = String::from("pair");
    let mut pair = Pair { items: [1, 2], name: &name, hits: 0 };
    assert_eq!(pair.find(&2), Some(&2));
    assert_eq!(pair.find(&3), None);
    // `'a` is the struct's parameter, not the borrow of `pair`.
    let kept = pair.name();
    assert_eq!((pair.first(), pair.hits), (1, 2));
    assert_eq!(pair.find(&1), Some(&1));
    assert_eq!(kept, "pair");
}

// The receivers of `receivers.rs`, called directly.
#[partial_borrows]
#[derive(Default)]
struct Node {
    value: u32,
    label: String,
}

#[partial_borrows]
impl Node {
    #[borrows(label)]
    fn typed(self: &Self) -> &str {
        &self.label
    }

    #[borrows(mut value)]
    fn typed_mut<'a>(self: &'a mut Self) -> &'a mut u32 {
        &mut self.value
    }

    #[borrows(label)]
    fn boxed(self: &Box<Self>) -> &str {
        &self.label
    }

    #[borrows(mut value, label)]
    fn boxed_mut(self: &mut Box<Self>, by: u32) -> (&mut u32, &str) {
        self.value += by;
        (&mut self.value, &self.label)
    }

    #[borrows(value)]
    const fn boxed_const(self: &Box<Self>) -> u32 {
        self.value
    }

    #[borrows(label)]
    fn counted(self: &Rc<Self>) -> &str {
        &self.label
    }

    // `Rc` has no `DerefMut`: fine as long as no field is `mut`.
    #[borrows(value)]
    fn counted_mut(self: &mut Rc<Self>) -> &u32 {
        &self.value
    }

    // (`view` and `shared`: the names of the split functions are not taken.)
    #[borrows(value, label)]
    fn shared(self: &Arc<Self>) -> (u32, &str) {
        (self.value, &self.label)
    }

    #[borrows(mut value)]
    fn view(&mut self) -> &mut u32 {
        &mut self.value
    }

    #[borrows(label)]
    fn pinned(self: Pin<&Self>) -> &str {
        &self.label
    }

    #[borrows(mut value)]
    fn pinned_mut(self: Pin<&mut Self>) -> &mut u32 {
        self.value += 1;
        &mut self.value
    }

    #[borrows(label)]
    fn pinned_box(self: &Pin<Box<Self>>) -> &str {
        &self.label
    }

    #[borrows(mut value)]
    fn pinned_box_mut(self: &mut Pin<Box<Self>>) -> &mut u32 {
        &mut self.value
    }

    #[borrows(mut value)]
    fn pin_of_box(self: Pin<&mut Box<Self>>) -> &mut u32 {
        &mut self.value
    }

    // The reference is inside the pointer: there is no general way from here
    // to a `&Self`, so this method keeps its own copy of the body.
    #[borrows(value)]
    fn inside_out(self: Box<&Self>) -> &u32 {
        &self.value
    }
}

#[test]
fn receivers() {
    let mut node = Node { value: 1, label: String::from("n") };
    *node.typed_mut() += 1;
    *node.view() += 1;
    partial!(node: Node => *node.view() -= 1);
    assert_eq!((node.typed(), node.value), ("n", 2));
    assert_eq!(*Box::new(&node).inside_out(), 2);
    *Pin::new(&mut node).pinned_mut() += 1;
    assert_eq!((Pin::new(&node).pinned(), node.value), ("n", 4));

    let mut boxed = Box::new(node);
    let (value, label) = boxed.boxed_mut(1);
    *value += 1;
    assert_eq!(label, "n");
    assert_eq!((boxed.boxed(), boxed.boxed_const()), ("n", 6));
    *Pin::new(&mut boxed).pin_of_box() += 1;

    let mut pinned = Box::into_pin(boxed);
    *pinned.pinned_box_mut() += 1;
    assert_eq!((pinned.pinned_box(), pinned.value), ("n", 8));

    let mut counted = Rc::new(Node { value: 3, label: String::from("rc") });
    assert_eq!(counted.counted(), "rc");
    assert_eq!(*counted.counted_mut(), 3);
    assert_eq!(Arc::new(Node::default()).shared(), (0, ""));
}

// Through a `Pin`, a struct that is not `Unpin` gives out shared field borrows only.
#[partial_borrows]
struct Stuck {
    value: u32,
    _pin: PhantomPinned,
}

#[partial_borrows]
impl Stuck {
    #[borrows(value)]
    fn value(self: Pin<&mut Self>) -> &u32 {
        &self.value
    }

    #[borrows(value)]
    fn peek(self: Pin<&Self>) -> u32 {
        self.value
    }
}

#[test]
fn pinned_and_not_unpin() {
    let mut stuck = pin!(Stuck { value: 9, _pin: PhantomPinned });
    assert_eq!(stuck.as_ref().peek(), 9);
    assert_eq!(*stuck.as_mut().value(), 9);
}

// Methods written by a `macro_rules!` macro: the parameter names have the
// macro's hygiene, and the delegating call has to use the very same names.
macro_rules! accessors {
    ($ty:ident: $($get:ident $set:ident $field:ident: $t:ty),*) => {
        #[partial_borrows]
        impl $ty {
            $(
                #[borrows($field)]
                fn $get(&self) -> &$t { &self.$field }
                #[borrows(mut $field)]
                fn $set(&mut self, value: $t) -> $t { std::mem::replace(&mut self.$field, value) }
            )*
        }
    };
}

#[partial_borrows]
struct Point {
    x: i32,
    y: i32,
}
accessors!(Point: x set_x x: i32, y set_y y: i32);

#[test]
fn methods_from_a_macro() {
    let mut p = Point { x: 1, y: 2 };
    assert_eq!((p.set_x(3), p.set_y(4)), (1, 2));
    assert_eq!((*p.x(), *p.y()), (3, 4));
}
