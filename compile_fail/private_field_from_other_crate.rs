//~ E0616
//~ field `buf` of struct `demo_lib::vecs::__MyVec__f_buf` is private
//~ private_field_from_other_crate.rs:10:11
//~! originates in
use demo_lib::vecs::MyVec;
use partial_borrows::partial;
fn main() {
    let mut v = MyVec::new(vec![1, 2]);
    partial!(v: demo_lib::vecs::MyVec => {
        v.buf.push(3);
    });
}
