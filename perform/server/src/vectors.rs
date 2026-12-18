//! Similar tracks from the stored embeddings (was server.py `neighbors`, `suggest`, `discover`): cosine in a map
//! space, no model involved. Spaces: clap, effnet, combined (each kind L2-normalised, weighted equally), as
//! config.SPACES. Indices are positions in the library order (`phone::order`). Tracks without a vector are zero
//! rows (they match nothing).
//!
//! Vibe search needs the CLAP *text* tower, a model: a `TextEncoder` can be plugged in (Native ML); until then
//! search answers by name, as the Python service did while CLAP was warming up.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use serde_json::{json, Value};

pub const DEFAULT_SPACE: &str = "combined";

pub fn kinds(space: &str) -> &'static [&'static str] {
    match space {
        "clap" => &["clap"],
        "effnet" => &["effnet"],
        _ => &["clap", "effnet"],
    }
}

/// Text → a vector in CLAP space (the Native ML agent's CLAP text tower). None: not ready.
pub trait TextEncoder: Send + Sync {
    fn embed(&self, text: &str) -> Option<Vec<f32>>;
}

pub struct Matrix {
    pub n: usize,
    pub dim: usize,
    pub data: Vec<f32>,
}

impl Matrix {
    pub fn row(&self, i: usize) -> &[f32] {
        &self.data[i * self.dim..(i + 1) * self.dim]
    }
    pub fn sims(&self, v: &[f32]) -> Vec<f32> {
        (0..self.n).map(|i| self.row(i).iter().zip(v).map(|(a, b)| a * b).sum()).collect()
    }
}

fn unit(v: &mut [f32]) {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    v.iter_mut().for_each(|x| *x /= n);
}

fn load_kind(c: &Connection, kind: &str, index: &HashMap<i64, usize>, n: usize) -> summit_core::Result<(usize, Vec<f32>)> {
    let mut st = c.prepare_cached("SELECT track_id, dim, vec FROM embeddings WHERE kind = ?")?;
    let mut rows = st.query([kind])?;
    let (mut dim, mut data) = (0usize, Vec::new());
    while let Some(r) = rows.next()? {
        let tid: i64 = r.get(0)?;
        let Some(&i) = index.get(&tid) else { continue };
        let d: i64 = r.get(1)?;
        let blob: Vec<u8> = r.get(2)?;
        if dim == 0 {
            dim = d as usize;
            data = vec![0f32; n * dim];
        }
        if d as usize != dim || blob.len() != dim * 4 {
            continue;
        }
        let row = &mut data[i * dim..(i + 1) * dim];
        for (k, ch) in blob.chunks_exact(4).enumerate() {
            row[k] = f32::from_le_bytes(ch.try_into().unwrap());
        }
        unit(row);
    }
    Ok((dim, data))
}

pub fn build(c: &Connection, order: &[(i64, String)], space: &str) -> summit_core::Result<Matrix> {
    let index: HashMap<i64, usize> = order.iter().enumerate().map(|(i, (t, _))| (*t, i)).collect();
    let n = order.len();
    let parts: Vec<(usize, Vec<f32>)> =
        kinds(space).iter().map(|k| load_kind(c, k, &index, n)).collect::<summit_core::Result<_>>()?;
    let dim: usize = parts.iter().map(|p| p.0).sum();
    let scale = 1.0 / (parts.len() as f32).sqrt();
    let mut data = vec![0f32; n * dim.max(1)];
    let mut off = 0;
    for (d, v) in &parts {
        if *d == 0 {
            continue;
        }
        for i in 0..n {
            for k in 0..*d {
                data[i * dim + off + k] = v[i * d + k] * scale;
            }
        }
        off += d;
    }
    Ok(Matrix { n, dim: dim.max(1), data })
}

/// Matrices per space, rebuilt when the library order or the embeddings change.
#[derive(Default)]
pub struct Spaces {
    cache: Mutex<HashMap<String, (String, Arc<Matrix>)>>,
}

impl Spaces {
    pub fn get(&self, c: &Connection, order: &[(i64, String)], space: &str) -> summit_core::Result<Arc<Matrix>> {
        let space = if ["clap", "effnet", "combined"].contains(&space) { space } else { DEFAULT_SPACE };
        let (cnt, upd): (i64, Option<i64>) =
            c.query_row("SELECT count(*), max(updated_at) FROM embeddings", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let key = format!("{}:{}:{}:{cnt}:{upd:?}", order.len(), order.first().map(|o| o.0).unwrap_or(0), order.last().map(|o| o.0).unwrap_or(0));
        if let Some((k, m)) = self.cache.lock().unwrap().get(space) {
            if *k == key {
                return Ok(m.clone());
            }
        }
        let m = Arc::new(build(c, order, space)?);
        self.cache.lock().unwrap().insert(space.to_string(), (key, m.clone()));
        Ok(m)
    }
}

fn top(sims: &[f32], k: usize) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..sims.len()).collect();
    idx.sort_by(|a, b| sims[*b].partial_cmp(&sims[*a]).unwrap_or(std::cmp::Ordering::Equal));
    idx.truncate(k);
    idx
}

pub fn neighbors(m: &Matrix, i: usize, k: usize) -> Vec<usize> {
    if i >= m.n {
        return vec![];
    }
    let mut s = m.sims(m.row(i));
    s[i] = -2.0;
    top(&s, k)
}

pub fn suggest(m: &Matrix, rows: &[usize], k: usize) -> Vec<usize> {
    if rows.is_empty() {
        return vec![];
    }
    let mut mean = vec![0f32; m.dim];
    for &r in rows {
        m.row(r).iter().zip(mean.iter_mut()).for_each(|(a, b)| *b += a);
    }
    unit(&mut mean);
    let mut s = m.sims(&mean);
    for &r in rows {
        s[r] = -2.0;
    }
    top(&s, k)
}

/// xorshift64*, seeded from the system.
pub struct Rng(u64);
impl Rng {
    pub fn new() -> Rng {
        let mut b = [0u8; 8];
        let _ = getrandom::fill(&mut b);
        Rng(u64::from_le_bytes(b) | 1)
    }
    pub fn next_f64(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545F4914F6CDD1D) >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = (self.next_f64() * (i + 1) as f64) as usize;
            v.swap(i, j.min(i));
        }
    }
    /// A weighted random permutation (numpy `choice(n, n, replace=False, p=w)`; Efraimidis–Spirakis keys).
    pub fn weighted_order(&mut self, w: &[f64]) -> Vec<usize> {
        let mut keys: Vec<(f64, usize)> =
            w.iter().enumerate().map(|(i, &wi)| (self.next_f64().max(1e-300).ln() / wi.max(1e-12), i)).collect();
        keys.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        keys.into_iter().map(|k| k.1).collect()
    }
}

/// n picks from pool, weighted, one per group in turn so a single region can't fill the list (server.py `_spread`).
fn spread(pool: &[usize], w: &[f64], groups: &[i64], n: usize, rng: &mut Rng) -> Vec<usize> {
    let mut by: Vec<(i64, Vec<usize>)> = vec![];
    for k in rng.weighted_order(w) {
        match by.iter_mut().find(|(g, _)| *g == groups[k]) {
            Some((_, l)) => l.push(pool[k]),
            None => by.push((groups[k], vec![pool[k]])),
        }
    }
    let mut lanes: Vec<Vec<usize>> = by.into_iter().map(|(_, l)| l).collect();
    rng.shuffle(&mut lanes);
    let mut out = vec![];
    let mut at = vec![0usize; lanes.len()];
    while out.len() < n && lanes.iter().zip(&at).any(|(l, a)| *a < l.len()) {
        for (l, a) in lanes.iter().zip(at.iter_mut()) {
            if *a < l.len() && out.len() < n {
                out.push(l[*a]);
                *a += 1;
            }
        }
    }
    rng.shuffle(&mut out);
    out
}

const DISCOVER_DAYS: f64 = 30.0;
const HALF_LIFE: f64 = 7.0 * 86400.0;

/// Two fresh samplings around recent listening (server.py `discover`): far (least like anything played) and near
/// (close to it, never played or liked). Without plays, Liked stands in.
pub fn discover(c: &Connection, order: &[(i64, String)], m: &Matrix, space: &str, n: usize, exclude: &[usize]) -> summit_core::Result<Value> {
    let n = n.clamp(1, 100);
    if order.is_empty() {
        return Ok(json!({"near": [], "far": [], "basis": null}));
    }
    let idx: HashMap<i64, usize> = order.iter().enumerate().map(|(i, (t, _))| (*t, i)).collect();
    let now = crate::lan::now_s();
    let rows: Vec<(i64, i64)> = c
        .prepare_cached("SELECT track_id, at FROM plays WHERE at > ? ORDER BY at DESC LIMIT 500")?
        .query_map([((now - DISCOVER_DAYS * 86400.0) * 1000.0) as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut basis = "plays";
    let mut w: Vec<(usize, f64)> = vec![];
    for (t, at) in &rows {
        if let Some(&k) = idx.get(t) {
            let add = 0.5f64.powf((now - *at as f64 / 1000.0) / HALF_LIFE);
            match w.iter_mut().find(|x| x.0 == k) {
                Some(x) => x.1 += add,
                None => w.push((k, add)),
            }
        }
    }
    let liked: Vec<usize> = c
        .prepare_cached("SELECT track_id FROM likes")?
        .query_map([], |r| r.get::<_, i64>(0))?
        .filter_map(|r| r.ok().and_then(|t| idx.get(&t).copied()))
        .collect();
    if w.is_empty() {
        basis = "liked";
        w = liked.iter().map(|&k| (k, 1.0)).collect();
    }
    if w.is_empty() {
        return Ok(json!({"near": [], "far": [], "basis": null}));
    }
    let played: HashSet<usize> = c
        .prepare_cached("SELECT DISTINCT track_id FROM plays")?
        .query_map([], |r| r.get::<_, i64>(0))?
        .filter_map(|r| r.ok().and_then(|t| idx.get(&t).copied()))
        .collect();
    let cluster: HashMap<i64, i64> = c
        .prepare_cached("SELECT track_id, COALESCE(cluster, -1) FROM map_points WHERE space = ?")?
        .query_map([space], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let wmax = w.iter().map(|x| x.1).fold(0.0, f64::max);
    let nn = order.len();
    // closeness of every track to recent listening: best weighted cosine to any seed
    let mut close = vec![f64::MIN; nn];
    for &(s, sw) in &w {
        let f = 0.5 + 0.5 * sw / wmax;
        for (i, v) in m.sims(m.row(s)).into_iter().enumerate() {
            close[i] = close[i].max(v as f64 * f);
        }
    }
    let groups: Vec<i64> = order.iter().map(|(t, _)| cluster.get(t).copied().unwrap_or(0)).collect();
    let mut rng = Rng::new();
    let seeds: HashSet<usize> = w.iter().map(|x| x.0).collect();
    let skip: HashSet<usize> = exclude.iter().copied().chain(seeds.iter().copied()).collect();
    let mut rank: Vec<usize> = (0..nn).collect();
    rank.sort_by(|a, b| close[*a].partial_cmp(&close[*b]).unwrap_or(std::cmp::Ordering::Equal));
    let mut far_pool: Vec<usize> = rank.iter().take((n * 6).max(nn / 8)).copied().filter(|k| !skip.contains(k)).collect();
    if far_pool.is_empty() {
        far_pool = rank.iter().take(n * 6).copied().filter(|k| !seeds.contains(k)).collect();
    }
    let far_w: Vec<f64> = far_pool.iter().map(|&k| 1.0 - close[k] + 1e-3).collect();
    let known: HashSet<usize> = played.iter().chain(liked.iter()).chain(seeds.iter()).copied().collect();
    let near_rank: Vec<usize> = rank.iter().rev().copied().filter(|k| !known.contains(k)).collect();
    let mut near_pool: Vec<usize> = near_rank.iter().take((n * 6).max(nn / 10)).copied().filter(|k| !skip.contains(k)).collect();
    if near_pool.is_empty() {
        near_pool = near_rank.iter().take(n * 6).copied().collect();
    }
    let near_w: Vec<f64> = near_pool.iter().map(|&k| close[k].max(0.0).powi(4) + 1e-3).collect();
    let far_g: Vec<i64> = far_pool.iter().map(|&k| groups[k]).collect();
    let near_g: Vec<i64> = near_pool.iter().map(|&k| groups[k]).collect();
    let mut sw = w.clone();
    sw.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    Ok(json!({
        "far": spread(&far_pool, &far_w, &far_g, n, &mut rng),
        "near": spread(&near_pool, &near_w, &near_g, n, &mut rng),
        "basis": {"kind": basis, "tracks": sw.iter().take(200).map(|x| x.0).collect::<Vec<_>>(), "plays": rows.len(), "days": DISCOVER_DAYS as i64},
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbors_and_suggest() {
        // three 2-d rows: 0 and 1 close, 2 orthogonal
        let m = Matrix { n: 3, dim: 2, data: vec![1.0, 0.0, 0.9, 0.1, 0.0, 1.0] };
        assert_eq!(neighbors(&m, 0, 2), vec![1, 2]);
        assert_eq!(suggest(&m, &[2], 1), vec![1]);
    }

    #[test]
    fn spread_takes_from_each_group() {
        let mut rng = Rng::new();
        let pool = vec![10, 11, 12, 20, 21];
        let groups = vec![1, 1, 1, 2, 2];
        let out = spread(&pool, &[1.0; 5], &groups, 2, &mut rng);
        assert_eq!(out.len(), 2);
        assert!(out.iter().any(|x| *x >= 20) && out.iter().any(|x| *x < 20));
    }
}
