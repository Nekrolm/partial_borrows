//~ E0502
use demo_lib::vecs::MyVec;
fn main() {
    // The code from the original question, without `partial!`: ordinary rules.
    let mut v = MyVec::new(vec![1, 2]);
    let x = v.first_mut();
    let n = v.len();
    drop((x, n));
}
