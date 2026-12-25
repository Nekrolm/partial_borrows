//~ E0597
//~ `v` does not live long enough
//~! originates in
use demo_lib::vecs::MyVec;
use partial_borrows::partial;
fn main() {
    let x;
    {
        let mut v = MyVec::new(vec![1, 2]);
        x = partial!(v: demo_lib::vecs::MyVec => v.first_mut());
    }
    drop(x);
}
