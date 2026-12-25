//~ E0609
//~ no field `lem` on type `demo_lib::vecs::__MyVec__View<
//~ unknown_field_on_view.rs:8:54
use demo_lib::vecs::MyVec;
use partial_borrows::partial;
fn main() {
    let mut v = MyVec::new(vec![1, 2]);
    partial!(v: demo_lib::vecs::MyVec => { let _ = v.lem; });
}
