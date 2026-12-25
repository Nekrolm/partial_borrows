//~ E0596
//~ cannot borrow data in an `Rc` as mutable
//~ mut_field_through_rc.rs:14:12
//~ aborting due to 1 previous error
use partial_borrows::partial_borrows;
use std::rc::Rc;
#[partial_borrows]
struct S { a: u8 }
#[partial_borrows]
impl S {
    #[borrows(a)]
    fn get(self: &mut Rc<Self>) -> u8 { self.a }
    #[borrows(mut a)]
    fn set(self: &mut Rc<Self>, x: u8) { self.a = x }
}
fn main() {}
