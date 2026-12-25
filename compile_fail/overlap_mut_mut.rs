//~ E0499
//~ cannot borrow `*v.buf` as mutable more than once at a time
//~ overlap_mut_mut.rs:11:17
//~! originates in
use demo_lib::vecs::MyVec;
use partial_borrows::partial;
fn main() {
    let mut v = MyVec::new(vec![1, 2]);
    partial!(v: demo_lib::vecs::MyVec => {
        let x = v.first_mut();
        let y = v.first_mut();
        drop((x, y));
    });
}
