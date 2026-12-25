//~ struct `S` has no field `bug`; its fields are: `buf`, `len`
//~ unknown_field_in_borrows.rs:10:19
//~ aborting due to 1 previous error
//~! originates in
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { buf: Vec<u8>, len: usize }
#[partial_borrows]
impl S {
    #[borrows(mut bug, len)]
    fn f(&mut self) -> usize { self.len }
}
fn main() {}
