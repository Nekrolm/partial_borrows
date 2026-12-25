//~ method `push` takes 1 argument but 2 were supplied
//~ wrong_argument_count.rs:9:50
//~ aborting due to 1 previous error
//~! originates in
use demo_lib::vecs::MyVec;
use partial_borrows::partial;
fn main() {
    let mut v = MyVec::new(vec![1, 2]);
    partial!(v: demo_lib::vecs::MyVec => { v.push(3, 4); });
}
