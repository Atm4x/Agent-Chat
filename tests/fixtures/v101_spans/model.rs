use std::{collections::HashSet, hint::black_box, sync::Arc, time::Instant};

type Delta = [i64; 9];
fn ranges(p: PaintRec) -> [[u32; 2]; 8] {
    [
        p.inst, p.hits, p.wheel, p.overlay, p.help, p.drop, p.pages, p.glyphs,
    ]
}
fn translate(p: PaintRec, delta: Delta) -> PaintRec {
    let cv = |v: u32, d: i64| u32::try_from(i64::from(v) + d).unwrap();
    let [inst, hits, wheel, overlay, help, drop, pages, glyphs] =
        std::array::from_fn(|i| ranges(p)[i].map(|v| cv(v, delta[i + 1])));
    PaintRec {
        end: cv(p.end, delta[0]),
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
fn delta(root: PaintRec, old: usize, new: usize, bases: [u32; 8]) -> Delta {
    std::array::from_fn(|i| {
        if i == 0 {
            new as i64 - old as i64
        } else {
            i64::from(bases[i - 1]) - i64::from(ranges(root)[i - 1][0])
        }
    })
}
fn same(a: PaintRec, b: PaintRec) -> bool {
    a.id.0 == b.id.0
        && a.epoch == b.epoch
        && a.up == b.up
        && a.own == b.own
        && a.inh == b.inh
        && a.end == b.end
        && ranges(a) == ranges(b)
        && a.keep == b.keep
        && a.fits == b.fits
}
#[derive(Clone)]
struct Span {
    start: usize,
    len: usize,
    offset: usize,
    rows: Arc<[PaintRec]>,
    delta: Delta,
}
#[derive(Default)]
struct Records {
    spans: Vec<Span>,
    len: usize,
}
impl Records {
    fn push(&mut self, mut s: Span) {
        if s.len == 0 {
            return;
        }
        s.start = self.len;
        self.len += s.len;
        if let Some(last) = self.spans.last_mut()
            && Arc::ptr_eq(&last.rows, &s.rows)
            && last.offset + last.len == s.offset
            && last.delta == s.delta
        {
            last.len += s.len;
            return;
        }
        self.spans.push(s);
    }
    fn fresh(&mut self, rows: Vec<PaintRec>) {
        let len = rows.len();
        self.push(Span {
            start: 0,
            len,
            offset: 0,
            rows: rows.into(),
            delta: [0; 9],
        });
    }
    fn locate(&self, i: usize) -> usize {
        assert!(i < self.len);
        self.spans.partition_point(|s| s.start <= i) - 1
    }
    fn get(&self, i: usize) -> PaintRec {
        let s = &self.spans[self.locate(i)];
        translate(s.rows[s.offset + i - s.start], s.delta)
    }
    fn copy(&mut self, prev: &Self, old: usize, len: usize, d: Delta) {
        if len == 0 {
            return;
        }
        assert!(old + len <= prev.len);
        let mut i = old;
        let mut si = prev.locate(i);
        while i < old + len {
            let s = &prev.spans[si];
            let n = (old + len).min(s.start + s.len) - i;
            self.push(Span {
                start: 0,
                len: n,
                offset: s.offset + i - s.start,
                rows: s.rows.clone(),
                delta: std::array::from_fn(|j| s.delta[j].checked_add(d[j]).unwrap()),
            });
            i += n;
            si += 1;
        }
    }
    fn scan(&self) -> u64 {
        let mut hash = 0;
        for s in &self.spans {
            for p in &s.rows[s.offset..s.offset + s.len] {
                hash = hot(
                    hash,
                    *p,
                    u32::try_from(i64::from(p.end) + s.delta[0]).unwrap(),
                );
            }
        }
        hash
    }
    fn unmark(&mut self, owner: usize, hi: usize, start: usize) {
        let mut next = Self::default();
        let a = owner + 1;
        assert!(a <= hi && hi <= self.len);
        next.copy(self, 0, a, [0; 9]);
        let mut rows: Vec<_> = (a..hi).map(|i| self.get(i)).collect();
        for rec in &mut rows {
            unmark(rec, start);
        }
        next.fresh(rows);
        next.copy(self, hi, self.len - hi, [0; 9]);
        *self = next;
    }
    fn memory(&self) -> (usize, usize, usize) {
        let mut ids = HashSet::new();
        let mut bytes = 0;
        for s in &self.spans {
            if ids.insert(s.rows.as_ptr()) {
                bytes += s.rows.len() * std::mem::size_of::<PaintRec>();
            }
        }
        (
            self.spans.len(),
            bytes,
            self.spans.capacity() * std::mem::size_of::<Span>(),
        )
    }
}
fn hot(hash: u64, p: PaintRec, end: u32) -> u64 {
    hash.rotate_left(5)
        ^ p.id.0
        ^ p.own
        ^ u64::from(p.epoch)
        ^ u64::from(p.up)
        ^ u64::from(end)
        ^ u64::from(p.keep)
        ^ u64::from(p.fits)
}
fn flat_scan(rows: &[PaintRec]) -> u64 {
    rows.iter().fold(0, |h, p| hot(h, *p, p.end))
}
fn row(i: usize, end: usize, seed: u64, bases: [u32; 8], extent: u32) -> PaintRec {
    let [inst, hits, wheel, overlay, help, drop, pages, glyphs] = bases.map(|v| [v, v + extent]);
    PaintRec {
        id: NodeId(seed),
        epoch: seed as u32,
        up: (i != 0) as u32,
        own: seed.rotate_left(13),
        inh: seed.rotate_right(11),
        end: end as u32,
        inst,
        hits,
        wheel,
        overlay,
        help,
        drop,
        pages,
        glyphs,
        fits: seed % 3 != 0,
        keep: seed % 7 != 0,
    }
}
fn fresh_block(start: usize, n: usize, seed: u64, bases: [u32; 8]) -> Vec<PaintRec> {
    (0..n)
        .map(|j| {
            row(
                start + j,
                if j == 0 { start + n } else { start + j + 1 },
                seed + j as u64,
                bases.map(|b| b + j as u32),
                if j == 0 { n as u32 } else { 1 },
            )
        })
        .collect()
}
fn bases(i: usize) -> [u32; 8] {
    std::array::from_fn(|j| (i + j * 17) as u32)
}
fn rng(x: &mut u64) -> usize {
    *x ^= *x << 13;
    *x ^= *x >> 7;
    *x ^= *x << 17;
    *x as usize
}
fn oracle() {
    let mut random = 987654321;
    let mut total = 0;
    let mut max_spans = 0;
    let mut max_retained = 0;
    let mut writes = 0;
    let mut shared = 0;
    for case in 0..96 {
        let mut flat = Vec::new();
        let mut seg = Records::default();
        for f in 0..96 {
            let mut out = Vec::new();
            let mut next = Records::default();
            let mut blocks = 0;
            while blocks < 12 {
                let i = out.len();
                let b = bases(i);
                if !flat.is_empty() && rng(&mut random) % 4 != 0 {
                    let old = rng(&mut random) % flat.len();
                    let n = (rng(&mut random) % 96 + 1).min(flat.len() - old);
                    // Model arbitrary slice relocation as well as complete subtrees. Use a target base large enough to keep all endpoints nonnegative.
                    let b = b.map(|v| v + 10000);
                    let d = delta(flat[old], old, i, b);
                    // Arbitrary slices can refer to an endpoint before their first record after a layer fold. Only valid translations enter the model.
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
            // Rebase and backpatch must not mutate previous generations, including shared backing.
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
            assert_eq!(next.len, out.len());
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
    println!(
        "oracle frames={} rows={} shared_rows={} fresh_or_backpatched_rows={} max_spans={} max_backing_bytes={} rec_size={} span_size={}",
        96 * 96,
        total,
        shared,
        writes,
        max_spans,
        max_retained,
        std::mem::size_of::<PaintRec>(),
        std::mem::size_of::<Span>()
    );
}
fn bench(
    segmented: bool,
    block: usize,
    dirty_every: usize,
    frames: usize,
) -> (f64, u64, usize, usize, usize, usize) {
    let n = 2048;
    let blocks = n / block;
    let mut flat = Vec::new();
    let mut seg = Records::default();
    for j in 0..blocks {
        let i = j * block;
        let r = fresh_block(i, block, i as u64, bases(i));
        if segmented {
            seg.fresh(r)
        } else {
            flat.extend(r)
        }
    }
    let mut scratch = Vec::with_capacity(n);
    let mut checksum = 0;
    let mut copied = 0;
    let start = Instant::now();
    for f in 0..frames {
        let mut next = Records::default();
        scratch.clear();
        for j in 0..blocks {
            let i = j * block;
            let old = ((j + 1) % blocks) * block;
            let b = bases(i);
            let dirty = dirty_every != 0 && (j + f) % dirty_every == 0;
            if dirty {
                let r = fresh_block(i, block, (f * n + i) as u64, b);
                if segmented {
                    next.fresh(r)
                } else {
                    scratch.extend(r)
                }
            } else {
                copied += block;
                if segmented {
                    let d = delta(seg.get(old), old, i, b);
                    next.copy(&seg, old, block, d);
                } else {
                    for p in &flat[old..old + block] {
                        scratch.push(flat_rebase(*p, flat[old], old, i, b));
                    }
                }
            }
        }
        if segmented {
            seg = next;
            checksum ^= black_box(seg.scan());
            for i in (0..n).step_by(61) {
                checksum = checksum.rotate_left(3) ^ black_box(seg.get(i).inst[1] as u64);
            }
        } else {
            std::mem::swap(&mut flat, &mut scratch);
            checksum ^= black_box(flat_scan(&flat));
            for i in (0..n).step_by(61) {
                checksum = checksum.rotate_left(3) ^ black_box(flat[i].inst[1] as u64);
            }
        }
    }
    let elapsed = start.elapsed().as_secs_f64() * 1000.;
    let (spans, back, dir) = if segmented {
        seg.memory()
    } else {
        (
            0,
            (flat.capacity() + scratch.capacity()) * std::mem::size_of::<PaintRec>(),
            0,
        )
    };
    (elapsed, checksum, spans, back, dir, copied)
}
fn main() {
    if std::env::args().nth(1).as_deref() == Some("bench") {
        for (label, block, dirty) in [
            ("large_stable", 128, 0),
            ("large_mixed", 128, 8),
            ("small_mixed", 8, 8),
            ("singleton", 1, 0),
        ] {
            let mut sum = [0.; 2];
            let mut expected = None;
            for mode in [false, true, true, false] {
                let (ms, hash, s, m, d, c) = bench(mode, block, dirty, 400);
                if let Some(h) = expected {
                    assert_eq!(hash, h)
                } else {
                    expected = Some(hash)
                }
                sum[mode as usize] += ms;
                println!(
                    "{label} segmented={mode} ms={ms:.4} hash={hash} final_spans={s} final_backing_bytes={m} final_dir_bytes={d} copied={c}"
                );
            }
            println!(
                "{label} mean_flat_ms={:.4} mean_segmented_ms={:.4} ratio={:.4}",
                sum[0] / 2.,
                sum[1] / 2.,
                sum[0] / sum[1]
            );
        }
    } else {
        oracle()
    }
}
