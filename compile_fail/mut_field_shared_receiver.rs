//~ requires a `&mut self` receiver
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { a: u8 }
#[partial_borrows]
impl S {
    #[borrows(mut a)]
    fn f(&self) {}
}
fn main() {}
