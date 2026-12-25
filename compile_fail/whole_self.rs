//~ cannot use `self` as a whole
//~ whole_self.rs:10:24
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { a: u8, b: u8 }
fn take(_: &S) {}
#[partial_borrows]
impl S {
    #[borrows(a)]
    fn f(&self) { take(self) }
}
fn main() {}
