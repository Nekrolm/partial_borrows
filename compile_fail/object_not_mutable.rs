//~ E0596
//~ cannot borrow `v` as mutable, as it is not declared as mutable
//~ object_not_mutable.rs:9:14
//~! originates in
use demo_lib::vecs::MyVec;
use partial_borrows::partial;
fn main() {
    let v = MyVec::new(vec![1, 2]);
    partial!(v: demo_lib::vecs::MyVec => { v.len(); });
}
