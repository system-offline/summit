//! numpy-compatible helpers: the Python prototype is the specification, so rounding, sorting,
//! medians and percentiles behave like numpy's (see each function).

/// `np.round` / Python `round()`: half to even.
#[inline]
pub fn rint(x: f64) -> f64 {
    x.round_ties_even()
}

/// `np.sum` of a contiguous 1-D float64 array (numpy's pairwise summation).
pub fn sum(a: &[f64]) -> f64 {
    sum_by(a.len(), &|i| a[i])
}

/// `np.sum` of the values `f(0..n)` without materialising them.
pub fn sum_by<F: Fn(usize) -> f64>(n: usize, f: &F) -> f64 {
    if n == 0 {
        return 0.0;
    }
    pairwise(f, 0, n)
}

fn pairwise<F: Fn(usize) -> f64>(f: &F, o: usize, n: usize) -> f64 {
    if n < 8 {
        // numpy starts from -0.0 so that a sum of negative zeros stays negative zero
        let mut r = -0.0;
        for i in 0..n {
            r += f(o + i);
        }
        r
    } else if n <= 128 {
        let mut r = [f(o), f(o + 1), f(o + 2), f(o + 3), f(o + 4), f(o + 5), f(o + 6), f(o + 7)];
        let m = n - n % 8;
        let mut i = 8;
        while i < m {
            for j in 0..8 {
                r[j] += f(o + i + j);
            }
            i += 8;
        }
        let mut res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        for i in m..n {
            res += f(o + i);
        }
        res
    } else {
        let mut n2 = n / 2;
        n2 -= n2 % 8;
        pairwise(f, o, n2) + pairwise(f, o + n2, n - n2)
    }
}

pub fn mean(a: &[f64]) -> f64 {
    if a.is_empty() {
        return f64::NAN;
    }
    sum(a) / a.len() as f64
}

/// `np.median` (the two middle values averaged for an even count; NaN for an empty input).
pub fn median(a: &[f64]) -> f64 {
    let mut v = a.to_vec();
    median_mut(&mut v)
}

pub fn median_mut(v: &mut [f64]) -> f64 {
    let n = v.len();
    if n == 0 {
        return f64::NAN;
    }
    let h = n / 2;
    let (lo, m, _) = v.select_nth_unstable_by(h, |a, b| a.total_cmp(b));
    let m = *m;
    if n % 2 == 1 {
        m
    } else {
        let l = lo.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        (l + m) / 2.0
    }
}

/// `np.median` of a float32 array (the mean of the two middle values is taken in float32).
pub fn median_f32(a: &[f32]) -> f32 {
    let mut v = a.to_vec();
    let n = v.len();
    if n == 0 {
        return f32::NAN;
    }
    let h = n / 2;
    let (lo, m, _) = v.select_nth_unstable_by(h, |a, b| a.total_cmp(b));
    let m = *m;
    if n % 2 == 1 {
        m
    } else {
        let l = lo.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        (l + m) / 2.0
    }
}

/// `np.percentile(a, q)` (linear interpolation, numpy's `_lerp`).
pub fn percentile(a: &[f64], q: f64) -> f64 {
    let n = a.len();
    if n == 0 {
        return f64::NAN;
    }
    let vi = (n - 1) as f64 * (q / 100.0);
    let lo = vi.floor();
    let t = vi - lo;
    let i = (lo as usize).min(n - 1);
    let mut v = a.to_vec();
    let (_, x, above) = v.select_nth_unstable_by(i, |a, b| a.total_cmp(b));
    let x = *x;
    let y = if i + 1 < n { above.iter().cloned().fold(f64::INFINITY, f64::min) } else { x };
    let d = y - x;
    if t >= 0.5 {
        y - d * (1.0 - t)
    } else {
        x + d * t
    }
}

#[inline]
fn less(a: f64, b: f64) -> bool {
    a < b || (b.is_nan() && !a.is_nan())
}

/// `np.argsort(v)` with numpy's default kind (its introsort on indices, `aquicksort`), so that
/// equal keys come out in the same order as in the prototype.
pub fn argsort(v: &[f64]) -> Vec<usize> {
    let num = v.len();
    let mut t: Vec<usize> = (0..num).collect();
    if num < 2 {
        return t;
    }
    const SMALL: isize = 15;
    let mut stack: Vec<(isize, isize, i32)> = Vec::new();
    let (mut pl, mut pr) = (0isize, num as isize - 1);
    let mut cdepth = (usize::BITS - 1 - num.leading_zeros()) as i32 * 2;
    loop {
        if cdepth < 0 {
            heapsort(v, &mut t[pl as usize..=pr as usize]);
        } else {
            while pr - pl > SMALL {
                let pm = pl + ((pr - pl) >> 1);
                if less(v[t[pm as usize]], v[t[pl as usize]]) {
                    t.swap(pm as usize, pl as usize);
                }
                if less(v[t[pr as usize]], v[t[pm as usize]]) {
                    t.swap(pr as usize, pm as usize);
                }
                if less(v[t[pm as usize]], v[t[pl as usize]]) {
                    t.swap(pm as usize, pl as usize);
                }
                let vp = v[t[pm as usize]];
                let mut pi = pl;
                let mut pj = pr - 1;
                t.swap(pm as usize, pj as usize);
                loop {
                    loop {
                        pi += 1;
                        if !less(v[t[pi as usize]], vp) {
                            break;
                        }
                    }
                    loop {
                        pj -= 1;
                        if !less(vp, v[t[pj as usize]]) {
                            break;
                        }
                    }
                    if pi >= pj {
                        break;
                    }
                    t.swap(pi as usize, pj as usize);
                }
                t.swap(pi as usize, (pr - 1) as usize);
                // the larger partition goes on the stack
                cdepth -= 1;
                if pi - pl < pr - pi {
                    stack.push((pi + 1, pr, cdepth));
                    pr = pi - 1;
                } else {
                    stack.push((pl, pi - 1, cdepth));
                    pl = pi + 1;
                }
            }
            // insertion sort
            let mut pi = pl + 1;
            while pi <= pr {
                let vi = t[pi as usize];
                let vp = v[vi];
                let mut pj = pi;
                while pj > pl && less(vp, v[t[(pj - 1) as usize]]) {
                    t[pj as usize] = t[(pj - 1) as usize];
                    pj -= 1;
                }
                t[pj as usize] = vi;
                pi += 1;
            }
        }
        match stack.pop() {
            Some((l, r, d)) => {
                pl = l;
                pr = r;
                cdepth = d;
            }
            None => break,
        }
    }
    t
}

fn heapsort(v: &[f64], t: &mut [usize]) {
    let mut n = t.len();
    if n < 2 {
        return;
    }
    // 1-based heap indices as in numpy's aheapsort
    let mut l = n >> 1;
    while l > 0 {
        let tmp = t[l - 1];
        let (mut i, mut j) = (l, l << 1);
        while j <= n {
            if j < n && less(v[t[j - 1]], v[t[j]]) {
                j += 1;
            }
            if less(v[tmp], v[t[j - 1]]) {
                t[i - 1] = t[j - 1];
                i = j;
                j += j;
            } else {
                break;
            }
        }
        t[i - 1] = tmp;
        l -= 1;
    }
    while n > 1 {
        let tmp = t[n - 1];
        t[n - 1] = t[0];
        n -= 1;
        let (mut i, mut j) = (1usize, 2usize);
        while j <= n {
            if j < n && less(v[t[j - 1]], v[t[j]]) {
                j += 1;
            }
            if less(v[tmp], v[t[j - 1]]) {
                t[i - 1] = t[j - 1];
                i = j;
                j += j;
            } else {
                break;
            }
        }
        t[i - 1] = tmp;
    }
}

/// `np.argsort(-v)`.
pub fn argsort_desc(v: &[f64]) -> Vec<usize> {
    let neg: Vec<f64> = v.iter().map(|x| -x).collect();
    argsort(&neg)
}

/// `np.argmax` (first maximum). 0 for an empty slice.
pub fn argmax(a: &[f64]) -> usize {
    let mut k = 0;
    for i in 1..a.len() {
        if a[i] > a[k] {
            k = i;
        }
    }
    k
}

pub fn argmax_f32(a: &[f32]) -> usize {
    let mut k = 0;
    for i in 1..a.len() {
        if a[i] > a[k] {
            k = i;
        }
    }
    k
}

/// `np.argmin` (first minimum).
pub fn argmin(a: &[f64]) -> usize {
    let mut k = 0;
    for i in 1..a.len() {
        if a[i] < a[k] {
            k = i;
        }
    }
    k
}

/// `np.searchsorted(a, v)` (side "left").
pub fn searchsorted(a: &[f64], v: f64) -> usize {
    a.partition_point(|&x| x < v)
}

/// `np.searchsorted(a, v, "right")`.
pub fn searchsorted_right(a: &[f64], v: f64) -> usize {
    a.partition_point(|&x| x <= v)
}

/// `np.arange(start, stop, step)` for floats. numpy fills it as `start + i * d` with
/// `d = (start + step) - start`, which is not always exactly `step`.
pub fn arange(start: f64, stop: f64, step: f64) -> Vec<f64> {
    let n = ((stop - start) / step).ceil().max(0.0) as usize;
    let d = (start + step) - start;
    (0..n).map(|i| if i == 1 { start + step } else { start + i as f64 * d }).collect()
}

/// `np.linspace(start, stop, num)`.
pub fn linspace(start: f64, stop: f64, num: usize) -> Vec<f64> {
    if num == 0 {
        return vec![];
    }
    if num == 1 {
        return vec![start];
    }
    let step = (stop - start) / (num - 1) as f64;
    let mut y: Vec<f64> = (0..num).map(|i| i as f64 * step + start).collect();
    y[num - 1] = stop;
    y
}

/// `np.interp(x, xp, fp)` for one x (clamped at the ends).
pub fn interp(x: f64, xp: &[f64], fp: &[f64]) -> f64 {
    let n = xp.len();
    if x <= xp[0] {
        return fp[0];
    }
    if x >= xp[n - 1] {
        return fp[n - 1];
    }
    let j = searchsorted_right(xp, x) - 1;
    if x == xp[j] {
        return fp[j];
    }
    let slope = (fp[j + 1] - fp[j]) / (xp[j + 1] - xp[j]);
    slope * (x - xp[j]) + fp[j]
}

/// Python / numpy `%` for integers (result has the sign of the divisor).
#[inline]
pub fn pymod(a: i64, b: i64) -> i64 {
    a.rem_euclid(b)
}

/// Python `round(x, digits)` for JSON output.
pub fn round_to(x: f64, digits: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    format!("{:.*}", digits, x).parse().unwrap_or(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference values from numpy 2.5.

    #[test]
    fn sum_is_numpys_pairwise_sum() {
        for (n, want) in [(7usize, 2.5928571428571425), (130, 5.4485913382659765), (1000, 7.485470860550345), (4097, 8.895347978001228)] {
            let v: Vec<f64> = (0..n).map(|i| 1.0 / (1.0 + i as f64)).collect();
            assert_eq!(sum(&v), want, "n = {n}");
        }
    }

    #[test]
    fn argsort_orders_ties_like_numpy() {
        let v: Vec<f64> = (0..100).map(|i| ((i * 7919) % 13) as f64).collect();
        let want = [
            0, 26, 39, 91, 52, 78, 13, 65, 46, 20, 98, 59, 33, 72, 7, 85, 27, 53, 79, 40, 92, 1, 66, 14, 60, 73, 47, 86, 34, 99, 21, 8, 15, 54,
            80, 41, 2, 67, 28, 93, 61, 35, 87, 9, 22, 48, 74, 68, 16, 55, 94, 3, 81, 29, 42, 75, 10, 23, 62, 88, 36, 49, 82, 4, 69, 95, 30, 43,
            56, 17, 63, 24, 11, 89, 50, 76, 37, 5, 83, 18, 57, 31, 70, 96, 44, 38, 90, 25, 12, 51, 77, 64, 45, 19, 6, 32, 71, 58, 97, 84,
        ];
        assert_eq!(argsort(&v), want);
        let v: Vec<f64> = (0..3000).map(|i| ((i * 7919) % 17) as f64).collect();
        let chk: u64 = argsort(&v).iter().enumerate().map(|(k, &i)| (k as u64 + 1) * i as u64).sum();
        assert_eq!(chk, 6745906002);
    }

    #[test]
    fn rounding_percentile_median_arange() {
        assert_eq!((rint(0.5), rint(1.5), rint(2.5), rint(-0.5), rint(-1.5)), (0.0, 2.0, 2.0, -0.0, -2.0));
        let v: Vec<f64> = (0..48).map(|i| 0.1 * (i * i) as f64).collect();
        assert_eq!(percentile(&v, 75.0), 124.275);
        let v: Vec<f64> = (0..1000).map(|i| 0.1 * i as f64).collect();
        assert_eq!(percentile(&v, 99.0), 98.90100000000001);
        assert_eq!(median(&[3.0, 1.0, 2.0, 10.0]), 2.5);
        assert_eq!(median_f32(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(arange(0.2809023292616441, 10.0, 4.0), vec![0.2809023292616441, 4.280902329261644, 8.280902329261645]);
        let e = arange(-60.37 - 0.5, 60.37 + 1.0, 1.0);
        assert_eq!((e.len(), e[57]), (123, -3.8699999999999974));
        assert_eq!(interp(1.5, &[0.0, 1.0, 2.0], &[0.0, 10.0, 30.0]), 20.0);
        assert_eq!((interp(-1.0, &[0.0, 1.0], &[5.0, 6.0]), interp(9.0, &[0.0, 1.0], &[5.0, 6.0])), (5.0, 6.0));
        assert_eq!((pymod(-1, 4), pymod(5, 4)), (3, 1));
    }
}
