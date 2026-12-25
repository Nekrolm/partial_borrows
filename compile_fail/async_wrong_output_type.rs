//~ mismatched types
//~ async_wrong_output_type.rs:13:20
//~ return type inferred to be `u8` here
//~ async_wrong_output_type.rs:11:44
//~! originates in the attribute macro
//~ aborting due to 1 previous error
use partial_borrows::partial_borrows;
#[partial_borrows] struct S { a: u8 }
#[partial_borrows]
impl S {
    #[borrows(a)] async fn early(&self) -> u8 {
        if self.a == 0 {
            return "zero";
        }
        self.a
    }
}
fn main() {}
