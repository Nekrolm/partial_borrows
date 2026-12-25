//~ `*mut u8` cannot be sent between threads safely
//~ async_future_with_listed_field.rs:21:14
//~ aborting due to 1 previous error
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { raw: *mut u8, n: u8 }
// The struct is `Send` by its own word, the field is not.
unsafe impl Send for S {}
#[partial_borrows]
impl S {
    #[borrows(mut n)]
    async fn n(&mut self) -> u8 { self.n }
    // The future holds a handle to `raw`, which the body uses, not the struct.
    #[borrows(mut raw)]
    async fn raw(&mut self) -> bool { self.raw.is_null() }
}
fn sendable<F: Send>(_: F) {}
fn main() {
    let mut s = S { raw: std::ptr::null_mut(), n: 0 };
    sendable(s.n());
    sendable(s.raw());
}
