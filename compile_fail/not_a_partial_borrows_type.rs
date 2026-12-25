//~ E0599
//~ no method named `__as_partial_view` found for struct `Vec<
//~ not_a_partial_borrows_type.rs:7:14
use partial_borrows::partial;
fn main() {
    let mut v = vec![1, 2];
    partial!(v: demo_lib::vecs::MyVec => { v.len(); });
}
