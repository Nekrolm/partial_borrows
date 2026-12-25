//~ usage of an `unsafe` block
//~ forbid_unsafe_still_catches_own.rs:17:5
//~ aborting due to 1 previous error
#![forbid(unsafe_code)]
use partial_borrows::{partial, partial_borrows};
#[partial_borrows]
struct S { a: u8 }
#[partial_borrows]
impl S {
    #[borrows(mut a)]
    fn a_mut(&mut self) -> &mut u8 { &mut self.a }
}
fn main() {
    // The generated casts are not what `forbid(unsafe_code)` is about...
    let mut s = S { a: 1 };
    partial!(s: S => *s.a_mut() += 1);
    unsafe { std::hint::unreachable_unchecked() } // ...this is.
}
