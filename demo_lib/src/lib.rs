//! A library crate with private fields, to check that `partial!` works from
//! another crate without exposing them.

// The generated code passes this: see `expand_struct.rs`.
#![forbid(unsafe_code)]
#![allow(clippy::len_without_is_empty)]

pub mod vecs {
    use partial_borrows::partial_borrows;

    #[derive(Debug, Default, Clone, PartialEq)]
    pub struct Stats {
        pub reads: usize,
        pub writes: usize,
    }

    #[partial_borrows]
    pub struct MyVec<T> {
        buf: Vec<T>,
        len: usize,
        stats: Stats,
    }

    impl<T> MyVec<T> {
        pub fn new(items: Vec<T>) -> Self {
            let len = items.len();
            Self { buf: items, len, stats: Stats::default() }
        }
    }

    // --- impl block #1 ------------------------------------------------------
    #[partial_borrows]
    impl<T> MyVec<T> {
        #[borrows(mut buf)]
        pub fn first_mut(&mut self) -> Option<&mut T> {
            self.buf.first_mut()
        }

        #[borrows(len)]
        pub fn len(&self) -> usize {
            self.len
        }

        /// Uses a method from the *second* impl block (defined further down).
        #[borrows(mut buf, len, mut stats)]
        pub fn last_mut(&mut self) -> Option<&mut T> {
            self.note_write();
            let n = self.len();
            if n == 0 {
                None
            } else {
                self.buf.get_mut(n - 1)
            }
        }
    }

    // --- impl block #2 ------------------------------------------------------
    #[partial_borrows]
    impl<T> MyVec<T> {
        #[borrows(mut stats)]
        pub fn note_write(&mut self) {
            self.stats.writes += 1;
        }

        #[borrows(stats)]
        pub fn stats(&self) -> &Stats {
            &self.stats
        }

        #[borrows(mut buf, mut len)]
        pub fn push(&mut self, item: T) {
            self.buf.push(item);
            self.len += 1;
        }

        #[borrows(buf)]
        pub fn iter(&self) -> impl Iterator<Item = &T> + '_ {
            self.buf.iter()
        }

        /// Generic method, extra reference argument, macro in the body.
        #[borrows(buf, mut stats)]
        pub fn find<Q: ?Sized>(&mut self, key: &Q) -> Option<&T>
        where
            T: PartialEq<Q>,
        {
            self.stats.reads += 1;
            debug_assert!(self.stats.reads > 0, "reads = {}", self.stats.reads);
            self.buf.iter().find(|x| *x == key)
        }
    }
}

pub mod graph {
    use partial_borrows::partial_borrows;

    pub type NodeId = usize;
    pub type EdgeId = usize;

    #[derive(Debug, Default)]
    pub struct Node {
        pub outputs: Vec<EdgeId>,
        pub inputs: Vec<EdgeId>,
    }

    #[derive(Debug)]
    pub struct Edge {
        pub from: Option<NodeId>,
        pub to: Option<NodeId>,
    }

    #[partial_borrows]
    #[derive(Debug, Default)]
    pub struct Graph {
        nodes: Vec<Node>,
        edges: Vec<Edge>,
        detached: usize,
        /// A public field: other crates may use it through a view as well.
        pub label: String,
        pub(crate) revision: u32,
    }

    #[partial_borrows]
    impl Graph {
        #[borrows(mut nodes)]
        pub fn nodes_mut(&mut self) -> std::slice::IterMut<'_, Node> {
            self.nodes.iter_mut()
        }

        #[borrows(mut edges, mut detached)]
        pub fn detach_node(&mut self, node: &mut Node) {
            for e in node.outputs.drain(..) {
                self.edges[e].from = None;
                self.detached += 1;
            }
            for e in node.inputs.drain(..) {
                self.edges[e].to = None;
                self.detached += 1;
            }
        }

        #[borrows(detached)]
        pub fn detached(&self) -> usize {
            self.detached
        }

        #[borrows(mut revision)]
        pub fn touch(&mut self) -> u32 {
            self.revision += 1;
            self.revision
        }

        /// The classic example: iterate nodes mutably while editing edges.
        /// `#[borrows(*)]`: an ordinary method that takes the whole `self` and
        /// splits it itself. Inside this impl block the type may be called `Self`.
        #[borrows(*)]
        pub fn detach_all(&mut self) {
            partial_borrows::partial!(self: Self => {
                for node in self.nodes_mut() {
                    self.detach_node(node);
                }
                // Direct field access also works inside the defining module.
                assert_eq!(self.detached, self.edges.len() * 2);
            });
        }
    }

    impl Graph {
        pub fn sample() -> Self {
            let mut g = Graph::default();
            g.nodes.push(Node { outputs: vec![0], inputs: vec![] });
            g.nodes.push(Node { outputs: vec![], inputs: vec![0] });
            g.edges.push(Edge { from: Some(0), to: Some(1) });
            g
        }

        pub fn edges(&self) -> &[Edge] {
            &self.edges
        }
    }
}
