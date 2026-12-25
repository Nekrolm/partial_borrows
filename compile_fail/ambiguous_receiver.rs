//~ cannot tell which reference in this receiver type borrows `self`
use partial_borrows::partial_borrows;
use std::pin::Pin;
#[partial_borrows]
struct S { a: u8 }
#[partial_borrows]
impl S {
    #[borrows(a)]
    fn f(self: &Pin<&mut Self>) -> u8 { self.a }
}
fn main() {}
