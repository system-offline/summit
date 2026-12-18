//! Placing new tracks on the existing map without moving anything already there.
//!
//! The Python helper laid the map out with UMAP (2D + 3D) and HDBSCAN families / sub-clusters over the whole
//! library. A new track is placed the way UMAP's `transform` initialises a new point: its k = 15 nearest placed
//! neighbours in the space's embedding (cosine), with UMAP's smooth-kNN membership weights
//! (exp(−(d − ρ)/σ), σ chosen so the weights sum to log2 k), and the weighted mean of their 2D and 3D positions.
//! Its sub-cluster is the neighbours' weighted vote and its family that sub-cluster's family, so regions grow
//! with the library instead of being recomputed. Existing points and names never change.

use std::collections::HashMap;

use rusqlite::{params, Connection};
use serde::Serialize;

use crate::index::{top_k, Index};

pub const K: usize = 15;

#[derive(Debug, Clone, Copy, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
    pub x3: Option<f64>,
    pub y3: Option<f64>,
    pub z3: Option<f64>,
    pub cluster: Option<i64>,
    pub family: Option<i64>,
}

pub fn points(c: &Connection, space: &str) -> rusqlite::Result<HashMap<i64, Point>> {
    let mut st = c.prepare("SELECT track_id, x, y, x3, y3, z3, cluster, family FROM map_points WHERE space = ?")?;
    let v = st
        .query_map([space], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                Point { x: r.get(1)?, y: r.get(2)?, x3: r.get(3)?, y3: r.get(4)?, z3: r.get(5)?, cluster: r.get(6)?, family: r.get(7)? },
            ))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    Ok(v)
}

/// UMAP's smooth kNN membership weights for distances sorted ascending.
pub fn membership(d: &[f64]) -> Vec<f64> {
    if d.is_empty() {
        return vec![];
    }
    let rho = d.iter().copied().find(|x| *x > 0.0).unwrap_or(0.0);
    let target = (d.len() as f64).log2();
    let (mut lo, mut hi, mut mid) = (0.0f64, f64::INFINITY, 1.0f64);
    for _ in 0..64 {
        let s: f64 = d.iter().map(|x| (-(x - rho).max(0.0) / mid).exp()).sum();
        if (s - target).abs() < 1e-5 {
            break;
        }
        if s > target {
            hi = mid;
            mid = (lo + hi) / 2.0;
        } else {
            lo = mid;
            mid = if hi.is_infinite() { mid * 2.0 } else { (lo + hi) / 2.0 };
        }
    }
    let sigma = mid.max(1e-3 * d.iter().sum::<f64>() / d.len() as f64).max(1e-12);
    d.iter().map(|x| (-(x - rho).max(0.0) / sigma).exp()).collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct Placement {
    pub x: f64,
    pub y: f64,
    pub xyz: Option<[f64; 3]>,
    pub cluster: Option<i64>,
    pub family: Option<i64>,
    /// the neighbours it was placed by (uid, cosine, weight), for the "why" view
    pub neighbours: Vec<(String, f64, f64)>,
}

/// Place row `i` of the index in `space` from the placed rows (`placed[k]` = Some(point)).
pub fn place(ix: &Index, space: &str, i: usize, placed: &[Option<Point>], cluster_family: &HashMap<i64, i64>) -> Option<Placement> {
    let m = ix.spaces.get(space)?;
    let q = m.row(i);
    if q.iter().all(|x| *x == 0.0) {
        return None;
    }
    let sims = m.dots(q);
    let nb = top_k(&sims, K, |j| j != i && placed[j].is_some());
    if nb.is_empty() {
        return None;
    }
    let d: Vec<f64> = nb.iter().map(|&j| (1.0 - sims[j] as f64).max(0.0)).collect();
    let w = membership(&d);
    let ws: f64 = w.iter().sum::<f64>().max(1e-12);
    let (mut x, mut y) = (0.0, 0.0);
    let (mut p3, mut w3) = ([0.0f64; 3], 0.0);
    let mut votes: HashMap<i64, f64> = HashMap::new();
    let mut fvotes: HashMap<i64, f64> = HashMap::new();
    for (&j, &wj) in nb.iter().zip(&w) {
        let p = placed[j].unwrap();
        x += p.x * wj / ws;
        y += p.y * wj / ws;
        if let (Some(a), Some(b), Some(c)) = (p.x3, p.y3, p.z3) {
            p3[0] += a * wj;
            p3[1] += b * wj;
            p3[2] += c * wj;
            w3 += wj;
        }
        if let Some(c) = p.cluster {
            *votes.entry(c).or_default() += wj;
        }
        if let Some(f) = p.family {
            *fvotes.entry(f).or_default() += wj;
        }
    }
    let best = |v: &HashMap<i64, f64>| v.iter().max_by(|a, b| a.1.partial_cmp(b.1).unwrap().then(b.0.cmp(a.0))).map(|(k, _)| *k);
    let cluster = best(&votes);
    let family = cluster.and_then(|c| cluster_family.get(&c).copied()).or_else(|| best(&fvotes));
    Some(Placement {
        x,
        y,
        xyz: (w3 > 0.0).then(|| [p3[0] / w3, p3[1] / w3, p3[2] / w3]),
        cluster,
        family,
        neighbours: nb.iter().zip(&w).map(|(&j, &wj)| (ix.uids[j].clone(), sims[j] as f64, wj / ws)).collect(),
    })
}

fn cluster_families(c: &Connection, space: &str) -> rusqlite::Result<HashMap<i64, i64>> {
    let mut st = c.prepare("SELECT region, parent FROM map_regions WHERE space = ? AND level = 'cluster' AND parent IS NOT NULL")?;
    let v = st.query_map([space], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<HashMap<_, _>>>()?;
    Ok(v)
}

#[derive(Debug, Default, Serialize)]
pub struct LayoutReport {
    pub placed: HashMap<String, usize>,
    pub skipped_empty_map: Vec<String>,
    pub ms: f64,
}

/// Place every indexed track that has no point yet in each space (only the given tracks if `only` is set).
/// Spaces with no points at all are skipped (the first map needs a full layout).
pub fn place_unplaced(c: &rusqlite::Transaction, ix: &Index, only: Option<&[i64]>) -> rusqlite::Result<LayoutReport> {
    let t0 = std::time::Instant::now();
    let mut rep = LayoutReport::default();
    for space in ix.spaces.keys() {
        let pts = points(c, space)?;
        if pts.is_empty() {
            rep.skipped_empty_map.push(space.clone());
            continue;
        }
        let cf = cluster_families(c, space)?;
        let placed: Vec<Option<Point>> = ix.ids.iter().map(|id| pts.get(id).copied()).collect();
        let todo: Vec<usize> = (0..ix.ids.len())
            .filter(|&i| placed[i].is_none() && only.is_none_or(|o| o.contains(&ix.ids[i])))
            .collect();
        let mut n = 0;
        for i in todo {
            if let Some(p) = place(ix, space, i, &placed, &cf) {
                let [x3, y3, z3] = p.xyz.map(|v| v.map(Some)).unwrap_or([None, None, None]);
                c.execute(
                    "INSERT INTO map_points (space, track_id, x, y, x3, y3, z3, cluster, family) VALUES (?,?,?,?,?,?,?,?,?)
                     ON CONFLICT (space, track_id) DO NOTHING",
                    params![space, ix.ids[i], p.x, p.y, x3, y3, z3, p.cluster, p.family],
                )?;
                n += 1;
            }
        }
        rep.placed.insert(space.clone(), n);
    }
    rep.ms = t0.elapsed().as_secs_f64() * 1e3;
    Ok(rep)
}

#[derive(Debug, Serialize)]
pub struct Consistency {
    pub space: String,
    pub sample: usize,
    /// share of held-out tracks placed in their own sub-cluster / family
    pub cluster_agreement: f64,
    pub family_agreement: f64,
    /// median distance from the held-out track's real position, in map units (the map spans about ±10)
    pub median_error: f64,
    /// for scale: median distance between a track and its nearest map neighbour
    pub median_nn_distance: f64,
}

/// Leave-one-out check: hide placed tracks one at a time, place them from the rest, compare with where the full
/// UMAP/HDBSCAN layout put them.
pub fn consistency(c: &Connection, ix: &Index, space: &str, sample: usize) -> rusqlite::Result<Option<Consistency>> {
    let pts = points(c, space)?;
    if pts.is_empty() || !ix.spaces.contains_key(space) {
        return Ok(None);
    }
    let cf = cluster_families(c, space)?;
    let mut placed: Vec<Option<Point>> = ix.ids.iter().map(|id| pts.get(id).copied()).collect();
    let cand: Vec<usize> = (0..ix.ids.len()).filter(|&i| placed[i].is_some()).collect();
    let step = (cand.len() / sample.max(1)).max(1);
    let (mut ok_c, mut ok_f, mut n) = (0usize, 0usize, 0usize);
    let (mut errs, mut nnd) = (vec![], vec![]);
    for &i in cand.iter().step_by(step).take(sample) {
        let truth = placed[i].take().unwrap();
        if let Some(p) = place(ix, space, i, &placed, &cf) {
            n += 1;
            ok_c += (p.cluster == truth.cluster) as usize;
            ok_f += (p.family == truth.family) as usize;
            errs.push(((p.x - truth.x).powi(2) + (p.y - truth.y).powi(2)).sqrt());
            let nn = placed
                .iter()
                .flatten()
                .map(|q| ((q.x - truth.x).powi(2) + (q.y - truth.y).powi(2)).sqrt())
                .fold(f64::INFINITY, f64::min);
            nnd.push(nn);
        }
        placed[i] = Some(truth);
    }
    let med = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    Ok(Some(Consistency {
        space: space.to_string(),
        sample: n,
        cluster_agreement: ok_c as f64 / n.max(1) as f64,
        family_agreement: ok_f as f64 / n.max(1) as f64,
        median_error: med(&mut errs),
        median_nn_distance: med(&mut nnd),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn membership_sums_to_log2k() {
        let d = [0.1, 0.12, 0.2, 0.25, 0.3, 0.31, 0.4, 0.5];
        let w = membership(&d);
        assert!((w.iter().sum::<f64>() - 3.0).abs() < 1e-3);
        assert!((w[0] - 1.0).abs() < 1e-9);
        assert!(w.windows(2).all(|p| p[0] >= p[1]));
    }
}
