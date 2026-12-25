//~ E0423
use demo_lib::vecs::*;
fn main() {
    let _h = __MyVec__f_buf(std::marker::PhantomData::<fn() -> MyVec<i32>>, vec![1]);
}
