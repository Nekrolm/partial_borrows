//~ method `g` needs #[borrows(..)]
//~ `*` stands for the whole `self`
//~ field listed twice in #[borrows]
//~ aborting due to 3 previous errors
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { a: u8 }
#[partial_borrows]
impl S {
    fn g(&self) -> u8 { self.a }
    #[borrows(*, a)]
    fn h(&self) {}
    #[borrows(a, a)]
    fn k(&self) {}
    // A good method next to the bad ones still gets its helper.
    #[borrows(mut a)]
    fn ok(&mut self) { self.a += 1 }
}
fn main() {
    let mut s = S { a: 0 };
    partial_borrows::partial!(s: S => { s.ok(); });
}
