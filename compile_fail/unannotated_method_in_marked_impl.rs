//~ method `g` needs #[borrows(..)]
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { a: u8 }
#[partial_borrows]
impl S {
    fn new() -> Self { S { a: 0 } } // no receiver: fine
    #[borrows(a)]
    fn f(&self) -> u8 { self.a }
    fn g(&self) -> u8 { self.a }
}
fn main() {}
