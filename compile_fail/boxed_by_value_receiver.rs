//~ method `into_a` takes `self` by value
//~ declare it #[borrows(*)]
//~ boxed_by_value_receiver.rs:11:15
//~ aborting due to 1 previous error
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { a: Vec<u8> }
#[partial_borrows]
impl S {
    #[borrows(mut a)]
    fn into_a(self: Box<Self>) -> Vec<u8> { self.a }
}
fn main() {}
