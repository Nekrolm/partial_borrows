//~ method `reset` is declared #[borrows(*)]
//~ nested_whole_self_method.rs:13:23
//~ aborting due to 1 previous error
//~! originates in
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { a: u8, b: u8 }
#[partial_borrows]
impl S {
    #[borrows(*)]
    fn reset(&mut self) { *self = S { a: 0, b: 0 } }
    #[borrows(mut a)]
    fn f(&mut self) { self.reset() }
}
fn main() {}
