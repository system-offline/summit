//! In-memory embedding index over the core database: vibe search (CLAP text → CLAP audio), similar tracks,
//! playlist suggestions and Discover, ported from the Python service (`server.py`: `/api/search`, `/api/neighbors`,
//! `/api/suggest`, `/api/discover`). Brute-force cosine: 4–12k tracks × ≤ 1.8k dims is a few ms, exact, and needs
//! no second index to keep in step.

use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection};
use serde::Serialize;

use crate::dsp::l2_normalize;

pub const DEFAULT_SPACE: &str = "combined";
pub const MAX_DURATION_MS: i64 = 12 * 60 * 1000;
pub const MIN_DURATION_MS: i64 = 60 * 1000;
pub const DISCOVER_DAYS: i64 = 30;
const HALF_LIFE_MS: f64 = 7.0 * 86_400_000.0;

pub fn blob_f32(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

pub fn f32_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// One map space: which embedding kinds it combines (each unit-normalised, weighted equally).
#[derive(Debug, Clone, Serialize)]
pub struct Space {
    pub space: String,
    pub label: Option<String>,
    pub kinds: Vec<String>,
}

pub fn spaces(c: &Connection) -> rusqlite::Result<Vec<Space>> {
    let mut st = c.prepare("SELECT space, label, kinds FROM map_spaces ORDER BY space")?;
    let v = st
        .query_map([], |r| {
            let kinds: String = r.get(2)?;
            Ok(Space { space: r.get(0)?, label: r.get(1)?, kinds: serde_json::from_str(&kinds).unwrap_or_default() })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if v.is_empty() {
        // a fresh database: the Python app's spaces
        return Ok(vec![
            Space { space: "clap".into(), label: Some("CLAP".into()), kinds: vec!["clap".into()] },
            Space { space: "combined".into(), label: Some("Combined".into()), kinds: vec!["clap".into(), "effnet".into()] },
            Space { space: "effnet".into(), label: Some("EffNet".into()), kinds: vec!["effnet".into()] },
        ]);
    }
    Ok(v)
}

/// Row-major unit-norm matrix.
#[derive(Default, Clone)]
pub struct Matrix {
    pub dim: usize,
    pub data: Vec<f32>,
}

impl Matrix {
    pub fn rows(&self) -> usize {
        if self.dim == 0 {
            0
        } else {
            self.data.len() / self.dim
        }
    }
    pub fn row(&self, i: usize) -> &[f32] {
        &self.data[i * self.dim..(i + 1) * self.dim]
    }
    /// M · q for every row.
    pub fn dots(&self, q: &[f32]) -> Vec<f32> {
        let d = self.dim;
        self.data.chunks_exact(d).map(|r| dot(r, q)).collect()
    }
}

#[inline]
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    // 8 accumulators so LLVM vectorises it
    let mut acc = [0f32; 8];
    let n = a.len().min(b.len());
    let (ca, cb) = (a[..n].chunks_exact(8), b[..n].chunks_exact(8));
    let (ra, rb) = (ca.remainder(), cb.remainder());
    for (x, y) in ca.zip(cb) {
        for k in 0..8 {
            acc[k] += x[k] * y[k];
        }
    }
    let mut s: f32 = acc.iter().sum();
    for (x, y) in ra.iter().zip(rb) {
        s += x * y;
    }
    s
}

/// Everything the sound features need, loaded once and rebuilt when the embeddings change.
#[derive(Default)]
pub struct Index {
    /// [`stamp`] when built
    pub stamp: Stamp,
    /// track ids that have a CLAP vector and are in the library (file ok, not hidden, 60 s–12 min), by id
    pub ids: Vec<i64>,
    pub uids: Vec<String>,
    pub pos: HashMap<i64, usize>,
    pub by_uid: HashMap<String, usize>,
    /// lowercased "artist title" for name matches
    pub names: Vec<String>,
    /// CLAP space (text search)
    pub clap: Matrix,
    /// per map space; a track missing one of the kinds gets a zero row (never similar to anything)
    pub spaces: HashMap<String, Matrix>,
    pub build_ms: f64,
}

/// (count, max updated_at) of `embeddings`, and how many tracks the index takes and a sum that says which ones: a song
/// that was missing or hidden comes back with its embedding as it was.
pub type Stamp = (i64, i64, i64, i64);

/// The tracks of the index: in the library, there, with a CLAP vector (?1, ?2: MIN / MAX_DURATION_MS).
const INDEXED: &str = "FROM tracks t JOIN files f ON f.id = t.file_id
             WHERE f.status = 'ok' AND t.hidden = 0
               AND (t.duration_ms IS NULL OR t.duration_ms BETWEEN ?1 AND ?2)
               AND EXISTS (SELECT 1 FROM embeddings e WHERE e.track_id = t.id AND e.kind = 'clap')";

pub fn stamp(c: &Connection) -> rusqlite::Result<Stamp> {
    let (n, at) = c.query_row("SELECT COUNT(*), COALESCE(MAX(updated_at), 0) FROM embeddings", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    c.prepare_cached(&format!("SELECT COUNT(*), COALESCE(SUM((t.id * 2654435761) % 4294967291), 0) {INDEXED}"))?
        .query_row(params![MIN_DURATION_MS, MAX_DURATION_MS], |r| Ok((n, at, r.get(0)?, r.get(1)?)))
}

impl Index {
    pub fn build(c: &Connection) -> rusqlite::Result<Index> {
        let t0 = std::time::Instant::now();
        let stamp = stamp(c)?;
        let mut st = c.prepare(&format!("SELECT t.id, t.uid, COALESCE(t.artist, ''), COALESCE(t.title, '') {INDEXED} ORDER BY t.id"))?;
        let mut ix = Index { stamp, ..Default::default() };
        for r in st.query_map(params![MIN_DURATION_MS, MAX_DURATION_MS], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
        })? {
            let (id, uid, artist, title) = r?;
            ix.pos.insert(id, ix.ids.len());
            ix.by_uid.insert(uid.clone(), ix.ids.len());
            ix.ids.push(id);
            ix.uids.push(uid);
            ix.names.push(format!("{artist} {title}").to_lowercase());
        }
        let n = ix.ids.len();
        // unit vectors per kind
        let mut kinds: HashMap<String, Matrix> = HashMap::new();
        let mut st = c.prepare("SELECT track_id, kind, vec FROM embeddings")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let Some(&i) = ix.pos.get(&id) else { continue };
            let kind: String = r.get(1)?;
            let mut v = blob_f32(r.get_ref(2)?.as_blob().unwrap_or(&[]));
            if v.is_empty() {
                continue;
            }
            l2_normalize(&mut v);
            let m = kinds.entry(kind).or_insert_with(|| Matrix { dim: v.len(), data: vec![0.0; n * v.len()] });
            if v.len() == m.dim {
                m.data[i * m.dim..(i + 1) * m.dim].copy_from_slice(&v);
            }
        }
        ix.clap = kinds.get("clap").cloned().unwrap_or_default();
        for s in spaces(c)? {
            let parts: Vec<&Matrix> = s.kinds.iter().filter_map(|k| kinds.get(k)).collect();
            if parts.len() != s.kinds.len() || parts.is_empty() {
                continue;
            }
            let dim: usize = parts.iter().map(|m| m.dim).sum();
            let w = 1.0 / (parts.len() as f32).sqrt();
            let mut data = Vec::with_capacity(n * dim);
            for i in 0..n {
                for m in &parts {
                    data.extend(m.row(i).iter().map(|x| x * w));
                }
            }
            ix.spaces.insert(s.space, Matrix { dim, data });
        }
        ix.build_ms = t0.elapsed().as_secs_f64() * 1e3;
        Ok(ix)
    }

    fn space(&self, space: &str) -> Option<&Matrix> {
        self.spaces.get(space).or_else(|| self.spaces.get(DEFAULT_SPACE)).or_else(|| self.spaces.values().next())
    }

    /// `mode`: "vibe" (by sound only) or "both" (name matches first, then by sound). Scores 0…1, best first.
    pub fn search(&self, qvec: &[f32], q: &str, n: usize, mode: &str) -> Vec<(String, f64)> {
        if self.ids.is_empty() || self.clap.dim == 0 {
            return vec![];
        }
        let mut sims = self.clap.dots(qvec);
        if mode != "vibe" {
            let ql = q.trim().to_lowercase();
            if !ql.is_empty() {
                for (k, name) in self.names.iter().enumerate() {
                    if name.contains(&ql) {
                        sims[k] += 1.0;
                    }
                }
            }
        }
        let top = top_k(&sims, n.clamp(1, 2000), |_| true);
        if top.is_empty() {
            return vec![];
        }
        let (hi, lo) = (sims[top[0]] as f64, sims[*top.last().unwrap()] as f64);
        top.into_iter().map(|k| (self.uids[k].clone(), (((sims[k] as f64) - lo) / (hi - lo).max(1e-6) * 1000.0).round() / 1000.0)).collect()
    }

    pub fn similar(&self, uid: &str, k: usize, space: &str) -> Vec<String> {
        let (Some(&i), Some(m)) = (self.by_uid.get(uid), self.space(space)) else { return vec![] };
        let sims = m.dots(m.row(i));
        top_k(&sims, k, |j| j != i).into_iter().map(|j| self.uids[j].clone()).collect()
    }

    pub fn suggest(&self, uids: &[String], k: usize, space: &str) -> Vec<String> {
        let Some(m) = self.space(space) else { return vec![] };
        let rows: Vec<usize> = uids.iter().filter_map(|u| self.by_uid.get(u).copied()).collect();
        if rows.is_empty() {
            return vec![];
        }
        let mut mean = vec![0f32; m.dim];
        for &r in &rows {
            for (a, b) in mean.iter_mut().zip(m.row(r)) {
                *a += b;
            }
        }
        l2_normalize(&mut mean);
        let set: HashSet<usize> = rows.into_iter().collect();
        let sims = m.dots(&mean);
        top_k(&sims, k, |j| !set.contains(&j)).into_iter().map(|j| self.uids[j].clone()).collect()
    }
}

/// Indices of the k largest values passing `keep`, best first.
pub fn top_k(v: &[f32], k: usize, keep: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..v.len()).filter(|&i| keep(i) && v[i].is_finite()).collect();
    let k = k.min(idx.len());
    if k == 0 {
        return vec![];
    }
    let cmp = |a: &usize, b: &usize| v[*b].partial_cmp(&v[*a]).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(b));
    if k < idx.len() {
        idx.select_nth_unstable_by(k - 1, cmp);
        idx.truncate(k);
    }
    idx.sort_by(cmp);
    idx
}

// ------------------------------------------------------------------------------------------------ Discover
/// Small deterministic PRNG (xorshift64*), seeded per call.
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.max(1))
    }
    pub fn next_f64(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545F4914F6CDD1D) >> 11) as f64) / (1u64 << 53) as f64
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = (self.next_f64() * (i + 1) as f64) as usize;
            v.swap(i, j.min(i));
        }
    }
}

/// n picks from pool, weighted, one per group in turn so a single region can't fill the list (`server._spread`).
fn spread(pool: &[usize], weights: &[f64], groups: &[i64], n: usize, rng: &mut Rng) -> Vec<usize> {
    // weighted order without replacement (Efraimidis–Spirakis keys u^(1/w))
    let mut keyed: Vec<(f64, usize)> =
        (0..pool.len()).map(|k| (rng.next_f64().max(1e-300).powf(1.0 / weights[k].max(1e-12)), k)).collect();
    keyed.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    let mut order_groups: Vec<i64> = vec![];
    let mut by: HashMap<i64, Vec<usize>> = HashMap::new();
    for (_, k) in keyed {
        let g = groups[k];
        if !by.contains_key(&g) {
            order_groups.push(g);
        }
        by.entry(g).or_default().push(pool[k]);
    }
    let mut lanes: Vec<std::collections::VecDeque<usize>> = order_groups.iter().map(|g| by.remove(g).unwrap().into()).collect();
    rng.shuffle(&mut lanes);
    let mut out = vec![];
    while out.len() < n && lanes.iter().any(|l| !l.is_empty()) {
        for lane in lanes.iter_mut() {
            if out.len() < n {
                if let Some(x) = lane.pop_front() {
                    out.push(x);
                }
            }
        }
    }
    rng.shuffle(&mut out);
    out
}

#[derive(Debug, Serialize)]
pub struct Discover {
    pub far: Vec<String>,
    pub near: Vec<String>,
    /// null when there is nothing to go on (no recent plays, no likes)
    pub basis: Option<serde_json::Value>,
}

impl Index {
    /// Two fresh samplings around what you've been playing (`server.discover`): far = least like anything played in
    /// the last 30 days (recent plays weigh more), spread across clusters; near = close to it but never played or
    /// liked. Without plays, Liked stands in.
    pub fn discover(&self, c: &Connection, space: &str, n: usize, exclude: &[String], now_ms: i64, seed: u64) -> rusqlite::Result<Discover> {
        let n = n.clamp(1, 100);
        let empty = Discover { far: vec![], near: vec![], basis: None };
        let Some(m) = self.space(space) else { return Ok(empty) };
        if self.ids.is_empty() {
            return Ok(empty);
        }
        let mut st = c.prepare("SELECT track_id, at FROM plays WHERE at > ? ORDER BY at DESC LIMIT 500")?;
        let rows: Vec<(i64, i64)> =
            st.query_map([now_ms - DISCOVER_DAYS * 86_400_000], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut basis = "plays";
        let mut w: Vec<(usize, f64)> = vec![];
        let mut wpos: HashMap<usize, usize> = HashMap::new();
        for (tid, at) in &rows {
            if let Some(&k) = self.pos.get(tid) {
                let x = 0.5f64.powf((now_ms - at) as f64 / HALF_LIFE_MS);
                match wpos.get(&k) {
                    Some(&j) => w[j].1 += x,
                    None => {
                        wpos.insert(k, w.len());
                        w.push((k, x));
                    }
                }
            }
        }
        let liked: Vec<usize> = {
            let mut st = c.prepare("SELECT track_id FROM likes")?;
            let v: Vec<i64> = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            v.into_iter().filter_map(|t| self.pos.get(&t).copied()).collect()
        };
        if w.is_empty() {
            basis = "liked";
            w = liked.iter().map(|&k| (k, 1.0)).collect();
        }
        if w.is_empty() {
            return Ok(empty);
        }
        let played: HashSet<usize> = {
            let mut st = c.prepare("SELECT DISTINCT track_id FROM plays")?;
            let v: Vec<i64> = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            v.into_iter().filter_map(|t| self.pos.get(&t).copied()).collect()
        };
        let cluster_of: HashMap<i64, i64> = {
            let mut st = c.prepare("SELECT track_id, COALESCE(cluster, 0) FROM map_points WHERE space = ?")?;
            let v: Vec<(i64, i64)> = st.query_map([space], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            v.into_iter().collect()
        };
        let swmax = w.iter().map(|x| x.1).fold(0.0, f64::max);
        let seeds: Vec<usize> = w.iter().map(|x| x.0).collect();
        let seed_set: HashSet<usize> = seeds.iter().copied().collect();
        // closeness: best weighted cosine to any recent track
        let nn = self.ids.len();
        let mut close = vec![f64::MIN; nn];
        for (k, sw) in &w {
            let f = 0.5 + 0.5 * sw / swmax;
            let s = m.dots(m.row(*k));
            for (c, x) in close.iter_mut().zip(s) {
                *c = c.max(x as f64 * f);
            }
        }
        let groups: Vec<i64> = self.ids.iter().map(|i| *cluster_of.get(i).unwrap_or(&0)).collect();
        let mut rng = Rng::new(seed);
        let skip: HashSet<usize> =
            exclude.iter().filter_map(|u| self.by_uid.get(u).copied()).chain(seeds.iter().copied()).collect();
        let mut rank: Vec<usize> = (0..nn).collect();
        rank.sort_by(|a, b| close[*a].partial_cmp(&close[*b]).unwrap().then(a.cmp(b))); // least like recent listening first
        let take = (n * 6).max(nn / 8);
        let mut far_pool: Vec<usize> = rank[..take.min(nn)].iter().copied().filter(|k| !skip.contains(k)).collect();
        if far_pool.is_empty() {
            far_pool = rank[..(n * 6).min(nn)].iter().copied().filter(|k| !seed_set.contains(k)).collect();
        }
        let far_w: Vec<f64> = far_pool.iter().map(|&k| 1.0 - close[k] + 1e-3).collect();
        let known: HashSet<usize> = played.iter().chain(liked.iter()).chain(seeds.iter()).copied().collect();
        let near_rank: Vec<usize> = rank.iter().rev().copied().filter(|k| !known.contains(k)).collect();
        let take = (n * 6).max(nn / 10);
        let mut near_pool: Vec<usize> = near_rank[..take.min(near_rank.len())].iter().copied().filter(|k| !skip.contains(k)).collect();
        if near_pool.is_empty() {
            near_pool = near_rank[..(n * 6).min(near_rank.len())].to_vec();
        }
        let near_w: Vec<f64> = near_pool.iter().map(|&k| close[k].max(0.0).powi(4) + 1e-3).collect();
        let fg: Vec<i64> = far_pool.iter().map(|&k| groups[k]).collect();
        let ng: Vec<i64> = near_pool.iter().map(|&k| groups[k]).collect();
        let far = spread(&far_pool, &far_w, &fg, n, &mut rng);
        let near = spread(&near_pool, &near_w, &ng, n, &mut rng);
        let mut by_weight = w.clone();
        by_weight.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        Ok(Discover {
            far: far.into_iter().map(|k| self.uids[k].clone()).collect(),
            near: near.into_iter().map(|k| self.uids[k].clone()).collect(),
            basis: Some(serde_json::json!({
                "kind": basis,
                "tracks": by_weight.iter().take(200).map(|x| self.uids[x.0].clone()).collect::<Vec<_>>(),
                "plays": rows.len(),
                "days": DISCOVER_DAYS,
            })),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_k_orders_and_filters() {
        let v = [0.1, 0.9, 0.5, 0.7, f32::NAN];
        assert_eq!(top_k(&v, 2, |_| true), vec![1, 3]);
        assert_eq!(top_k(&v, 10, |i| i != 1), vec![3, 2, 0]);
    }

    #[test]
    fn spread_takes_one_per_group_in_turn() {
        let mut rng = Rng::new(3);
        let pool = [0, 1, 2, 3, 4, 5];
        let groups = [0, 0, 0, 0, 1, 2];
        let out = spread(&pool, &[1.0; 6], &groups, 3, &mut rng);
        let mut g: Vec<i64> = out.iter().map(|&k| groups[k]).collect();
        g.sort();
        assert_eq!(g, vec![0, 1, 2]);
    }
}
