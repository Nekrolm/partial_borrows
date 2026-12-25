//~ E0616
//~ field `len` of struct `Vec` is private
use demo_lib::vecs::MyVec;
use partial_borrows::partial;
fn main() {
    let mut v = MyVec::new(vec![1, 2]);
    partial!(v: demo_lib::vecs::MyVec => {
        let v = vec![1u8];
        // Rewritten as a call on a view, but `v` is no longer one: an error,
        // not a silent call of `MyVec::len` on the outer object.
        v.len();
    });
}
