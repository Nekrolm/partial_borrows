//! Uses `demo_lib` from another crate: fields of `MyVec` are private here.
#![forbid(unsafe_code)]

use demo_lib::graph::Graph;
use demo_lib::vecs::MyVec;
use partial_borrows::partial;

fn main() {
    // The example from the original question.
    let mut v = MyVec::new(vec![1, 2, 3]);
    partial!(v: demo_lib::vecs::MyVec => {
        let x = v.first_mut();
        let n = v.len(); // `first_mut` holds `buf`, `len` only needs `len`
        if let Some(x) = x {
            *x += n as i32;
        }
    });
    // Outside `partial!` these are ordinary methods with ordinary borrows.
    assert_eq!(v.len(), 3);
    assert_eq!(v.first_mut(), Some(&mut 4));

    // References may leave the block: two disjoint borrows of one object.
    let (first, stats) = partial!(v: demo_lib::vecs::MyVec => (v.first_mut(), v.stats()));
    *first.unwrap() += stats.writes as i32 + 1;
    assert_eq!(v.first_mut(), Some(&mut 5));

    let mut g = Graph::sample();
    g.detach_all();
    assert!(g.edges().iter().all(|e| e.from.is_none() && e.to.is_none()));

    println!("ok");
}

#[cfg(test)]
mod tests {
    use demo_lib::vecs::{MyVec, Stats};
    use partial_borrows::partial;

    #[test]
    fn disjoint_fields_across_impl_blocks() {
        let mut v = MyVec::new(vec![10, 20, 30]);
        partial!(v: demo_lib::vecs::MyVec => {
            let first = v.first_mut().unwrap(); // mut buf
            let stats = v.stats();               // stats (shared), other impl block
            let n = v.len();                     // len
            *first += n + stats.writes;
        });
        assert_eq!(v.first_mut(), Some(&mut 13));
    }

    #[test]
    fn nested_calls_between_impl_blocks() {
        let mut v = MyVec::new(vec![1, 2, 3]);
        partial!(v: demo_lib::vecs::MyVec => {
            *v.last_mut().unwrap() = 9; // calls note_write() and len() inside
            assert_eq!(v.stats(), &Stats { reads: 0, writes: 1 });
        });
        assert_eq!(v.iter().copied().collect::<Vec<_>>(), [1, 2, 9]);
    }

    #[test]
    fn two_shared_borrows_and_arguments() {
        let mut v = MyVec::new(vec!["a".to_string(), "b".to_string()]);
        partial!(v: demo_lib::vecs::MyVec => {
            let it = v.iter();                  // buf (shared)
            let hit = v.find::<str>("b");       // buf (shared) + mut stats, turbofish
            assert_eq!(it.count(), 2);
            assert_eq!(hit.map(String::as_str), Some("b"));
            // Arguments are rewritten too.
            v.push(format!("len={}", v.len()));
        });
        assert_eq!(v.len(), 3);
        assert_eq!(v.stats().reads, 1);
    }

    #[test]
    fn works_through_a_mut_reference_and_with_two_values() {
        fn bump(a: &mut MyVec<u8>, b: &mut MyVec<u8>) -> usize {
            partial!(a: demo_lib::vecs::MyVec, b: demo_lib::vecs::MyVec => {
                let x = a.first_mut().unwrap();
                let y = b.first_mut().unwrap();
                std::mem::swap(x, y);
                a.len() + b.len()
            })
        }
        let (mut a, mut b) = (MyVec::new(vec![1]), MyVec::new(vec![2, 3]));
        assert_eq!(bump(&mut a, &mut b), 3);
        assert_eq!((a.first_mut(), b.first_mut()), (Some(&mut 2), Some(&mut 1)));
    }

    #[test]
    fn references_leave_the_block() {
        // From a function: the result borrows `v` for the caller's lifetime.
        fn first_and_stats(v: &mut MyVec<i32>) -> (Option<&mut i32>, &Stats, usize) {
            partial!(v: demo_lib::vecs::MyVec => {
                let n = v.len();
                let first = v.first_mut();
                (first, v.stats(), n)
            })
        }
        let mut v = MyVec::new(vec![1, 2, 3]);
        let (first, stats, n) = first_and_stats(&mut v);
        *first.unwrap() += n as i32 + stats.reads as i32;

        // From a block in the middle of a function, kept alive across statements.
        let last = partial!(v: demo_lib::vecs::MyVec => v.last_mut());
        *last.unwrap() *= 2;
        assert_eq!(v.iter().copied().collect::<Vec<_>>(), [4, 2, 6]);
    }

    #[test]
    fn methods_stay_ordinary_methods() {
        let mut v = MyVec::new(vec![1, 2, 3]);
        // No `partial!`: plain calls, each borrowing the whole `v`.
        let n = v.len();
        *v.first_mut().unwrap() += n as i32;
        v.push(7);
        assert_eq!(v.find(&7), Some(&7));
        assert_eq!((v.len(), v.stats().reads), (4, 1));
        // (That `let x = v.first_mut(); v.len(); use(x)` is still rejected here
        // is checked in compile_fail/plain_call_borrows_whole_self.rs.)
    }

    #[test]
    fn public_fields_are_public_through_a_view() {
        let mut g = demo_lib::graph::Graph::sample();
        let label = partial!(g: demo_lib::graph::Graph => {
            let nodes = g.nodes_mut();      // mut nodes
            g.label.push_str("nodes: ");    // `label` is `pub`, so this crate may touch it
            g.label.push_str(&nodes.count().to_string());
            g.touch();                      // mut revision, a `pub(crate)` field of the library
            &g.label
        });
        assert_eq!(label, "nodes: 2");
        // (That private and `pub(crate)` fields stay out of reach is checked in
        // compile_fail/private_field_from_other_crate.rs and
        // compile_fail/crate_field_from_other_crate.rs.)
    }

    #[test]
    fn struct_parameters_are_inferred_before_the_arguments() {
        // `T` comes from `v`, as with a receiver, so the argument coerces to it.
        let mut v: MyVec<Box<dyn std::fmt::Debug>> = MyVec::new(Vec::new());
        partial!(v: demo_lib::vecs::MyVec => {
            v.push(Box::new(1));
            v.push(Box::new("two"));
            assert_eq!(v.len(), 2);
        });
        assert_eq!(format!("{:?}", v.iter().collect::<Vec<_>>()), r#"[1, "two"]"#);
    }

    #[test]
    fn carriers_can_be_imported_instead_of_writing_the_path() {
        use demo_lib::vecs::*;
        let mut v = MyVec::new(vec![1.5]);
        partial!(v: MyVec => {
            let x = v.first_mut().unwrap();
            *x *= v.len() as f64 + 1.0;
        });
        assert_eq!(v.first_mut(), Some(&mut 3.0));
    }
}
