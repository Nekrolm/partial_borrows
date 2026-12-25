//~ E0616
//~ field `revision` of struct `demo_lib::graph::__Graph__f_revision` is private
//~! originates in
use demo_lib::graph::Graph;
use partial_borrows::partial;
fn main() {
    let mut g = Graph::sample();
    partial!(g: demo_lib::graph::Graph => {
        g.label.clear(); // `pub`: fine
        g.revision += 1; // `pub(crate)` in demo_lib
    });
}
