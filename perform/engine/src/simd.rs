//! [perf] Four floats at a time for the render loop: NEON on arm64, plain arrays elsewhere (which the
//! compiler vectorises where it can). Every operation is the plain IEEE one, never a fused
//! multiply-add, so a loop written with it gives exactly what its scalar form gives.

#[cfg(target_arch = "aarch64")]
use std::arch::aarch64::*;

#[cfg(target_arch = "aarch64")]
#[derive(Clone, Copy)]
pub struct V4(pub float32x4_t);
#[cfg(not(target_arch = "aarch64"))]
#[derive(Clone, Copy)]
pub struct V4(pub [f32; 4]);

macro_rules! op {
    ($tr:ident, $f:ident, $neon:ident, $o:tt) => {
        impl std::ops::$tr for V4 {
            type Output = V4;
            #[inline(always)]
            fn $f(self, b: V4) -> V4 {
                #[cfg(target_arch = "aarch64")]
                // SAFETY: NEON is baseline on aarch64.
                unsafe {
                    V4($neon(self.0, b.0))
                }
                #[cfg(not(target_arch = "aarch64"))]
                V4(std::array::from_fn(|i| self.0[i] $o b.0[i]))
            }
        }
    };
}
op!(Add, add, vaddq_f32, +);
op!(Sub, sub, vsubq_f32, -);
op!(Mul, mul, vmulq_f32, *);
op!(Div, div, vdivq_f32, /);

// SAFETY of the NEON calls below: baseline on aarch64; loads and stores go through fixed-size arrays.
#[allow(clippy::needless_return)]
impl V4 {
    #[inline(always)]
    pub fn new(a: [f32; 4]) -> V4 {
        #[cfg(target_arch = "aarch64")]
        return V4(unsafe { vld1q_f32(a.as_ptr()) });
        #[cfg(not(target_arch = "aarch64"))]
        return V4(a);
    }
    /// The first four of `s` (which must have them).
    #[inline(always)]
    pub fn load(s: &[f32]) -> V4 {
        V4::new(*s.first_chunk::<4>().unwrap())
    }
    #[inline(always)]
    pub fn store(self, s: &mut [f32]) {
        *s.first_chunk_mut::<4>().unwrap() = self.array();
    }
    #[inline(always)]
    pub fn splat(x: f32) -> V4 {
        #[cfg(target_arch = "aarch64")]
        return V4(unsafe { vdupq_n_f32(x) });
        #[cfg(not(target_arch = "aarch64"))]
        return V4([x; 4]);
    }
    #[inline(always)]
    pub fn array(self) -> [f32; 4] {
        #[cfg(target_arch = "aarch64")]
        {
            let mut a = [0f32; 4];
            unsafe { vst1q_f32(a.as_mut_ptr(), self.0) };
            return a;
        }
        #[cfg(not(target_arch = "aarch64"))]
        return self.0;
    }
    /// `[l, r, l, r]`
    #[inline(always)]
    pub fn pair(f: [f32; 2]) -> V4 {
        #[cfg(target_arch = "aarch64")]
        return V4(unsafe {
            let d = vld1_f32(f.as_ptr());
            vcombine_f32(d, d)
        });
        #[cfg(not(target_arch = "aarch64"))]
        return V4([f[0], f[1], f[0], f[1]]);
    }
    /// The first two lanes.
    #[inline(always)]
    pub fn low2(self) -> [f32; 2] {
        #[cfg(target_arch = "aarch64")]
        {
            let mut a = [0f32; 2];
            unsafe { vst1_f32(a.as_mut_ptr(), vget_low_f32(self.0)) };
            return a;
        }
        #[cfg(not(target_arch = "aarch64"))]
        return [self.0[0], self.0[1]];
    }
    /// `[a0, a1, b0, b1]`
    #[inline(always)]
    pub fn lo_lo(self, b: V4) -> V4 {
        #[cfg(target_arch = "aarch64")]
        return V4(unsafe { vcombine_f32(vget_low_f32(self.0), vget_low_f32(b.0)) });
        #[cfg(not(target_arch = "aarch64"))]
        return V4([self.0[0], self.0[1], b.0[0], b.0[1]]);
    }
    /// `[a0, a1, b2, b3]`
    #[inline(always)]
    pub fn lo_hi(self, b: V4) -> V4 {
        #[cfg(target_arch = "aarch64")]
        return V4(unsafe { vcombine_f32(vget_low_f32(self.0), vget_high_f32(b.0)) });
        #[cfg(not(target_arch = "aarch64"))]
        return V4([self.0[0], self.0[1], b.0[2], b.0[3]]);
    }
    /// `[a2, a3, b2, b3]`
    #[inline(always)]
    pub fn hi_hi(self, b: V4) -> V4 {
        #[cfg(target_arch = "aarch64")]
        return V4(unsafe { vcombine_f32(vget_high_f32(self.0), vget_high_f32(b.0)) });
        #[cfg(not(target_arch = "aarch64"))]
        return V4([self.0[2], self.0[3], b.0[2], b.0[3]]);
    }
    /// `[a0, b0, a1, b1]`
    #[inline(always)]
    pub fn zip_lo(self, b: V4) -> V4 {
        #[cfg(target_arch = "aarch64")]
        return V4(unsafe { vzip1q_f32(self.0, b.0) });
        #[cfg(not(target_arch = "aarch64"))]
        return V4([self.0[0], b.0[0], self.0[1], b.0[1]]);
    }
    /// `[a2, b2, a3, b3]`
    #[inline(always)]
    pub fn zip_hi(self, b: V4) -> V4 {
        #[cfg(target_arch = "aarch64")]
        return V4(unsafe { vzip2q_f32(self.0, b.0) });
        #[cfg(not(target_arch = "aarch64"))]
        return V4([self.0[2], b.0[2], self.0[3], b.0[3]]);
    }
    /// The larger of each (a NaN loses, as with `f32::max`).
    #[inline(always)]
    pub fn max(self, b: V4) -> V4 {
        #[cfg(target_arch = "aarch64")]
        return V4(unsafe { vmaxnmq_f32(self.0, b.0) });
        #[cfg(not(target_arch = "aarch64"))]
        return V4(std::array::from_fn(|i| self.0[i].max(b.0[i])));
    }
    #[inline(always)]
    pub fn abs(self) -> V4 {
        #[cfg(target_arch = "aarch64")]
        return V4(unsafe { vabsq_f32(self.0) });
        #[cfg(not(target_arch = "aarch64"))]
        return V4(self.0.map(f32::abs));
    }
    /// Lanes where `|self| < lim` become `other`'s.
    #[inline(always)]
    pub fn if_abs_lt(self, lim: V4, other: V4) -> V4 {
        #[cfg(target_arch = "aarch64")]
        return V4(unsafe { vbslq_f32(vcaltq_f32(self.0, lim.0), other.0, self.0) });
        #[cfg(not(target_arch = "aarch64"))]
        return V4(std::array::from_fn(|i| if self.0[i].abs() < lim.0[i] { other.0[i] } else { self.0[i] }));
    }
    /// Each lane: `a < b ? yes : no`.
    #[inline(always)]
    pub fn select_lt(a: V4, b: V4, yes: V4, no: V4) -> V4 {
        #[cfg(target_arch = "aarch64")]
        return V4(unsafe { vbslq_f32(vcltq_f32(a.0, b.0), yes.0, no.0) });
        #[cfg(not(target_arch = "aarch64"))]
        return V4(std::array::from_fn(|i| if a.0[i] < b.0[i] { yes.0[i] } else { no.0[i] }));
    }
    /// `fx::kit::flush` on each lane.
    #[inline(always)]
    pub fn flush(self) -> V4 {
        self.if_abs_lt(V4::splat(1e-20), V4::splat(0.0))
    }
}

/// Rows to columns.
#[inline(always)]
pub fn transpose(m: [V4; 4]) -> [V4; 4] {
    let (a, b, c, d) = (m[0].zip_lo(m[2]), m[0].zip_hi(m[2]), m[1].zip_lo(m[3]), m[1].zip_hi(m[3]));
    [a.zip_lo(c), a.zip_hi(c), b.zip_lo(d), b.zip_hi(d)]
}

/// `[l0, r0, l1, r1], [l2, r2, l3, r3]` to the lefts and the rights.
#[inline(always)]
pub fn deinterleave(a: V4, b: V4) -> [V4; 2] {
    let (x, y) = (a.zip_lo(b), a.zip_hi(b)); // l0 l2 r0 r2, l1 l3 r1 r3
    [x.zip_lo(y), x.zip_hi(y)]
}

/// The largest |sample| of each channel, interleaved stereo.
#[inline]
pub fn peak_stereo(x: &[f32]) -> [f32; 2] {
    let mut m = [V4::splat(0.0); 2];
    let c = x.chunks_exact(8);
    let rest = c.remainder();
    for v in c {
        m[0] = m[0].max(V4::load(v).abs());
        m[1] = m[1].max(V4::load(&v[4..]).abs());
    }
    let a = m[0].max(m[1]).array();
    let mut p = [a[0].max(a[2]), a[1].max(a[3])];
    for f in rest.chunks_exact(2) {
        p = [p[0].max(f[0].abs()), p[1].max(f[1].abs())];
    }
    p
}

/// The largest |sample|.
#[inline]
pub fn peak(x: &[f32]) -> f32 {
    let even = x.len() & !1;
    let p = peak_stereo(&x[..even]);
    let last = x[even..].iter().fold(0f32, |m, v| m.max(v.abs()));
    p[0].max(p[1]).max(last)
}

/// `dst += src`
#[inline]
pub fn add(dst: &mut [f32], src: &[f32]) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d += *s;
    }
}

/// `dst = src × g`, one gain a frame, interleaved stereo.
#[inline]
pub fn gain_into(dst: &mut [f32], src: &[f32], g: &[f32]) {
    for ((d, s), g) in dst.chunks_exact_mut(2).zip(src.chunks_exact(2)).zip(g) {
        d[0] = s[0] * g;
        d[1] = s[1] * g;
    }
}

/// `dst += src × g`, one gain a frame, interleaved stereo.
#[inline]
pub fn gain_add(dst: &mut [f32], src: &[f32], g: &[f32]) {
    for ((d, s), g) in dst.chunks_exact_mut(2).zip(src.chunks_exact(2)).zip(g) {
        d[0] += s[0] * g;
        d[1] += s[1] * g;
    }
}
