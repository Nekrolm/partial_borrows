//~ E0308
//~ expected `&MyVec<i32>`, found `&__MyVec__View<
use demo_lib::vecs::MyVec;
use partial_borrows::partial;
fn whole(_: &MyVec<i32>) {}
fn main() {
    let mut v = MyVec::new(vec![1, 2]);
    partial!(v: demo_lib::vecs::MyVec => {
        v.len();
        whole(&v); // inside the block `v` is the view; the object is back after it
    });
}
