//~ `Self` is understood only inside a #[partial_borrows] impl block
use partial_borrows::{partial, partial_borrows};
#[partial_borrows]
struct S { a: u8 }
#[partial_borrows]
impl S {
    #[borrows(mut a)]
    fn bump(&mut self) { self.a += 1 }
}
impl S {
    fn twice(&mut self) {
        partial!(self: Self => { self.bump(); self.bump(); });
    }
}
fn main() {}
