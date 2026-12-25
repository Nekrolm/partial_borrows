//~ method `g` borrows `mut b`, `c`, which `f` does not have: it declares #[borrows(mut a, b)]
//~ aborting due to 1 previous error
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { a: u8, b: u8, c: u8 }
#[partial_borrows]
impl S {
    #[borrows(a, mut b, c)]
    fn g(&mut self) { self.b += self.a + self.c }
    #[borrows(mut a, b)]
    fn f(&mut self) { self.g() }
}
fn main() {}
