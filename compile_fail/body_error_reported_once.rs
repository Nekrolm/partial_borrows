//~ E0502
//~ cannot borrow `__self.a.a` as mutable because it is also borrowed as immutable
//~ body_error_reported_once.rs:15:9
//~ aborting due to 1 previous error
//~! originates in
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { a: Vec<u8>, b: u8 }
#[partial_borrows]
impl S {
    // The body is compiled once, in the helper: the method only calls it.
    #[borrows(mut a, b)]
    fn f(&mut self) {
        let first = &self.a[0];
        self.a.push(1);
        let _ = (first, self.b);
    }
}
fn main() {}
