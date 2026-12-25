//! Shapes of structs and methods that the hand-written parser must cope with.
#![deny(warnings)]
#![allow(clippy::type_complexity)]

use partial_borrows::{partial, partial_borrows};
use std::collections::HashMap;
use std::fmt::Debug;
use std::marker::PhantomData;

// Lifetime + bounded type + const generic + default + where clause + `Self` in a field type.
#[partial_borrows]
struct Table<'k, V: Debug, const N: usize = 4>
where
    V: Clone,
{
    index: HashMap<&'k str, usize>,
    slots: [Option<V>; N],
    log: Vec<String>,
    next: Option<Box<Self>>,
}

#[partial_borrows]
impl<'k, V: Debug + Clone, const N: usize> Table<'k, V, N> {
    #[borrows(index)]
    fn slot_of(&self, key: &str) -> Option<usize> {
        self.index.get(key).copied()
    }

    // Explicit receiver lifetime; the elided `&HashMap` must get the same lifetime.
    #[allow(mismatched_lifetime_syntaxes)]
    #[borrows(mut slots, index)]
    fn entry<'s>(&'s mut self, key: &str) -> (Option<&'s mut V>, &HashMap<&'k str, usize>) {
        let v = match self.slot_of(key) {
            Some(i) => self.slots[i].as_mut(),
            None => None,
        };
        (v, &self.index)
    }

    #[borrows(mut log)]
    fn log(&mut self, msg: impl Into<String>) -> &mut Vec<String> {
        self.log.push(msg.into());
        &mut self.log
    }

    // A callback type in the return position keeps its own elision scope.
    #[borrows(slots)]
    fn mapper(&self) -> (&[Option<V>; N], fn(&V) -> &V) {
        (&self.slots, |v| v)
    }

    #[borrows(mut next)]
    fn next_mut(&mut self) -> Option<&mut Self> {
        self.next.as_deref_mut()
    }

    #[borrows()]
    fn capacity(&self) -> usize {
        N
    }
}

fn table() -> Table<'static, String, 2> {
    Table {
        index: HashMap::from([("a", 0), ("b", 1)]),
        slots: [Some("x".to_string()), None],
        log: Vec::new(),
        next: None,
    }
}

#[test]
fn generics_lifetimes_and_const_params() {
    let mut t = table();
    partial!(t: Table => {
        let (slot, index) = t.entry("a");       // mut slots + index
        let log = t.log(format!("{} keys", index.len())); // mut log, while both are alive
        slot.unwrap().push('!');
        log.push("done".into());
        assert_eq!(t.capacity(), 2);
        assert!(t.next_mut().is_none());
        let (slots, id) = t.mapper();
        assert_eq!(slots[0].as_ref().map(id).unwrap(), "x!");
        // Direct field access through the view, read and write.
        t.log.clear();
        assert_eq!(t.index.len() + t.log.len(), 2);
    });
    assert_eq!(t.slots[0].as_deref(), Some("x!"));
}

#[test]
fn ranges_closures_and_nested_fields() {
    struct Wrapper {
        t: Table<'static, String, 2>,
    }
    let mut w = Wrapper { t: table() };
    let mut seen = Vec::new();
    partial!(t = &mut w.t: Table => {
        for i in 0..t.capacity() {
            seen.push(i);
        }
        let mut record = |m: &str| t.log(m).len();
        assert_eq!(record("one"), 1);
        assert_eq!(record("two"), 2);
    });
    // `w.t.capacity()` here is an ordinary call: `t` is a field of `w`, not a view.
    assert_eq!(seen.len(), w.t.capacity());
    assert_eq!(w.t.log, ["one", "two"]);
}

#[test]
fn struct_declared_inside_a_function() {
    #[partial_borrows]
    struct Counter {
        hits: u32,
        names: Vec<&'static str>,
    }
    #[partial_borrows]
    impl Counter {
        #[borrows(mut hits)]
        fn hit(&mut self) -> u32 {
            self.hits += 1;
            self.hits
        }
        #[borrows(names)]
        fn names(&self) -> std::slice::Iter<'_, &'static str> {
            self.names.iter()
        }

        // `Self` in `partial!`: in a whole-self method, ...
        #[borrows(*)]
        fn hit_per_name(&mut self) -> u32 {
            partial!(self: Self => {
                for _ in self.names() {
                    self.hit();
                }
                self.hits
            })
        }
        // ... in a function without a receiver, with two values, ...
        fn sync<'a>(a: &'a mut Self, b: &'a mut Self) -> (&'a mut u32, &'a mut u32) {
            partial!(a: Self, b: Self => {
                while a.hit() < b.names().len() as u32 {}
                (&mut a.hits, &mut b.hits)
            })
        }
        // ... and for another value inside a field-borrowing method.
        #[borrows(mut hits)]
        fn hit_both(&mut self, other: &mut Self) -> u32 {
            self.hit() + partial!(other: Self => other.hit())
        }
    }
    let mut c = Counter { hits: 0, names: vec!["a", "b"] };
    partial!(c: Counter => {
        for _ in c.names() {
            c.hit();
        }
    });
    assert_eq!(c.hit(), 3);
    assert_eq!(c.hit_per_name(), 5);

    let mut d = Counter { hits: 0, names: vec!["x"; 7] };
    let (a_hits, d_hits) = Counter::sync(&mut c, &mut d);
    assert_eq!((*a_hits, *d_hits), (7, 0));
    assert_eq!(c.hit_both(&mut d), 8 + 1);
}

// Qualifiers on methods, a turbofish with nested brackets, arguments with
// `<` and `>` in them, and a method that awaits.
#[test]
fn qualified_methods_and_turbofish() {
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    #[partial_borrows]
    struct Cell {
        value: u32,
        log: Vec<String>,
    }
    #[partial_borrows]
    impl Cell {
        #[borrows(value)]
        const fn get(&self) -> u32 {
            self.value
        }
        #[borrows(mut value)]
        const fn set(&mut self, value: u32) -> &mut u32 {
            self.value = value;
            &mut self.value
        }
        /// # Safety
        /// None needed: it only shows that `unsafe fn` is passed through.
        #[borrows(mut log)]
        unsafe fn note(&mut self, msg: &str) {
            self.log.push(msg.to_string());
        }
        #[borrows(mut log, value)]
        async fn record(&mut self, extra: impl Future<Output = u32>) -> usize {
            let extra = extra.await;
            self.log.push(format!("{}", self.get() + extra));
            self.log.len()
        }
        #[borrows(mut log)]
        fn convert<A: Into<B>, B: ToString>(&mut self, a: A, keep: bool, also: bool) -> Option<&String> {
            if keep && also {
                let b: B = a.into();
                self.log.push(b.to_string());
            }
            self.log.last()
        }
    }

    let mut c = Cell { value: 1, log: Vec::new() };
    partial!(c: Cell => {
        let value = c.set(5);                           // mut value
        unsafe { c.note("set") };                       // mut log
        *value += 1;
        let (a, b) = (1, 2);
        let last = c.convert::<Box<u8>, Box<u8>>(Box::new(7), a > b, b > a);
        assert_eq!(last.map(String::as_str), Some("set"));
        let last = c.convert::<u8, u64>(7, a < b, b > a);
        assert_eq!(last.map(String::as_str), Some("7"));
    });
    let n = {
        let mut fut = pin!(async {
            partial!(c: Cell => {
                let value = c.get();
                c.record(async move { value }).await
            })
        });
        match fut.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(n) => n,
            Poll::Pending => unreachable!(),
        }
    };
    assert_eq!((n, c.log.last().unwrap().as_str()), (3, "12"));
    // The helper of a `const fn` method is a `const fn` as well.
    const fn bump(witness: PhantomData<fn() -> Cell>, value: &mut __Cell__f_value) -> u32 {
        *Cell::__partial_set(witness, 5, value) += 1;
        Cell::__partial_get(witness, value)
    }
    assert_eq!(bump(PhantomData, c.__as_partial_view().value), 6);
}
