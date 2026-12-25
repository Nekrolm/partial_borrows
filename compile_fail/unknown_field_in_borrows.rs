//~ E0609
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { buf: Vec<u8>, len: usize }
#[partial_borrows]
impl S {
    #[borrows(mut bug, len)]
    fn f(&mut self) -> usize { self.len }
}
fn main() {}
