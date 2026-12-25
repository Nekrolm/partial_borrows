//~ E0594
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { a: u8 }
#[partial_borrows]
impl S {
    #[borrows(a)]
    fn f(&mut self) { self.a = 1 }
}
fn main() {}
