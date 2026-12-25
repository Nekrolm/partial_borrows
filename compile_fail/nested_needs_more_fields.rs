//~ __S__NotBorrowed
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
