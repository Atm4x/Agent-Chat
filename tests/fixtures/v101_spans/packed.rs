use std::cell::Cell;

type PackedDelta = [u32; 9];
const PAGE: usize = 128;
const MIN_SHARE: usize = 32;

fn rebase_compact(p: PaintRec, d: PackedDelta) -> PaintRec {
    let [inst, hits, wheel, overlay, help, drop, pages, glyphs] =
        std::array::from_fn(|i| ranges(p)[i].map(|v| v.wrapping_add(d[i + 1])));
    PaintRec {
        end: p.end.wrapping_add(d[0]),
        inst,
        hits,
        wheel,
        overlay,
        help,
        drop,
        pages,
        glyphs,
        ..p
    }
}

#[derive(Clone)]
struct PackedSpan {
    start: u32,
    len: u32,
    offset: u32,
    rows: Arc<[PaintRec]>,
    delta: PackedDelta,
}

#[derive(Default)]
struct Packed {
    spans: Vec<PackedSpan>,
    tail: Vec<PaintRec>,
    len: usize,
    cursor: Cell<usize>,
}

impl Packed {
    fn publish(&mut self, mut span: PackedSpan) {
        span.start = u32::try_from(self.len).unwrap();
        self.len = self.len.checked_add(span.len as usize).unwrap();
        assert!(self.len <= u32::MAX as usize);
        if let Some(last) = self.spans.last_mut()
            && Arc::ptr_eq(&last.rows, &span.rows)
            && last.offset + last.len == span.offset
            && last.delta == span.delta
        {
            last.len += span.len;
        } else {
            self.spans.push(span);
        }
    }

    fn finish(&mut self) {
        if self.tail.is_empty() {
            return;
        }
        let len = self.tail.len() as u32;
        let rows: Arc<[PaintRec]> = self.tail.as_slice().into();
        self.tail.clear();
        self.publish(PackedSpan {
            start: 0,
            len,
            offset: 0,
            rows,
            delta: [0; 9],
        });
    }

    fn push_row(&mut self, p: PaintRec) {
        self.tail.push(p);
        if self.tail.len() == PAGE {
            self.finish();
        }
    }

    fn fresh(&mut self, rows: Vec<PaintRec>) {
        for p in rows {
            self.push_row(p);
        }
    }

    fn count(&self) -> usize {
        self.len + self.tail.len()
    }

    fn locate(&self, i: usize) -> usize {
        assert!(i < self.len);
        let old = self.cursor.get();
        if let Some(s) = self.spans.get(old)
            && i >= s.start as usize
            && i < (s.start + s.len) as usize
        {
            return old;
        }
        if let Some(s) = self.spans.get(old + 1)
            && i >= s.start as usize
            && i < (s.start + s.len) as usize
        {
            self.cursor.set(old + 1);
            return old + 1;
        }
        let next = self.spans.partition_point(|s| s.start as usize <= i) - 1;
        self.cursor.set(next);
        next
    }

    fn get(&self, i: usize) -> PaintRec {
        if i >= self.len {
            return self.tail[i - self.len];
        }
        let s = &self.spans[self.locate(i)];
        rebase_compact(s.rows[s.offset as usize + i - s.start as usize], s.delta)
    }

    fn copy(&mut self, prev: &Self, old: usize, len: usize, d: Delta) {
        if len == 0 {
            return;
        }
        assert!(prev.tail.is_empty() && old + len <= prev.len);
        let d = d.map(|v| v as u32);
        let mut i = old;
        let mut si = prev.locate(i);
        while i < old + len {
            let s = &prev.spans[si];
            let n = (old + len).min((s.start + s.len) as usize) - i;
            let offset = s.offset as usize + i - s.start as usize;
            let combined = std::array::from_fn(|j| s.delta[j].wrapping_add(d[j]));
            if n >= MIN_SHARE {
                self.finish();
                self.publish(PackedSpan {
                    start: 0,
                    len: n as u32,
                    offset: offset as u32,
                    rows: s.rows.clone(),
                    delta: combined,
                });
            } else {
                for &p in &s.rows[offset..offset + n] {
                    self.push_row(rebase_compact(p, combined));
                }
            }
            i += n;
            si += 1;
        }
    }

    fn scan(&self) -> u64 {
        let mut hash = 0;
        for s in &self.spans {
            for p in &s.rows[s.offset as usize..(s.offset + s.len) as usize] {
                hash = hot(hash, *p, p.end.wrapping_add(s.delta[0]));
            }
        }
        for p in &self.tail {
            hash = hot(hash, *p, p.end);
        }
        hash
    }

    fn unmark(&mut self, owner: usize, hi: usize, start: usize) {
        self.finish();
        let mut next = Self::default();
        let a = owner + 1;
        assert!(a <= hi && hi <= self.len);
        next.copy(self, 0, a, [0; 9]);
        for i in a..hi {
            let mut p = self.get(i);
            unmark(&mut p, start);
            next.push_row(p);
        }
        next.copy(self, hi, self.len - hi, [0; 9]);
        next.finish();
        *self = next;
    }

    fn memory(&self) -> (usize, usize, usize) {
        let mut ids = HashSet::new();
        let mut bytes = 0;
        let mut total = 0;
        for s in &self.spans {
            assert!(s.rows.len() <= PAGE);
            assert!((s.offset + s.len) as usize <= s.rows.len());
            assert!(
                s.len as usize >= MIN_SHARE || (s.offset == 0 && s.len as usize == s.rows.len())
            );
            assert_eq!(s.start as usize, total);
            total += s.len as usize;
            if ids.insert(s.rows.as_ptr()) {
                bytes += s.rows.len() * std::mem::size_of::<PaintRec>();
            }
        }
        assert_eq!(total, self.len);
        assert!(self.spans.len() <= self.len / PAGE + 2 * (self.len / MIN_SHARE) + 1);
        assert!(bytes <= self.len * std::mem::size_of::<PaintRec>() * PAGE / MIN_SHARE);
        (
            self.spans.len(),
            bytes,
            self.spans.capacity() * std::mem::size_of::<PackedSpan>()
                + self.tail.capacity() * std::mem::size_of::<PaintRec>(),
        )
    }
}

fn packed_oracle() {
    let mut random = 987654321;
    let mut total = 0;
    let mut max_spans = 0;
    let mut max_retained = 0;
    let mut writes = 0;
    let mut shared = 0;
    for case in 0..96 {
        let mut flat = Vec::new();
        let mut seg = Packed::default();
        for f in 0..96 {
            let mut out = Vec::new();
            let mut next = Packed::default();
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
                        next.copy(&seg, old, n, d);
                        shared += n;
                        blocks += 1;
                        continue;
                    }
                }
                let n = rng(&mut random) % 96 + 1;
                let rows = fresh_block(i, n, ((case * 96 + f) * 100000 + i) as u64, b);
                out.extend_from_slice(&rows);
                next.fresh(rows);
                writes += n;
                blocks += 1;
            }
            if out.len() > 2 && f % 3 == 0 {
                let owner = rng(&mut random) % (out.len() - 1);
                let hi = owner + 1 + rng(&mut random) % (out.len() - owner);
                let start = rng(&mut random) % 15000;
                for p in &mut out[owner + 1..hi] {
                    unmark(p, start);
                }
                next.unmark(owner, hi, start);
                writes += hi - owner - 1;
            }
            assert_eq!(next.count(), out.len());
            next.finish();
            assert_eq!(next.scan(), flat_scan(&out));
            for (i, p) in out.iter().enumerate() {
                assert!(same(next.get(i), *p), "case {case} frame {f} row {i}");
                total += 1;
            }
            for (i, p) in flat.iter().enumerate() {
                assert!(same(seg.get(i), *p), "previous generation mutated");
            }
            let (s, m, _) = next.memory();
            max_spans = max_spans.max(s);
            max_retained = max_retained.max(m);
            flat = out;
            seg = next;
        }
    }
    // Valid endpoints across the signed boundary and repeated alternating shifts; no arithmetic overflow in the logical coordinates.
    let mut prev = Packed::default();
    let high = [u32::MAX - 256; 8];
    let mut flat = fresh_block(0, PAGE, 42, high);
    prev.fresh(flat.clone());
    prev.finish();
    for f in 0..1000 {
        let b = if f % 2 == 0 { [0; 8] } else { high };
        let d = delta(flat[0], 0, 0, b);
        let mut next = Packed::default();
        next.copy(&prev, 0, PAGE, d);
        next.finish();
        flat = flat
            .iter()
            .map(|p| flat_rebase(*p, flat[0], 0, 0, b))
            .collect();
        for (i, p) in flat.iter().enumerate() {
            assert!(same(next.get(i), *p));
        }
        next.memory();
        prev = next;
    }
    println!(
        "packed oracle frames={} rows={} copy_input_rows={} fresh_or_backpatched_rows={} max_spans={} max_backing_bytes={} rec_size={} span_size={} boundary_rows={}",
        96 * 96,
        total,
        shared,
        writes,
        max_spans,
        max_retained,
        std::mem::size_of::<PaintRec>(),
        std::mem::size_of::<PackedSpan>(),
        1000 * PAGE
    );
}

fn packed_bench(
    block: usize,
    dirty_every: usize,
    frames: usize,
) -> (f64, u64, usize, usize, usize, usize) {
    let n = 2048;
    let blocks = n / block;
    let mut seg = Packed::default();
    for j in 0..blocks {
        let i = j * block;
        seg.fresh(fresh_block(i, block, i as u64, bases(i)));
    }
    seg.finish();
    let mut checksum = 0;
    let mut copied = 0;
    let start = Instant::now();
    for f in 0..frames {
        let mut next = Packed::default();
        for j in 0..blocks {
            let i = j * block;
            let old = ((j + 1) % blocks) * block;
            let b = bases(i);
            let dirty = dirty_every != 0 && (j + f) % dirty_every == 0;
            if dirty {
                next.fresh(fresh_block(i, block, (f * n + i) as u64, b));
            } else {
                copied += block;
                let d = delta(seg.get(old), old, i, b);
                next.copy(&seg, old, block, d);
            }
        }
        next.finish();
        seg = next;
        checksum ^= black_box(seg.scan());
        for i in (0..n).step_by(61) {
            checksum = checksum.rotate_left(3) ^ black_box(seg.get(i).inst[1] as u64);
        }
    }
    let elapsed = start.elapsed().as_secs_f64() * 1000.;
    let (s, m, d) = seg.memory();
    (elapsed, checksum, s, m, d, copied)
}

fn packed_main() {
    if std::env::args().nth(1).as_deref() == Some("packed-alloc") {
        for (label, block, dirty) in [
            ("large_stable", 128, 0),
            ("large_mixed", 128, 8),
            ("medium_mixed", 32, 8),
            ("small_mixed", 8, 8),
            ("singleton", 1, 0),
        ] {
            let mut hashes = [0; 2];
            for mode in [false, true] {
                let m = test_alloc::measure(|| {
                    let (_, hash, _, _, _, _) = if mode {
                        packed_bench(block, dirty, 400)
                    } else {
                        bench(false, block, dirty, 400)
                    };
                    hashes[mode as usize] = hash;
                });
                assert_eq!(m.live_delta, 0);
                println!(
                    "{label} packed={mode} allocations={} reallocations={} requested={} peak_delta={} live_delta={}",
                    m.allocations, m.reallocations, m.requested, m.peak_delta, m.live_delta
                );
            }
            assert_eq!(hashes[0], hashes[1]);
        }
    } else if std::env::args().nth(1).as_deref() == Some("packed-bench") {
        for (label, block, dirty) in [
            ("large_stable", 128, 0),
            ("large_mixed", 128, 8),
            ("medium_mixed", 32, 8),
            ("small_mixed", 8, 8),
            ("singleton", 1, 0),
        ] {
            let mut sum = [0.; 2];
            let mut expected = None;
            for mode in [false, true, true, false] {
                let (ms, hash, s, m, d, c) = if mode {
                    packed_bench(block, dirty, 400)
                } else {
                    bench(false, block, dirty, 400)
                };
                if let Some(h) = expected {
                    assert_eq!(hash, h)
                } else {
                    expected = Some(hash)
                }
                sum[mode as usize] += ms;
                println!(
                    "{label} packed={mode} ms={ms:.4} hash={hash} final_spans={s} final_backing_bytes={m} final_dir_and_tail_bytes={d} copied_input_rows={c}"
                );
            }
            println!(
                "{label} mean_flat_ms={:.4} mean_packed_ms={:.4} ratio={:.4}",
                sum[0] / 2.,
                sum[1] / 2.,
                sum[0] / sum[1]
            );
        }
    } else {
        packed_oracle();
    }
}
