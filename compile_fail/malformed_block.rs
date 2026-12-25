//~ expected a type path without generic arguments
//~ malformed_block.rs:6:39
use demo_lib::vecs::MyVec;
fn main() {
    let mut v = MyVec::new(vec![1, 2]);
    partial_borrows::partial!(v: MyVec<i32> => { v.len(); });
}
