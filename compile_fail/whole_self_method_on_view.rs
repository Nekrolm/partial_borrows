//~ method `detach_all` is declared #[borrows(*)]
//~ whole_self_method_on_view.rs:8:45
//~! originates in
use demo_lib::graph::Graph;
use partial_borrows::partial;
fn main() {
    let mut g = Graph::sample();
    partial!(g: demo_lib::graph::Graph => { g.detach_all(); });
}
