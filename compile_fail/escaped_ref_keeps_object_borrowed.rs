//~ E0502
use demo_lib::vecs::MyVec;
use partial_borrows::partial;
fn main() {
    let mut v = MyVec::new(vec![1, 2]);
    let x = partial!(v: demo_lib::vecs::MyVec => v.first_mut());
    let n = v.len(); // ordinary call: needs the whole `v`, which `x` still borrows
    drop((x, n));
}
