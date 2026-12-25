//~ E0499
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
