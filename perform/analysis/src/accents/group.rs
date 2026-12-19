//! Recurring-motif grouping: accents whose sound templates match (cosine similarity) get the same
//! group id, so a track's signature stab is one group and every repeat is linked.

/// Greedy leader clustering with centroid update, then one reassignment pass.
/// `items` = (template, weight); returns a cluster index per item.
pub fn cluster(items: &[(&[f32], f32)], threshold: f32) -> Vec<usize> {
    let n = items.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| items[b].1.partial_cmp(&items[a].1).unwrap_or(std::cmp::Ordering::Equal));
    let mut cents: Vec<Vec<f32>> = vec![];
    let mut sums: Vec<Vec<f32>> = vec![];
    let mut assign = vec![usize::MAX; n];
    let cos = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    let renorm = |s: &[f32]| {
        let nrm = s.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
        s.iter().map(|v| v / nrm).collect::<Vec<f32>>()
    };
    for &i in &order {
        let t = items[i].0;
        let best = cents.iter().enumerate().map(|(c, v)| (c, cos(t, v))).fold((usize::MAX, -1f32), |a, b| if b.1 > a.1 { b } else { a });
        if best.1 >= threshold {
            assign[i] = best.0;
            for (s, v) in sums[best.0].iter_mut().zip(t) {
                *s += *v;
            }
            cents[best.0] = renorm(&sums[best.0]);
        } else {
            assign[i] = cents.len();
            cents.push(t.to_vec());
            sums.push(t.to_vec());
        }
    }
    // reassign to the final centroids
    for i in 0..n {
        let t = items[i].0;
        let best = cents.iter().enumerate().map(|(c, v)| (c, cos(t, v))).fold((usize::MAX, -1f32), |a, b| if b.1 > a.1 { b } else { a });
        if best.1 >= threshold {
            assign[i] = best.0;
        }
    }
    assign
}

/// "A", "B", … "Z", "AA", "AB", …
pub fn letter(mut i: usize) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (i % 26) as u8);
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap()
}
