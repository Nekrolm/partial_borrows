//~ method `detach_all` is declared #[borrows(*)]
use demo_lib::graph::Graph;
use partial_borrows::partial;
fn main() {
    let mut g = Graph::sample();
    partial!(g: demo_lib::graph::Graph => { g.detach_all(); });
}
