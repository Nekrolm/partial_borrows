//~ E0433
//~ cannot find `__MyVec__borrows_of_new` in `vecs`
//~ unannotated_method.rs:8:46
use demo_lib::vecs::MyVec;
use partial_borrows::partial;
fn main() {
    let mut v = MyVec::new(vec![1, 2]);
    partial!(v: demo_lib::vecs::MyVec => { v.new(vec![]); });
}
