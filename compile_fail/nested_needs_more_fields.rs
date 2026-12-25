//~ method `g` borrows `mut b`, which `f` does not have: it declares #[borrows(a)]
//~ nested_needs_more_fields.rs:13:23
//~ aborting due to 1 previous error
//~! originates in
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { a: u8, b: u8 }
#[partial_borrows]
impl S {
    #[borrows(mut b)]
    fn g(&mut self) { self.b += 1 }
    #[borrows(a)]
    fn f(&mut self) { self.g() }
}
fn main() {}
