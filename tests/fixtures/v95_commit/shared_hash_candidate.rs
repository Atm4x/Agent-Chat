#[derive(Default)]
pub(in crate::runtime) struct PreviousIndex {
    positions: HashMap<NodeId, usize>,
    ready: bool,
}

impl PreviousIndex {
    pub(in crate::runtime) fn begin(&mut self) {
        self.ready = false;
    }

    #[inline]
    pub(in crate::runtime) fn lookup(&mut self, old: &[super::Node], id: NodeId) -> Option<usize> {
        if !self.ready {
            self.positions.clear();
            self.positions.reserve(old.len());
            self.positions.extend(old.iter().enumerate().map(|(i, n)| (n.id, i)));
            self.ready = true;
        }
        let at = self.positions.get(&id).copied();
        debug_assert!(at.is_none_or(|i| old.get(i).is_some_and(|n| n.id == id)));
        at
    }

    pub(in crate::runtime) fn rest(&mut self) {
        *self = Self::default();
    }
}
