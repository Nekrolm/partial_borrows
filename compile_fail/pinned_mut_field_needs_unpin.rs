//~ E0277
//~ `PhantomPinned` cannot be unpinned
//~ pinned_mut_field_needs_unpin.rs:17:12
//~ aborting due to 1 previous error
use partial_borrows::partial_borrows;
use std::marker::PhantomPinned;
use std::pin::Pin;
#[partial_borrows]
struct S { a: u8, _pin: PhantomPinned }
#[partial_borrows]
impl S {
    // A `mut` field out of a `Pin` takes `Self: Unpin`, as `self.a = x` does
    // in an ordinary method. (A shared field does not: see `get`.)
    #[borrows(a)]
    fn get(self: Pin<&mut Self>) -> u8 { self.a }
    #[borrows(mut a)]
    fn set(self: Pin<&mut Self>, x: u8) { self.a = x }
}
fn main() {}
