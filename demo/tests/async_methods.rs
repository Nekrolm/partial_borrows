//! `async` methods: the future is as small as the listed fields allow, and
//! otherwise behaves as that of an `async fn`.

use partial_borrows::{partial, partial_borrows};
use std::cell::RefCell;
use std::fmt::Debug;
use std::future::{ready, Future};
use std::mem::size_of_val;
use std::pin::{pin, Pin};
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

type Error = Box<dyn std::error::Error>;

fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            return out;
        }
    }
}

/// Pending once.
async fn pause() {
    let mut polled = false;
    std::future::poll_fn(|_| if std::mem::replace(&mut polled, true) { Poll::Ready(()) } else { Poll::Pending }).await
}

struct Note<'a>(&'static str, &'a RefCell<Vec<&'static str>>);
impl Drop for Note<'_> {
    fn drop(&mut self) {
        self.1.borrow_mut().push(self.0);
    }
}

#[partial_borrows]
#[derive(Default)]
struct S {
    a: u64,
    b: u64,
    c: u64,
    d: u64,
    list: Vec<u8>,
}

#[partial_borrows]
impl S {
    #[borrows(mut a)]
    async fn one(&mut self) -> u64 {
        self.a += 1;
        ready(()).await;
        self.a
    }

    #[borrows(mut a, b, c, d)]
    async fn four(&mut self, x: u64) -> u64 {
        self.a += x;
        ready(()).await;
        self.a + self.b + self.c + self.d
    }

    // Coercions at `return`, `?` and the tail need the declared type.
    #[borrows(list)]
    async fn slice(&self, empty: bool) -> &[u8] {
        if empty {
            return &[];
        }
        pause().await;
        &self.list
    }

    #[borrows(b)]
    async fn boxed(&self, early: bool) -> Result<Box<dyn Fn() -> u64>, Error> {
        if early {
            return Ok(Box::new(|| 1));
        }
        "1".parse::<u64>()?;
        let b = self.b;
        Ok(Box::new(move || b))
    }

    #[borrows(mut list)]
    async fn collect(&mut self) -> Vec<u8> {
        self.list.drain(..).map(|x| x + 1).collect()
    }

    // `impl Trait` in the output.
    #[borrows(list)]
    async fn iter(&self) -> impl Iterator<Item = &u8> {
        pause().await;
        self.list.iter()
    }

    // No output, elided lifetimes in the arguments, a hidden one in a path.
    #[borrows(mut a)]
    #[allow(mismatched_lifetime_syntaxes)]
    async fn add_all(&mut self, xs: &[u64], more: std::slice::Iter<'_, u64>, extra: Option<&u64>) {
        for x in xs.iter().chain(more).chain(extra) {
            pause().await;
            self.a += x;
        }
    }

    #[borrows(b)]
    async fn drops(&self, x: Note<'_>, _: Note<'_>, (y, _z): (Note<'_>, u8), mut _w: Note<'_>) {
        let _local = Note("local", x.1);
        pause().await;
        drop(y);
        _w.0 = "w, renamed";
    }

    // A temporary of the tail expression borrows a parameter.
    #[borrows(b)]
    async fn locked(&self, m: Mutex<u64>) -> u64 {
        *m.lock().unwrap() + self.b
    }

    #[borrows(mut a, b)]
    async fn recursive(&mut self, n: u64) -> u64 {
        if n == 0 {
            return self.b;
        }
        self.a += n;
        Box::pin(self.recursive(n - 1)).await + 1
    }

    #[borrows(mut a)]
    async unsafe fn read(&mut self, p: *const u64) -> u64 {
        unsafe { self.a = *p };
        self.a
    }

    // `!` cannot be named in `impl Future<Output = ..>` on stable Rust.
    #[borrows(b)]
    async fn never(&self) -> ! {
        loop {
            pause().await;
        }
    }

    #[borrows(mut b)]
    async fn pinned<T: Debug, const N: usize>(self: Pin<&mut Self>, items: [T; N]) -> String {
        self.b += N as u64;
        format!("{items:?}")
    }
}

#[test]
fn futures_hold_one_pointer_per_field() {
    // What the same methods hold without the macro: `self` twice.
    async fn plain_one(s: &mut S) -> u64 {
        s.a += 1;
        ready(()).await;
        s.a
    }
    const PTR: usize = size_of::<usize>();
    let mut s = S::default();
    let plain = size_of_val(&plain_one(&mut s));
    let one = size_of_val(&s.one());
    let four = size_of_val(&s.four(1));
    let one_view = partial!(s: S => { let fut = s.one(); size_of_val(&fut) });
    let four_view = partial!(s: S => { let fut = s.four(1); size_of_val(&fut) });
    // An ordinary call adds nothing to a call through a view.
    assert_eq!((one, four), (one_view, four_view));
    assert!(one <= plain, "{one} > {plain}");
    // Three more pointers and `x`.
    assert!(four <= one + 3 * PTR + size_of::<u64>(), "{four}, {one}");
}

#[test]
fn bodies_know_their_type() {
    let mut s = S { b: 5, list: vec![1, 2], ..S::default() };
    assert_eq!(block_on(s.slice(true)), []);
    assert_eq!(block_on(s.slice(false)), [1, 2]);
    assert_eq!(block_on(s.boxed(true)).unwrap()(), 1);
    assert_eq!(block_on(s.boxed(false)).unwrap()(), 5);
    assert_eq!(block_on(s.iter()).count(), 2);
    assert_eq!(block_on(s.collect()), [2, 3]);
    assert_eq!(block_on(s.locked(Mutex::new(2))), 7);
}

#[test]
fn arguments_and_receivers() {
    let mut s = S { b: 5, ..S::default() };
    block_on(s.add_all(&[1, 2], [3].iter(), Some(&4)));
    assert_eq!(s.a, 10);
    assert_eq!(block_on(s.recursive(3)), 8);
    assert_eq!(s.a, 16);
    assert_eq!(block_on(unsafe { s.read(&7) }), 7);
    assert_eq!(block_on(Pin::new(&mut s).pinned(["x", "y"])), r#"["x", "y"]"#);
    assert_eq!(s.b, 7);
}

#[partial_borrows]
struct Remote {
    raw: *mut u8,
    sent: u32,
}
unsafe impl Send for Remote {}
unsafe impl Sync for Remote {}

#[partial_borrows]
impl Remote {
    #[borrows(raw, sent)]
    async fn sent(&self) -> u32 {
        ready(()).await;
        self.sent
    }
}

#[test]
fn a_field_the_body_does_not_use_is_not_in_the_future() {
    fn sendable<F: Future + Send>(fut: F) -> F::Output {
        block_on(fut)
    }
    let remote = Remote { raw: std::ptr::null_mut(), sent: 3 };
    assert_eq!(sendable(remote.sent()), 3);
    assert!(remote.raw.is_null());
}

#[test]
fn never_output() {
    let s = S::default();
    let mut fut = pin!(s.never());
    assert!(matches!(fut.as_mut().poll(&mut Context::from_waker(Waker::noop())), Poll::Pending));
}

#[test]
fn nothing_runs_before_the_first_poll() {
    let mut s = S::default();
    drop(s.one());
    assert_eq!(s.a, 0);
}

#[test]
fn parameters_are_dropped_as_in_an_async_fn() {
    async fn plain(x: Note<'_>, _: Note<'_>, (y, _z): (Note<'_>, u8), mut _w: Note<'_>) {
        let _local = Note("local", x.1);
        pause().await;
        drop(y);
        _w.0 = "w, renamed";
    }
    let s = S::default();
    for polls in 0..3 {
        let (expected, actual) = (RefCell::default(), RefCell::default());
        let poll = |fut: Pin<&mut dyn Future<Output = ()>>, log: &RefCell<Vec<&str>>| {
            let mut fut = fut;
            for _ in 0..polls {
                let _ = fut.as_mut().poll(&mut Context::from_waker(Waker::noop()));
                log.borrow_mut().push("polled");
            }
        };
        {
            let n = |name| Note(name, &expected);
            poll(pin!(plain(n("x"), n("_"), (n("y"), 0), n("w"))), &expected);
        }
        {
            let n = |name| Note(name, &actual);
            poll(pin!(s.drops(n("x"), n("_"), (n("y"), 0), n("w"))), &actual);
        }
        assert_eq!(actual, expected, "after {polls} polls");
        assert!(actual.borrow().len() >= 4);
    }
}
