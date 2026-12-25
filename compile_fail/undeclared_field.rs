//~ field `b` is not listed in #[borrows(..)]
//~ undeclared_field.rs:9:39
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { a: u8, b: u8 }
#[partial_borrows]
impl S {
    #[borrows(a)]
    fn f(&self) -> u8 { self.a + self.b }
}
fn main() {}
