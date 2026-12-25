//~ E0594
//~ cannot assign to `__self.a.a`, which is behind a `&` reference
//~ mutate_shared_field.rs:12:23
//~! help:
//~! originates in
use partial_borrows::partial_borrows;
#[partial_borrows]
struct S { a: u8 }
#[partial_borrows]
impl S {
    #[borrows(a)]
    fn f(&mut self) { self.a = 1 }
}
fn main() {}
