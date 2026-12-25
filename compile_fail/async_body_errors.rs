//~ cannot assign to `__self.a.a`, which is behind a `&` reference
//~ cannot borrow `__self.v.v` as mutable more than once at a time
//~ async_body_errors.rs:13:34
//~ async_body_errors.rs:17:9
//~! originates in the attribute macro
//~ aborting due to 2 previous errors
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { a: u64, v: Vec<u8> }
#[partial_borrows]
impl S {
    #[borrows(a)]
    async fn assign(&mut self) { self.a = 1; }
    #[borrows(mut v)]
    async fn twice(&mut self) -> &mut u8 {
        let v = &mut self.v;
        self.v.push(1);
        &mut v[0]
    }
}
fn main() {}
