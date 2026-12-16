#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Handle {
    slot: u32,
    generation: u32,
}
#[derive(Default)]
struct Page {
    rows: Vec<PaintRec>,
    generation: u32,
    mark: u64,
    active: bool,
}
#[derive(Default)]
struct PageArena {
    pages: Vec<Page>,
    free: Vec<u32>,
    stamp: u64,
    dirs: Vec<Vec<ArenaSpan>>,
}
impl PageArena {
    fn alloc(&mut self) -> Handle {
        let slot = if let Some(slot) = self.free.pop() {
            slot
        } else {
            let slot = u32::try_from(self.pages.len()).unwrap();
            self.pages.push(Page::default());
            slot
        };
        let p = &mut self.pages[slot as usize];
        assert!(!p.active && p.rows.is_empty());
        p.generation = p.generation.checked_add(1).unwrap();
        p.active = true;
        p.rows.reserve_exact(PAGE);
        Handle {
            slot,
            generation: p.generation,
        }
    }
    fn try_page(&self, h: Handle) -> Option<&Page> {
        self.pages
            .get(h.slot as usize)
            .filter(|p| p.active && p.generation == h.generation)
    }
    fn page(&self, h: Handle) -> &Page {
        self.try_page(h).expect("stale page handle")
    }
    fn page_mut(&mut self, h: Handle) -> &mut Page {
        let p = &mut self.pages[h.slot as usize];
        assert!(p.active && p.generation == h.generation);
        p
    }
    fn trace(&mut self, frames: &[&ArenaFrame]) {
        self.stamp = self.stamp.checked_add(1).unwrap();
        let stamp = self.stamp;
        for f in frames {
            assert!(f.tail.is_none());
            for s in &f.spans {
                self.page_mut(s.page).mark = stamp;
            }
        }
        for (i, p) in self.pages.iter_mut().enumerate() {
            if p.active && p.mark != stamp {
                p.rows.clear();
                p.active = false;
                self.free.push(i as u32);
            }
        }
    }
    fn take_dir(&mut self) -> Vec<ArenaSpan> {
        self.dirs.pop().unwrap_or_default()
    }
    fn recycle(&mut self, mut frame: ArenaFrame) {
        assert!(frame.tail.is_none());
        frame.spans.clear();
        if self.dirs.len() < 2 {
            self.dirs.push(frame.spans);
        }
    }
    fn rest(&mut self) {
        for p in &mut self.pages {
            if !p.active {
                p.rows = Vec::new();
            }
        }
        self.dirs.clear();
    }
    fn memory(&self) -> (usize, usize, usize) {
        let live = self
            .pages
            .iter()
            .filter(|p| p.active)
            .map(|p| p.rows.len() * std::mem::size_of::<PaintRec>())
            .sum();
        let cap = self
            .pages
            .iter()
            .map(|p| p.rows.capacity() * std::mem::size_of::<PaintRec>())
            .sum();
        (self.pages.len(), live, cap)
    }
}
#[derive(Clone, Copy)]
struct ArenaSpan {
    start: u32,
    page: Handle,
    offset: u16,
    len: u16,
    delta: PackedDelta,
}
#[derive(Default)]
struct ArenaFrame {
    spans: Vec<ArenaSpan>,
    tail: Option<Handle>,
    tail_len: usize,
    len: usize,
    cursor: Cell<usize>,
}
impl ArenaFrame {
    fn new(a: &mut PageArena) -> Self {
        Self {
            spans: a.take_dir(),
            ..Self::default()
        }
    }
    fn count(&self) -> usize {
        self.len + self.tail_len
    }
    fn publish(&mut self, mut s: ArenaSpan) {
        s.start = u32::try_from(self.len).unwrap();
        self.len += s.len as usize;
        assert!(self.len <= u32::MAX as usize);
        if let Some(last) = self.spans.last_mut()
            && last.page == s.page
            && last.offset + last.len == s.offset
            && last.delta == s.delta
        {
            last.len += s.len;
        } else {
            self.spans.push(s);
        }
    }
    fn finish(&mut self) {
        if let Some(page) = self.tail.take() {
            let len = self.tail_len;
            self.tail_len = 0;
            self.publish(ArenaSpan {
                start: 0,
                page,
                offset: 0,
                len: len as u16,
                delta: [0; 9],
            });
        }
    }
    fn push_row(&mut self, a: &mut PageArena, p: PaintRec) {
        let h = *self.tail.get_or_insert_with(|| a.alloc());
        a.page_mut(h).rows.push(p);
        self.tail_len += 1;
        if self.tail_len == PAGE {
            self.finish();
        }
    }
    fn fresh(&mut self, a: &mut PageArena, rows: Vec<PaintRec>) {
        for p in rows {
            self.push_row(a, p);
        }
    }
    fn locate(&self, i: usize) -> usize {
        assert!(i < self.len);
        let old = self.cursor.get();
        if let Some(s) = self.spans.get(old)
            && i >= s.start as usize
            && i < s.start as usize + s.len as usize
        {
            return old;
        }
        if let Some(s) = self.spans.get(old + 1)
            && i >= s.start as usize
            && i < s.start as usize + s.len as usize
        {
            self.cursor.set(old + 1);
            return old + 1;
        }
        let next = self.spans.partition_point(|s| s.start as usize <= i) - 1;
        self.cursor.set(next);
        next
    }
    fn get(&self, a: &PageArena, i: usize) -> PaintRec {
        if i >= self.len {
            return a.page(self.tail.unwrap()).rows[i - self.len];
        }
        let s = &self.spans[self.locate(i)];
        rebase_compact(
            a.page(s.page).rows[s.offset as usize + i - s.start as usize],
            s.delta,
        )
    }
    fn copy(&mut self, a: &mut PageArena, prev: &Self, old: usize, len: usize, d: Delta) {
        if len == 0 {
            return;
        }
        assert!(prev.tail.is_none() && old + len <= prev.len);
        let d = d.map(|v| v as u32);
        let mut i = old;
        let mut si = prev.locate(i);
        while i < old + len {
            let s = prev.spans[si];
            let n = (old + len).min(s.start as usize + s.len as usize) - i;
            let off = s.offset as usize + i - s.start as usize;
            let combined = std::array::from_fn(|j| s.delta[j].wrapping_add(d[j]));
            if n >= MIN_SHARE {
                self.finish();
                self.publish(ArenaSpan {
                    start: 0,
                    page: s.page,
                    offset: off as u16,
                    len: n as u16,
                    delta: combined,
                });
            } else {
                for at in off..off + n {
                    let p = rebase_compact(a.page(s.page).rows[at], combined);
                    self.push_row(a, p);
                }
            }
            i += n;
            si += 1;
        }
    }
    fn scan(&self, a: &PageArena) -> u64 {
        let mut hash = 0;
        for s in &self.spans {
            for p in &a.page(s.page).rows[s.offset as usize..(s.offset + s.len) as usize] {
                hash = hot(hash, *p, p.end.wrapping_add(s.delta[0]));
            }
        }
        if let Some(h) = self.tail {
            for p in &a.page(h).rows {
                hash = hot(hash, *p, p.end);
            }
        }
        hash
    }
    fn unmark(&mut self, a: &mut PageArena, prior: &Self, owner: usize, hi: usize, start: usize) {
        self.finish();
        let mut next = Self::new(a);
        let first = owner + 1;
        assert!(first <= hi && hi <= self.len);
        next.copy(a, self, 0, first, [0; 9]);
        for i in first..hi {
            let mut p = self.get(a, i);
            unmark(&mut p, start);
            next.push_row(a, p);
        }
        next.copy(a, self, hi, self.len - hi, [0; 9]);
        next.finish();
        a.trace(&[prior, &next]);
        a.recycle(std::mem::replace(self, next));
    }
    fn memory(&self, a: &PageArena) -> (usize, usize, usize) {
        let mut ids = HashSet::new();
        let mut bytes = 0;
        let mut total = 0;
        for s in &self.spans {
            let p = a.page(s.page);
            assert!(p.rows.len() <= PAGE && (s.offset + s.len) as usize <= p.rows.len());
            assert!(
                s.len as usize >= MIN_SHARE || (s.offset == 0 && s.len as usize == p.rows.len())
            );
            assert_eq!(s.start as usize, total);
            total += s.len as usize;
            if ids.insert(s.page.slot) {
                bytes += p.rows.len() * std::mem::size_of::<PaintRec>();
            }
        }
        assert_eq!(total, self.len);
        assert!(self.spans.len() <= self.len / PAGE + 2 * (self.len / MIN_SHARE) + 1);
        assert!(bytes <= self.len * std::mem::size_of::<PaintRec>() * PAGE / MIN_SHARE);
        (
            self.spans.len(),
            bytes,
            self.spans.capacity() * std::mem::size_of::<ArenaSpan>(),
        )
    }
}
fn arena_oracle() {
    let mut random = 987654321;
    let mut total = 0;
    let mut max_spans = 0;
    let mut max_retained = 0;
    let mut max_slots = 0;
    let mut shared = 0;
    for case in 0..96 {
        let mut a = PageArena::default();
        let mut flat = Vec::new();
        let mut seg = ArenaFrame::new(&mut a);
        for f in 0..96 {
            let mut out = Vec::new();
            let mut next = ArenaFrame::new(&mut a);
            let mut blocks = 0;
            while blocks < 12 {
                let i = out.len();
                let b = bases(i);
                if !flat.is_empty() && rng(&mut random) % 4 != 0 {
                    let old = rng(&mut random) % flat.len();
                    let n = (rng(&mut random) % 96 + 1).min(flat.len() - old);
                    let b = b.map(|v| v + 10000);
                    let d = delta(flat[old], old, i, b);
                    let valid = flat[old..old + n].iter().all(|p| {
                        p.end as usize >= old
                            && ranges(*p).iter().enumerate().all(|(j, r)| {
                                r.iter().all(|v| {
                                    let projected = i64::from(*v) + d[j + 1];
                                    *v >= ranges(flat[old])[j][0] && projected <= u32::MAX as i64
                                })
                            })
                    });
                    if valid {
                        for p in &flat[old..old + n] {
                            out.push(flat_rebase(*p, flat[old], old, i, b));
                        }
                        next.copy(&mut a, &seg, old, n, d);
                        shared += n;
                        blocks += 1;
                        continue;
                    }
                }
                let n = rng(&mut random) % 96 + 1;
                let rows = fresh_block(i, n, ((case * 96 + f) * 100000 + i) as u64, b);
                out.extend_from_slice(&rows);
                next.fresh(&mut a, rows);
                blocks += 1;
            }
            if out.len() > 2 && f % 3 == 0 {
                let owner = rng(&mut random) % (out.len() - 1);
                let hi = owner + 1 + rng(&mut random) % (out.len() - owner);
                let start = rng(&mut random) % 15000;
                for p in &mut out[owner + 1..hi] {
                    unmark(p, start);
                }
                next.unmark(&mut a, &seg, owner, hi, start);
            }
            assert_eq!(next.count(), out.len());
            next.finish();
            assert_eq!(next.scan(&a), flat_scan(&out));
            for (i, p) in out.iter().enumerate() {
                assert!(same(next.get(&a, i), *p));
                total += 1;
            }
            for (i, p) in flat.iter().enumerate() {
                assert!(same(seg.get(&a, i), *p));
            }
            a.trace(&[&next]);
            a.recycle(seg);
            let (s, m, _) = next.memory(&a);
            let (slots, live, _) = a.memory();
            assert_eq!(live, m);
            max_slots = max_slots.max(slots);
            max_spans = max_spans.max(s);
            max_retained = max_retained.max(m);
            flat = out;
            seg = next;
            if f % 17 == 0 {
                a.rest();
                for (i, p) in flat.iter().enumerate() {
                    assert!(same(seg.get(&a, i), *p));
                }
            }
        }
        a.trace(&[]);
        a.recycle(seg);
        a.rest();
        assert_eq!(a.memory().1, 0);
        assert_eq!(a.memory().2, 0);
    }
    let mut a = PageArena::default();
    let h = a.alloc();
    a.trace(&[]);
    let h2 = a.alloc();
    assert_eq!(h.slot, h2.slot);
    assert_ne!(h.generation, h2.generation);
    assert!(a.try_page(h).is_none());
    let mut prev = ArenaFrame::new(&mut a);
    let high = [u32::MAX - 256; 8];
    let mut flat = fresh_block(0, PAGE, 42, high);
    prev.fresh(&mut a, flat.clone());
    prev.finish();
    a.trace(&[&prev]);
    for f in 0..1000 {
        let b = if f % 2 == 0 { [0; 8] } else { high };
        let d = delta(flat[0], 0, 0, b);
        let mut next = ArenaFrame::new(&mut a);
        next.copy(&mut a, &prev, 0, PAGE, d);
        next.finish();
        flat = flat
            .iter()
            .map(|p| flat_rebase(*p, flat[0], 0, 0, b))
            .collect();
        for (i, p) in flat.iter().enumerate() {
            assert!(same(next.get(&a, i), *p));
        }
        a.trace(&[&next]);
        a.recycle(prev);
        prev = next;
    }
    println!(
        "arena oracle frames={} rows={} copy_input_rows={} max_spans={} max_backing_bytes={} max_slots={} span_size={} boundary_rows={}",
        96 * 96,
        total,
        shared,
        max_spans,
        max_retained,
        max_slots,
        std::mem::size_of::<ArenaSpan>(),
        1000 * PAGE
    );
}
fn arena_bench(
    block: usize,
    dirty_every: usize,
    frames: usize,
) -> (f64, u64, usize, usize, usize, usize) {
    let n = 2048;
    let blocks = n / block;
    let mut a = PageArena::default();
    let mut seg = ArenaFrame::new(&mut a);
    for j in 0..blocks {
        let i = j * block;
        seg.fresh(&mut a, fresh_block(i, block, i as u64, bases(i)));
    }
    seg.finish();
    let mut checksum = 0;
    let mut copied = 0;
    let start = Instant::now();
    for f in 0..frames {
        let mut next = ArenaFrame::new(&mut a);
        for j in 0..blocks {
            let i = j * block;
            let old = ((j + 1) % blocks) * block;
            let b = bases(i);
            let dirty = dirty_every != 0 && (j + f) % dirty_every == 0;
            if dirty {
                next.fresh(&mut a, fresh_block(i, block, (f * n + i) as u64, b));
            } else {
                copied += block;
                let d = delta(seg.get(&a, old), old, i, b);
                next.copy(&mut a, &seg, old, block, d);
            }
        }
        next.finish();
        a.trace(&[&next]);
        a.recycle(seg);
        seg = next;
        checksum ^= black_box(seg.scan(&a));
        for i in (0..n).step_by(61) {
            checksum = checksum.rotate_left(3) ^ black_box(seg.get(&a, i).inst[1] as u64);
        }
    }
    let elapsed = start.elapsed().as_secs_f64() * 1000.;
    let (s, m, d) = seg.memory(&a);
    let (_, live, cap) = a.memory();
    assert_eq!(m, live);
    (elapsed, checksum, s, cap, d, copied)
}
fn arena_main() {
    match std::env::args().nth(1).as_deref() {
        Some("arena-bench") | Some("arena-alloc") => {
            let alloc = std::env::args().nth(1).as_deref() == Some("arena-alloc");
            for (label, block, dirty) in [
                ("large_stable", 128, 0),
                ("large_mixed", 128, 8),
                ("medium_mixed", 32, 8),
                ("small_mixed", 8, 8),
                ("singleton", 1, 0),
            ] {
                let mut sum = [0.; 2];
                let mut expected = None;
                for mode in if alloc {
                    vec![false, true]
                } else {
                    vec![false, true, true, false]
                } {
                    let run = || {
                        if mode {
                            arena_bench(block, dirty, 400)
                        } else {
                            bench(false, block, dirty, 400)
                        }
                    };
                    let result = if alloc {
                        let mut ret = None;
                        let m = test_alloc::measure(|| ret = Some(run()));
                        assert_eq!(m.live_delta, 0);
                        println!(
                            "{label} arena={mode} allocations={} reallocations={} requested={} peak_delta={} live_delta={}",
                            m.allocations, m.reallocations, m.requested, m.peak_delta, m.live_delta
                        );
                        ret.unwrap()
                    } else {
                        run()
                    };
                    let (ms, hash, s, m, d, c) = result;
                    if let Some(h) = expected {
                        assert_eq!(hash, h)
                    } else {
                        expected = Some(hash)
                    }
                    sum[mode as usize] += ms;
                    if !alloc {
                        println!(
                            "{label} arena={mode} ms={ms:.4} hash={hash} final_spans={s} final_page_capacity_bytes={m} final_dir_bytes={d} copied_input_rows={c}"
                        );
                    }
                }
                if !alloc {
                    println!(
                        "{label} mean_flat_ms={:.4} mean_arena_ms={:.4} ratio={:.4}",
                        sum[0] / 2.,
                        sum[1] / 2.,
                        sum[0] / sum[1]
                    );
                }
            }
        }
        _ => arena_oracle(),
    }
}
