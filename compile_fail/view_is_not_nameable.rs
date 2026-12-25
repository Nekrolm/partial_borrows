//~ E0425
use demo_lib::vecs::MyVec;
use partial_borrows::partial;
fn main() {
    let mut v = MyVec::new(vec![1, 2]);
    partial!(v: demo_lib::vecs::MyVec => {
        let _ = &__partial_view_v; // the hidden view variable is hygienic
    });
}
