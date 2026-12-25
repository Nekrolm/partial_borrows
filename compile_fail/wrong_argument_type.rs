//~ E0308
//~ expected integer, found `&str`
//~ wrong_argument_type.rs:11:51
//~ pub fn push(&mut self, item: T)
//~ aborting due to 1 previous error
//~! originates in
use demo_lib::vecs::MyVec;
use partial_borrows::partial;
fn main() {
    let mut v = MyVec::new(vec![1, 2]);
    partial!(v: demo_lib::vecs::MyVec => { v.push("three"); });
}
