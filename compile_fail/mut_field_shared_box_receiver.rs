//~ requires a `&mut self` receiver
//~ mut_field_shared_box_receiver.rs:8:19
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { a: u8 }
#[partial_borrows]
impl S {
    #[borrows(mut a)]
    fn f(self: &Box<Self>) {}
}
fn main() {}
