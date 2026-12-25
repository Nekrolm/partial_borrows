//~ cannot find macro `__MyVec__borrows_of_len` in this scope
//~ short_name_without_carriers.rs:9:30
use demo_lib::vecs::MyVec;
use partial_borrows::partial;
fn main() {
    let mut v = MyVec::new(vec![1, 2]);
    // `use demo_lib::vecs::MyVec` brings the type but not the carriers of its
    // methods: write the path here, or `use demo_lib::vecs::*`.
    partial!(v: MyVec => { v.len(); });
}
