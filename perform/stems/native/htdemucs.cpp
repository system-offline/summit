// Summit: HTDemucs (Demucs v4, hybrid transformer) inference on MLX (Metal GPU), in C++.
//
// A line-by-line port of demucs-mlx 1.6.1 (MIT, github.com/ssmall256/demucs-mlx): mlx_htdemucs.py,
// mlx_hdemucs.py (HEncLayer / HDecLayer), mlx_demucs.py (DConv), mlx_transformer.py
// (CrossTransformerEncoder), mlx_layers.py (phased transposed convolutions), apply_mlx.py (shift
// trick, segments, overlap-add) and the torch-compatible STFT of mlx_spectro. Only the htdemucs
// configuration Summit ships is supported (checked on load): 4 sources, depth 4, 48 channels,
// nfft 4096, cac, 5 transformer layers at 512 dims, no norm in the encoder/decoder, 7.8 s segments.
//
// It reads the same safetensors file as demucs-mlx (keys "model_0.<module path>"), so the weights
// are shared and nothing is converted.
//
// Built by perform/stems/build.rs into libsummit_htdemucs.dylib against the prebuilt MLX runtime
// (tools/fetch-mlx.sh) and loaded by perform/stems with dlopen, so nothing links MLX until stems
// are actually separated.

#include "htdemucs.h"

#include <cmath>
#include <cstring>
#include <exception>
#include <map>
#include <memory>
#include <optional>
#include <sstream>
#include <string>
#include <unordered_map>
#include <vector>

#include "mlx/mlx.h"

namespace mx = mlx::core;
using mx::array;

namespace {

constexpr int kSources = 4;
constexpr int kChannels = 2;
constexpr int kSampleRate = 44100;
constexpr int kNfft = 4096;
constexpr int kHop = kNfft / 4;
constexpr int kDepth = 4;
constexpr int kTLayers = 5;
constexpr int kHeads = 8;
// segment = 39/5 s
constexpr int kSegment = (kSampleRate * 39) / 5;  // 343980

void set_err(char *err, size_t errlen, const std::string &msg) {
  if (!err || errlen == 0) return;
  size_t n = std::min(errlen - 1, msg.size());
  std::memcpy(err, msg.data(), n);
  err[n] = 0;
}

// ------------------------------------------------------------------ small ops

array gelu(const array &x) {
  // mlx.nn.gelu: x * (1 + erf(x / sqrt(2))) / 2
  return x * (1.0f + mx::erf(x / std::sqrt(2.0f))) / 2.0f;
}

array glu(const array &x, int axis) {
  auto p = mx::split(x, 2, axis);
  return p[0] * mx::sigmoid(p[1]);
}

// Pad the last axis.
array pad_last(const array &x, int left, int right) {
  std::vector<std::pair<int, int>> w(x.ndim(), {0, 0});
  w.back() = {left, right};
  return mx::pad(x, w);
}

// Slice the last axis [a, b).
array slice_last(const array &x, int a, int b) {
  mx::Shape start(x.ndim(), 0), stop = x.shape();
  start.back() = a;
  stop.back() = b;
  return mx::slice(x, start, stop);
}

// Slice axis `ax` [a, b).
array slice_axis(const array &x, int ax, int a, int b) {
  if (ax < 0) ax += x.ndim();
  mx::Shape start(x.ndim(), 0), stop = x.shape();
  start[ax] = a;
  stop[ax] = b;
  return mx::slice(x, start, stop);
}

// Torch-style reflect pad of the last axis (left: x[1..p], right: x[-p-1..-2], mirrored).
array reflect_pad_last(const array &x, int left, int right) {
  int n = x.shape(-1);
  std::vector<int32_t> idx;
  idx.reserve(n + left + right);
  for (int i = left; i >= 1; --i) idx.push_back(i);
  for (int i = 0; i < n; ++i) idx.push_back(i);
  for (int i = 0; i < right; ++i) idx.push_back(n - 2 - i);
  array ia(idx.data(), {(int)idx.size()}, mx::int32);
  return mx::take(x, ia, -1);
}

// demucs pad1d(mode="reflect") with its short-input handling.
array pad1d_reflect(array x, int left, int right) {
  int length = x.shape(-1);
  int max_pad = std::max(left, right);
  if (length <= max_pad) {
    int extra = max_pad - length + 1;
    int extra_right = std::min(right, extra);
    int extra_left = extra - extra_right;
    left -= extra_left;
    right -= extra_right;
    if (extra_left || extra_right) x = pad_last(x, extra_left, extra_right);
  }
  return reflect_pad_last(x, left, right);
}

array center_trim(const array &x, int ref) {
  int delta = x.shape(-1) - ref;
  if (delta < 0) throw std::runtime_error("center_trim: tensor shorter than reference");
  if (delta == 0) return x;
  int start = delta / 2;
  return slice_last(x, start, x.shape(-1) - (delta - start));
}

// A second GPU stream for the waveform branch, so it overlaps the spectral branch (demucs-mlx's
// thread_side_stream). MLX streams belong to the thread that made them: one per thread.
mx::Stream side_stream() {
  thread_local std::optional<mx::Stream> s;
  if (!s) s = mx::new_stream(mx::default_device());
  return *s;
}
bool g_side = true;

struct SideCtx {  // StreamContext on the side stream (or nothing when disabled)
  std::optional<mx::StreamContext> c;
  SideCtx() {
    if (g_side) c.emplace(side_stream());
  }
};

// ------------------------------------------------------------------ weights

struct Weights {
  std::unordered_map<std::string, array> m;
  const array &get(const std::string &k) const {
    auto it = m.find("model_0." + k);
    if (it == m.end()) throw std::runtime_error("missing weight: " + k);
    return it->second;
  }
  bool has(const std::string &k) const { return m.count("model_0." + k) > 0; }
};

// Conv1d in NCL (weights (O, K, I) as MLX stores them). k=1 unpadded convs use a fused GEMM,
// as demucs-mlx's _conv_channels_last.
array conv1d_ncl(const array &x, const array &w, const array &b, int stride = 1, int pad = 0,
                 int dil = 1) {
  array nlc = mx::transpose(x, {0, 2, 1});
  array y = (w.shape(1) == 1 && stride == 1 && pad == 0)
                ? mx::addmm(b, nlc, mx::transpose(mx::reshape(w, {w.shape(0), w.shape(2)})))
                : mx::conv1d(nlc, w, stride, pad, dil) + b;
  return mx::transpose(y, {0, 2, 1});
}

// Conv2d in NCHW (weights (O, KH, KW, I)).
array conv2d_nchw(const array &x, const array &w, const array &b, std::pair<int, int> stride,
                  std::pair<int, int> pad) {
  array nhwc = mx::transpose(x, {0, 2, 3, 1});
  array y = (w.shape(1) == 1 && w.shape(2) == 1 && stride == std::pair<int, int>{1, 1} &&
             pad == std::pair<int, int>{0, 0})
                ? mx::addmm(b, nhwc, mx::transpose(mx::reshape(w, {w.shape(0), w.shape(3)})))
                : mx::conv2d(nhwc, w, stride, pad) + b;
  return mx::transpose(y, {0, 3, 1, 2});
}

// Stride-4, kernel-8 transposed convolutions as four two-tap phases (mlx_layers.py).
struct PhasedConvTr1d {
  array w, b;
  int out;
  PhasedConvTr1d(const array &src, const array &bias) : w(src), b(bias), out(src.shape(0)) {
    std::vector<array> ph;
    for (int p = 0; p < 4; ++p) {
      array a = mx::squeeze(slice_axis(src, 1, p + 4, p + 5), 1);
      array c = mx::squeeze(slice_axis(src, 1, p, p + 1), 1);
      ph.push_back(mx::stack({a, c}, 1));
    }
    w = mx::concatenate(ph, 0);  // (4O, 2, I)
  }
  array operator()(const array &x) const {  // NCL -> NCL, length 4(L+1)
    int B = x.shape(0), L = x.shape(2);
    array nlc = mx::transpose(x, {0, 2, 1});
    array padded = mx::pad(nlc, {{0, 0}, {1, 1}, {0, 0}});
    array phases = mx::conv1d(padded, w);
    array joined = mx::reshape(phases, {B, 4 * (L + 1), out}) + b;
    return mx::transpose(joined, {0, 2, 1});
  }
};

struct PhasedConvTr2d {
  array w, b;
  int out;
  PhasedConvTr2d(const array &src, const array &bias) : w(src), b(bias), out(src.shape(0)) {
    std::vector<array> ph;
    for (int p = 0; p < 4; ++p) {
      array a = mx::reshape(slice_axis(src, 1, p + 4, p + 5), {src.shape(0), src.shape(3)});
      array c = mx::reshape(slice_axis(src, 1, p, p + 1), {src.shape(0), src.shape(3)});
      ph.push_back(mx::stack({a, c}, 1));
    }
    w = mx::reshape(mx::concatenate(ph, 0), {-1, 2, 1, src.shape(3)});  // (4O, 2, 1, I)
  }
  array operator()(const array &x) const {  // NCHW -> NCHW, H -> 4(H+1)
    int B = x.shape(0), F = x.shape(2), T = x.shape(3);
    array nhwc = mx::transpose(x, {0, 2, 3, 1});
    array padded = mx::pad(nhwc, {{0, 0}, {1, 1}, {0, 0}, {0, 0}});
    array phases = mx::conv2d(padded, w);
    array p5 = mx::reshape(phases, {B, F + 1, T, 4, out});
    array joined = mx::reshape(mx::transpose(p5, {0, 1, 3, 2, 4}), {B, 4 * (F + 1), T, out}) + b;
    return mx::transpose(joined, {0, 3, 1, 2});
  }
};

// ------------------------------------------------------------------ DConv (NLC chain)

struct DConvBlock {
  array w0, b0, n1w, n1b, w3t, b3, n2wa, n2wb, n2ba, n2bb, scale;
  int dil;
};

struct DConv {
  std::vector<DConvBlock> blocks;
  DConv(const Weights &W, const std::string &p) {
    for (int d = 0; d < 2; ++d) {
      std::string q = p + ".dconv.layers." + std::to_string(d) + ".layers.";
      const array &w3 = W.get(q + "3.conv.weight");  // (2C, 1, hidden)
      auto n2w = mx::split(W.get(q + "4.weight"), 2);
      auto n2b = mx::split(W.get(q + "4.bias"), 2);
      blocks.push_back(DConvBlock{
          W.get(q + "0.conv.weight"), W.get(q + "0.conv.bias"), W.get(q + "1.weight"),
          W.get(q + "1.bias"), mx::transpose(mx::reshape(w3, {w3.shape(0), w3.shape(2)})),
          W.get(q + "3.conv.bias"), n2w[0], n2w[1], n2b[0], n2b[1], W.get(q + "6.scale"), 1 << d});
    }
  }
  // x: NCL -> NCL
  array operator()(const array &x_ncl) const {
    array x = mx::transpose(x_ncl, {0, 2, 1});
    for (const auto &k : blocks) {
      int N = x.shape(0), L = x.shape(1);
      array h = mx::conv1d(x, k.w0, 1, k.dil, k.dil) + k.b0;
      int hidden = h.shape(-1);
      h = mx::reshape(mx::fast::layer_norm(mx::reshape(h, {N, 1, -1}), std::nullopt, std::nullopt,
                                           1e-5f),
                      {N, L, hidden});
      h = gelu(h * k.n1w + k.n1b);
      array o = mx::addmm(k.b3, h, k.w3t);
      int oc = o.shape(-1);
      o = mx::reshape(
          mx::fast::layer_norm(mx::reshape(o, {N, 1, -1}), std::nullopt, std::nullopt, 1e-5f),
          {N, L, oc});
      auto ab = mx::split(o, 2, -1);
      array a = ab[0] * k.n2wa + k.n2ba;
      array b = ab[1] * k.n2wb + k.n2bb;
      x = x + (a * mx::sigmoid(b)) * k.scale;
    }
    return mx::transpose(x, {0, 2, 1});
  }
};

// ------------------------------------------------------------------ encoder / decoder layers

struct EncFreq {  // HEncLayer, freq=True, norm off, rewrite 1x1 + GLU
  array cw, cb, rw, rb;
  DConv dconv;
  EncFreq(const Weights &W, const std::string &p)
      : cw(W.get(p + ".conv.conv.weight")), cb(W.get(p + ".conv.conv.bias")),
        rw(W.get(p + ".rewrite.conv.weight")), rb(W.get(p + ".rewrite.conv.bias")), dconv(W, p) {}
  array operator()(const array &x) const {
    array y = conv2d_nchw(x, cw, cb, {4, 1}, {2, 0});
    y = gelu(y);
    int B = y.shape(0), C = y.shape(1), Fr = y.shape(2), T = y.shape(3);
    y = mx::reshape(mx::transpose(y, {0, 2, 1, 3}), {-1, C, T});
    y = dconv(y);
    y = mx::transpose(mx::reshape(y, {B, Fr, C, T}), {0, 2, 1, 3});
    return glu(conv2d_nchw(y, rw, rb, {1, 1}, {0, 0}), 1);
  }
};

struct EncTime {  // HEncLayer, freq=False
  array cw, cb, rw, rb;
  DConv dconv;
  EncTime(const Weights &W, const std::string &p)
      : cw(W.get(p + ".conv.conv.weight")), cb(W.get(p + ".conv.conv.bias")),
        rw(W.get(p + ".rewrite.conv.weight")), rb(W.get(p + ".rewrite.conv.bias")), dconv(W, p) {}
  array operator()(array x) const {
    int le = x.shape(-1);
    if (le % 4 != 0) x = pad_last(x, 0, 4 - (le % 4));
    array y = gelu(conv1d_ncl(x, cw, cb, 4, 2));
    y = dconv(y);
    return glu(conv1d_ncl(y, rw, rb), 1);
  }
};

struct DecFreq {  // HDecLayer, freq=True, gated 3x3 rewrite, no norm
  array rw, rba, rbb;
  DConv dconv;
  PhasedConvTr2d tr;
  bool last;
  DecFreq(const Weights &W, const std::string &p, bool last_)
      : rw(W.get(p + ".rewrite.conv.weight")),
        rba(mx::split(W.get(p + ".rewrite.conv.bias"), 2)[0]),
        rbb(mx::split(W.get(p + ".rewrite.conv.bias"), 2)[1]), dconv(W, p),
        tr(W.get(p + ".conv_tr.conv.weight"), W.get(p + ".conv_tr.conv.bias")), last(last_) {}
  array operator()(const array &x0, const array &skip) const {
    array x = x0 + skip;
    array yc = mx::conv2d(mx::transpose(x, {0, 2, 3, 1}), rw, {1, 1}, {1, 1});
    auto ab = mx::split(yc, 2, -1);
    array y = mx::transpose((ab[0] + rba) * mx::sigmoid(ab[1] + rbb), {0, 3, 1, 2});
    int B = y.shape(0), C = y.shape(1), Fr = y.shape(2), T = y.shape(3);
    y = mx::reshape(mx::transpose(y, {0, 2, 1, 3}), {-1, C, T});
    y = dconv(y);
    y = mx::transpose(mx::reshape(y, {B, Fr, C, T}), {0, 2, 1, 3});
    array z = tr(y);
    z = slice_axis(z, 2, 2, z.shape(2) - 2);
    return last ? z : gelu(z);
  }
};

struct DecTime {  // HDecLayer, freq=False
  array rw, rb;
  DConv dconv;
  PhasedConvTr1d tr;
  bool last;
  DecTime(const Weights &W, const std::string &p, bool last_)
      : rw(W.get(p + ".rewrite.conv.weight")), rb(W.get(p + ".rewrite.conv.bias")), dconv(W, p),
        tr(W.get(p + ".conv_tr.conv.weight"), W.get(p + ".conv_tr.conv.bias")), last(last_) {}
  array operator()(const array &x0, const array &skip, int length) const {
    array x = x0 + skip;
    array y = glu(conv1d_ncl(x, rw, rb, 1, 1), 1);
    y = dconv(y);
    array z = tr(y);
    z = slice_last(z, 2, 2 + length);
    return last ? z : gelu(z);
  }
};

// ------------------------------------------------------------------ transformer

struct LN {
  array w, b;
  LN(const Weights &W, const std::string &p) : w(W.get(p + ".weight")), b(W.get(p + ".bias")) {}
  array operator()(const array &x) const { return mx::fast::layer_norm(x, w, b, 1e-5f); }
};

// MyGroupNorm(1, C), pytorch-compatible: normalize over everything but the batch, affine per C.
struct GN1 {
  array w, b;
  GN1(const Weights &W, const std::string &p)
      : w(W.get(p + ".gn.weight")), b(W.get(p + ".gn.bias")) {}
  array operator()(const array &x) const {
    int B = x.shape(0);
    array n = mx::reshape(
        mx::fast::layer_norm(mx::reshape(x, {B, 1, -1}), std::nullopt, std::nullopt, 1e-5f),
        x.shape());
    return w * n + b;
  }
};

struct Linear {
  array wt, b;
  Linear(const array &w, const array &b_) : wt(mx::transpose(w)), b(b_) {}
  Linear(const Weights &W, const std::string &p)
      : wt(mx::transpose(W.get(p + ".weight"))), b(W.get(p + ".bias")) {}
  array operator()(const array &x) const { return mx::addmm(b, x, wt); }
};

struct MHA {
  Linear q, k, v, o, qkv, kv;
  int dims;
  MHA(const Weights &W, const std::string &p)
      : q(W, p + ".query_proj"), k(W, p + ".key_proj"), v(W, p + ".value_proj"),
        o(W, p + ".out_proj"),
        qkv(mx::concatenate({W.get(p + ".query_proj.weight"), W.get(p + ".key_proj.weight"),
                             W.get(p + ".value_proj.weight")},
                            0),
            mx::concatenate({W.get(p + ".query_proj.bias"), W.get(p + ".key_proj.bias"),
                             W.get(p + ".value_proj.bias")},
                            0)),
        kv(mx::concatenate({W.get(p + ".key_proj.weight"), W.get(p + ".value_proj.weight")}, 0),
           mx::concatenate({W.get(p + ".key_proj.bias"), W.get(p + ".value_proj.bias")}, 0)),
        dims(W.get(p + ".query_proj.weight").shape(0)) {}

  array heads(const array &t) const {  // (B, L, C) -> (B, H, L, C/H) in float16
    int B = t.shape(0), L = t.shape(1);
    return mx::astype(mx::transpose(mx::reshape(t, {B, L, kHeads, dims / kHeads}), {0, 2, 1, 3}),
                      mx::float16);
  }
  array attend(const array &qq, const array &kk, const array &vv) const {
    int B = qq.shape(0), L = qq.shape(1);
    float scale = std::sqrt(1.0f / (dims / kHeads));
    array out = mx::fast::scaled_dot_product_attention(heads(qq), heads(kk), heads(vv), scale);
    out = mx::reshape(mx::transpose(mx::astype(out, mx::float32), {0, 2, 1, 3}), {B, L, dims});
    return o(out);
  }
  array self_attn(const array &x) const {
    auto p = mx::split(qkv(x), mx::Shape{dims, 2 * dims}, -1);
    return attend(p[0], p[1], p[2]);
  }
  array cross_attn(const array &xq, const array &xk) const {
    auto p = mx::split(kv(xk), mx::Shape{dims}, -1);
    return attend(q(xq), p[0], p[1]);
  }
};

struct TLayer {  // TransformerEncoderLayer (norm_first, norm_out, layer_scale, gelu)
  MHA attn;
  Linear l1, l2;
  LN n1, n2;
  GN1 nout;
  array g1, g2;
  TLayer(const Weights &W, const std::string &p)
      : attn(W, p + ".attn"), l1(W, p + ".linear1"), l2(W, p + ".linear2"), n1(W, p + ".norm1"),
        n2(W, p + ".norm2"), nout(W, p + ".norm_out"), g1(W.get(p + ".gamma_1.scale")),
        g2(W.get(p + ".gamma_2.scale")) {}
  array operator()(array x) const {
    x = x + g1 * attn.self_attn(n1(x));
    x = x + g2 * l2(gelu(l1(n2(x))));
    return nout(x);
  }
};

struct XLayer {  // CrossTransformerEncoderLayer
  MHA attn;
  Linear l1, l2;
  LN n1, n2, n3;
  GN1 nout;
  array g1, g2;
  XLayer(const Weights &W, const std::string &p)
      : attn(W, p + ".cross_attn"), l1(W, p + ".linear1"), l2(W, p + ".linear2"),
        n1(W, p + ".norm1"), n2(W, p + ".norm2"), n3(W, p + ".norm3"), nout(W, p + ".norm_out"),
        g1(W.get(p + ".gamma_1.scale")), g2(W.get(p + ".gamma_2.scale")) {}
  array operator()(const array &q, const array &k) const {
    array x = q + g1 * attn.cross_attn(n1(q), n2(k));
    x = x + g2 * l2(gelu(l1(n3(x))));
    return nout(x);
  }
};

// create_sin_embedding(length, dim): (length, 1, dim) = [cos(phase), sin(phase)]
array sin_embedding(int length, int dim, float max_period = 10000.0f) {
  int half = dim / 2;
  array pos = mx::reshape(mx::astype(mx::arange(length), mx::float32), {-1, 1, 1});
  array adim = mx::reshape(mx::astype(mx::arange(half), mx::float32), {1, 1, -1});
  array phase = pos / mx::power(array(max_period), adim / float(half - 1));
  return mx::concatenate({mx::cos(phase), mx::sin(phase)}, -1);
}

// create_2d_sin_embedding(d_model, height, width): (1, d_model, H, W)
array sin_embedding_2d(int d_model, int height, int width, float max_period = 10000.0f) {
  int half = d_model / 2;
  array div = mx::exp(mx::arange(0.0, half, 2.0, mx::float32) *
                      array(-(std::log(max_period) / half)));
  array pos_w = mx::reshape(mx::arange(0.0, width, 1.0, mx::float32), {-1, 1});
  array pos_h = mx::reshape(mx::arange(0.0, height, 1.0, mx::float32), {-1, 1});
  auto lane = [&](const array &v, bool is_w) {
    array t = mx::transpose(v);  // (D/4, W or H)
    if (is_w) t = mx::reshape(t, {-1, 1, width});
    else t = mx::reshape(t, {-1, height, 1});
    return mx::broadcast_to(t, {t.shape(0), height, width});
  };
  array sw = lane(mx::sin(pos_w * div), true), cw = lane(mx::cos(pos_w * div), true);
  array pe_w = mx::reshape(mx::stack({sw, cw}, 1), {-1, height, width});
  array sh = lane(mx::sin(pos_h * div), false), ch = lane(mx::cos(pos_h * div), false);
  array pe_h = mx::reshape(mx::stack({sh, ch}, 1), {-1, height, width});
  return mx::expand_dims(mx::concatenate({pe_w, pe_h}, 0), 0);
}

struct CrossTransformer {
  LN norm_in, norm_in_t;
  std::vector<TLayer> self_l, self_lt;
  std::vector<XLayer> cross_l, cross_lt;
  CrossTransformer(const Weights &W, const std::string &p)
      : norm_in(W, p + ".norm_in"), norm_in_t(W, p + ".norm_in_t") {
    for (int i = 0; i < kTLayers; ++i) {
      std::string a = p + ".layers." + std::to_string(i), b = p + ".layers_t." + std::to_string(i);
      if (i % 2 == 0) {
        self_l.emplace_back(W, a);
        self_lt.emplace_back(W, b);
      } else {
        cross_l.emplace_back(W, a);
        cross_lt.emplace_back(W, b);
      }
    }
  }
  // x: (B, C, Fr, T1), xt: (B, C, T2)
  std::pair<array, array> operator()(array x, array xt) {
    int B = x.shape(0), C = x.shape(1), Fr = x.shape(2), T1 = x.shape(3);
    // Constant for a shape: traced once into the compiled forward.
    array pe = mx::reshape(mx::transpose(sin_embedding_2d(C, Fr, T1), {0, 3, 2, 1}), {1, T1 * Fr, C});
    x = mx::reshape(mx::transpose(x, {0, 3, 2, 1}), {B, T1 * Fr, C});
    x = norm_in(x) + pe;
    int T2 = xt.shape(2);
    {
      SideCtx sc;
      xt = mx::transpose(xt, {0, 2, 1});
      array pos = mx::transpose(sin_embedding(T2, C), {1, 0, 2});
      xt = norm_in_t(xt) + pos;
    }
    int si = 0, ci = 0;
    for (int i = 0; i < kTLayers; ++i) {
      if (i % 2 == 0) {
        {
          SideCtx sc;
          xt = self_lt[si](xt);
        }
        x = self_l[si](x);
        ++si;
      } else {
        array ox = x, oxt = xt;
        {
          SideCtx sc;
          xt = cross_lt[ci](oxt, ox);
        }
        x = cross_l[ci](ox, oxt);
        ++ci;
      }
    }
    {
      SideCtx sc;
      xt = mx::transpose(xt, {0, 2, 1});
    }
    x = mx::transpose(mx::reshape(x, {B, T1, Fr, C}), {0, 3, 2, 1});
    return {x, xt};
  }
};

// ------------------------------------------------------------------ STFT (torch-compatible)

struct Spectral {
  array window;    // (n_fft,) periodic Hann
  std::vector<float> win_host;
  Spectral() : window(mx::zeros({1})) {
    win_host.resize(kNfft);
    for (int n = 0; n < kNfft; ++n)
      win_host[n] = (float)(0.5 - 0.5 * std::cos(2.0 * M_PI * n / kNfft));
    window = array(win_host.data(), {kNfft}, mx::float32);
  }
  // x: (N, L) -> (N, F=2049, frames), center=True reflect, unnormalized.
  array stft(const array &x) const {
    int N = x.shape(0);
    array p = reflect_pad_last(x, kNfft / 2, kNfft / 2);
    int L = p.shape(1);
    int nb = L / kHop;  // L is a multiple of hop in Demucs' use
    if (nb * kHop != L) throw std::runtime_error("stft: length not a multiple of hop");
    int nF = nb - 3;
    array blocks = mx::reshape(p, {N, nb, kHop});
    std::vector<array> parts;
    for (int k = 0; k < 4; ++k) parts.push_back(slice_axis(blocks, 1, k, k + nF));
    array frames = mx::reshape(mx::stack(parts, 2), {N, nF, kNfft}) * window;
    array spec = mx::fft::rfft(frames, kNfft, -1);  // (N, nF, 2049)
    return mx::transpose(spec, {0, 2, 1});
  }
  // z: (N, 2049, nF) complex -> (N, length), center trim n_fft/2.
  array istft(const array &z, int length) const {
    int N = z.shape(0), nF = z.shape(2);
    array frames = mx::fft::irfft(mx::transpose(z, {0, 2, 1}), kNfft, -1) * window;  // (N,nF,4096)
    array q = mx::reshape(frames, {N, nF, 4, kHop});
    array acc = mx::zeros({N, nF + 3, kHop}, mx::float32);
    for (int k = 0; k < 4; ++k) {
      array part = mx::squeeze(slice_axis(q, 2, k, k + 1), 2);  // (N, nF, hop)
      acc = acc + mx::pad(part, {{0, 0}, {k, 3 - k}, {0, 0}});
    }
    int total = (nF + 3) * kHop;
    // Window-square envelope (host), masked like torch (no epsilon clamp).
    std::vector<float> inv(total, 0.0f);
    {
      std::vector<double> env(total, 0.0);
      for (int f = 0; f < nF; ++f)
        for (int n = 0; n < kNfft; ++n) env[f * kHop + n] += (double)win_host[n] * win_host[n];
      for (int i = 0; i < total; ++i) inv[i] = env[i] > 1e-11 ? (float)(1.0 / env[i]) : 0.0f;
    }
    array y = mx::reshape(acc, {N, total}) * array(inv.data(), {total}, mx::float32);
    int start = kNfft / 2;
    int end = std::min(total, start + length);
    y = slice_last(y, start, end);
    if (end - start < length) y = pad_last(y, 0, length - (end - start));
    return y;
  }
};

// ------------------------------------------------------------------ the model

struct HTDemucs {
  std::vector<EncFreq> enc;
  std::vector<EncTime> tenc;
  std::vector<DecFreq> dec;
  std::vector<DecTime> tdec;
  array freq_emb;
  array up_w, up_b, down_w, down_b, upt_w, upt_b, downt_w, downt_b;
  std::unique_ptr<CrossTransformer> xf;
  Spectral spec;

  explicit HTDemucs(const Weights &W)
      : freq_emb(W.get("freq_emb.embedding.weight") * 10.0f),
        up_w(W.get("channel_upsampler.conv.weight")), up_b(W.get("channel_upsampler.conv.bias")),
        down_w(W.get("channel_downsampler.conv.weight")),
        down_b(W.get("channel_downsampler.conv.bias")),
        upt_w(W.get("channel_upsampler_t.conv.weight")),
        upt_b(W.get("channel_upsampler_t.conv.bias")),
        downt_w(W.get("channel_downsampler_t.conv.weight")),
        downt_b(W.get("channel_downsampler_t.conv.bias")) {
    for (int i = 0; i < kDepth; ++i) {
      enc.emplace_back(W, "encoder." + std::to_string(i));
      tenc.emplace_back(W, "tencoder." + std::to_string(i));
      dec.emplace_back(W, "decoder." + std::to_string(i), i == kDepth - 1);
      tdec.emplace_back(W, "tdecoder." + std::to_string(i), i == kDepth - 1);
    }
    xf = std::make_unique<CrossTransformer>(W, "crosstransformer");
  }

  // mix: (B, 2, kSegment) -> (B, 4, 2, kSegment)
  array operator()(const array &mix) {
    int B = mix.shape(0);
    int length = mix.shape(-1);
    if (length != kSegment) throw std::runtime_error("forward: input must be one segment long");

    // Waveform branch: normalise and encode on the side stream.
    std::vector<array> saved, saved_t;
    std::vector<int> lengths_t;
    std::optional<array> meant_o, stdt_o, xt_o;
    {
      SideCtx sc;
      array meant = mx::mean(mix, {1, 2}, true);
      array stdt = mx::std(mix, {1, 2}, true, 1);
      array xt = (mix - meant) / (1e-5f + stdt);
      for (int i = 0; i < kDepth; ++i) {
        lengths_t.push_back(xt.shape(-1));
        xt = tenc[i](xt);
        saved_t.push_back(xt);
      }
      meant_o = meant;
      stdt_o = stdt;
      xt_o = xt;
    }
    array meant = *meant_o, stdt = *stdt_o, xt = *xt_o;

    // Spectrogram (_spec), cac magnitude.
    int le = (int)std::ceil((double)length / kHop);
    int pad = kHop / 2 * 3;
    array xp = pad1d_reflect(mix, pad, pad + le * kHop - length);
    array z = spec.stft(mx::reshape(xp, {B * kChannels, -1}));  // (B*2, 2049, nF)
    z = mx::reshape(z, {B, kChannels, z.shape(1), z.shape(2)});
    z = slice_axis(z, 2, 0, z.shape(2) - 1);
    z = slice_axis(z, 3, 2, 2 + le);
    int Fq = z.shape(2), T = z.shape(3);
    array mag = mx::reshape(mx::stack({mx::real(z), mx::imag(z)}, 2), {B, kChannels * 2, Fq, T});
    array mean = mx::mean(mag, {1, 2, 3}, true);
    array stdv = mx::std(mag, {1, 2, 3}, true, 1);
    array x = (mag - mean) / (1e-5f + stdv);

    for (int i = 0; i < kDepth; ++i) {
      x = enc[i](x);
      if (i == 0) {
        // freq_emb(frs).T[None, :, :, None] * 0.2
        int fr = x.shape(2);
        array emb = slice_axis(freq_emb, 0, 0, fr);  // (Fr, C)
        emb = mx::expand_dims(mx::expand_dims(mx::transpose(emb), 0), -1);
        x = x + 0.2f * emb;
      }
      saved.push_back(x);
    }

    // Bottleneck: 384 -> 512 channels, cross transformer, back.
    int b = x.shape(0), c = x.shape(1), f = x.shape(2), t = x.shape(3);
    x = mx::reshape(x, {b, c, f * t});
    {
      SideCtx sc;
      xt = conv1d_ncl(xt, upt_w, upt_b);
    }
    x = mx::reshape(conv1d_ncl(x, up_w, up_b), {b, up_w.shape(0), f, t});
    auto r = (*xf)(x, xt);
    x = mx::reshape(r.first, {b, up_w.shape(0), f * t});
    x = mx::reshape(conv1d_ncl(x, down_w, down_b), {b, c, f, t});
    {
      SideCtx sc;
      xt = conv1d_ncl(r.second, downt_w, downt_b);
      for (int i = 0; i < kDepth; ++i) {
        int lt = lengths_t.back();
        lengths_t.pop_back();
        array skip_t = saved_t.back();
        saved_t.pop_back();
        xt = tdec[i](xt, skip_t, lt);
      }
      int actual = xt.shape(-1);
      xt = mx::reshape(xt, {B, kSources, -1, actual});
      xt = xt * mx::expand_dims(stdt, 1) + mx::expand_dims(meant, 1);
    }

    for (int i = 0; i < kDepth; ++i) {
      array skip = saved.back();
      saved.pop_back();
      x = dec[i](x, skip);
    }
    x = mx::reshape(x, {B, kSources, -1, Fq, T});
    x = x * mx::expand_dims(stdv, 1) + mx::expand_dims(mean, 1);

    // _mask (cac): (B, S, 4, Fq, T) -> complex (B, S, 2, Fq, T)
    array m6 = mx::transpose(mx::reshape(x, {B, kSources, -1, 2, Fq, T}), {0, 1, 2, 4, 5, 3});
    array re = mx::squeeze(slice_axis(m6, 5, 0, 1), 5);
    array im = mx::squeeze(slice_axis(m6, 5, 1, 2), 5);
    array zout = re + array(mx::complex64_t(0.0f, 1.0f)) * im;

    // _ispec
    zout = mx::pad(zout, {{0, 0}, {0, 0}, {0, 0}, {0, 1}, {2, 2}});
    int ipad = kHop / 2 * 3;
    int ile = kHop * (int)std::ceil((double)length / kHop) + 2 * ipad;
    int Fz = zout.shape(3), Nz = zout.shape(4);
    array wav = spec.istft(mx::reshape(zout, {B * kSources * kChannels, Fz, Nz}), ile);
    wav = mx::reshape(wav, {B, kSources, kChannels, ile});
    wav = slice_last(wav, ipad, ipad + length);

    array xs = center_trim(wav, xt.shape(-1));
    array out = xt + xs;
    return slice_last(out, 0, std::min(out.shape(-1), length));
  }
};

}  // namespace

// ------------------------------------------------------------------ C ABI

struct shd_model {
  std::unique_ptr<HTDemucs> net;
  // Compiled forwards per batch size (shape-specialised, like demucs-mlx's _forward).
  std::map<int, std::function<std::vector<array>(const std::vector<array> &)>> compiled;
  bool use_compile = true;
};

extern "C" {

int shd_abi_version(void) { return SHD_ABI_VERSION; }

int shd_runtime_info(char *out, size_t outlen) {
  try {
    std::ostringstream s;
    auto d = mx::default_device();
    s << mx::version() << " " << (d.type == mx::Device::gpu ? "gpu" : "cpu");
    set_err(out, outlen, s.str());
    return 0;
  } catch (const std::exception &e) {
    set_err(out, outlen, e.what());
    return 1;
  }
}

shd_model *shd_load(const char *path, char *err, size_t errlen) {
  try {
    if (!mx::metal::is_available()) throw std::runtime_error("Metal is not available");
    auto loaded = mx::load_safetensors(std::string(path));
    Weights W;
    W.m = std::move(loaded.first);
    // Shape checks for the configuration this port implements.
    if (W.get("encoder.0.conv.conv.weight").shape() != mx::Shape{48, 8, 1, 4} ||
        W.get("decoder.3.conv_tr.conv.weight").shape() != mx::Shape{16, 8, 1, 48} ||
        W.get("tdecoder.3.conv_tr.conv.weight").shape() != mx::Shape{8, 8, 48} ||
        W.get("channel_upsampler.conv.weight").shape() != mx::Shape{512, 1, 384} ||
        W.get("freq_emb.embedding.weight").shape() != mx::Shape{512, 48} ||
        W.has("crosstransformer.layers.5.attn.query_proj.weight"))
      throw std::runtime_error("unexpected weights: not the htdemucs configuration");
    std::vector<array> all;
    for (auto &kv : W.m) all.push_back(kv.second);
    mx::eval(all);
    auto m = new shd_model();
    m->net = std::make_unique<HTDemucs>(W);
    // Materialise the derived weights (phased kernels, fused QKV) on this thread.
    std::vector<array> derived;
    for (auto &d : m->net->dec) derived.push_back(d.tr.w);
    for (auto &d : m->net->tdec) derived.push_back(d.tr.w);
    for (auto &l : m->net->xf->self_l) derived.insert(derived.end(), {l.attn.qkv.wt, l.attn.kv.wt});
    for (auto &l : m->net->xf->self_lt) derived.insert(derived.end(), {l.attn.qkv.wt, l.attn.kv.wt});
    for (auto &l : m->net->xf->cross_l) derived.insert(derived.end(), {l.attn.qkv.wt, l.attn.kv.wt});
    for (auto &l : m->net->xf->cross_lt) derived.insert(derived.end(), {l.attn.qkv.wt, l.attn.kv.wt});
    derived.push_back(m->net->freq_emb);
    mx::eval(derived);
    const char *nc = std::getenv("SUMMIT_STEMS_NO_COMPILE");
    m->use_compile = !(nc && *nc && std::string(nc) != "0");
    const char *ns = std::getenv("SUMMIT_STEMS_ONE_STREAM");
    g_side = !(ns && *ns && std::string(ns) != "0");
    return m;
  } catch (const std::exception &e) {
    set_err(err, errlen, e.what());
    return nullptr;
  }
}

void shd_free(shd_model *m) { delete m; }

int shd_separate(shd_model *m, const float *interleaved, int64_t frames64, float *out, int shift,
                 double overlap, int batch, shd_progress_fn progress, void *user,
                 const volatile int32_t *cancel, char *err, size_t errlen) {
  // [memory] MLX keeps every freed GPU buffer for reuse, without a limit: ~6 GB stayed with the app after the
  // first separation. A small pool while a track is separated (as fast as
  // a large one), none after it (also on an error or a cancel).
  struct Pool {
    size_t before = mx::set_cache_limit((size_t)128 << 20);
    ~Pool() {
      mx::clear_cache();
      mx::set_cache_limit(before);
    }
  } pool;
  try {
    if (!m || !interleaved || !out) throw std::runtime_error("null argument");
    if (frames64 <= 0) throw std::runtime_error("no audio");
    if (frames64 > (int64_t)INT32_MAX / 2) throw std::runtime_error("track too long");
    const int length = (int)frames64;
    const int max_shift = kSampleRate / 2;
    if (shift < 0 || shift > max_shift) throw std::runtime_error("shift out of range");
    if (!(overlap >= 0.0 && overlap < 1.0)) throw std::runtime_error("overlap out of range");
    batch = std::max(1, batch);

    // Planar padded mix: [ch][max_shift zeros | audio | max_shift zeros] (apply_model's shift
    // trick pads by max_shift each side, then takes [shift, shift + length + max_shift - shift)).
    const int64_t total = (int64_t)length + 2 * max_shift;
    std::vector<float> padded((size_t)(kChannels * total), 0.0f);
    for (int64_t i = 0; i < length; ++i)
      for (int c = 0; c < kChannels; ++c)
        padded[(size_t)(c * total + max_shift + i)] = interleaved[i * kChannels + c];

    // The shifted view (chunk) covers [shift, shift + len_s) of `padded`.
    const int64_t len_s = (int64_t)length + max_shift - shift;
    const int seg = kSegment;
    const int stride = (int)((1.0 - overlap) * seg);
    std::vector<int64_t> offsets;
    for (int64_t o = 0; o < len_s; o += stride) offsets.push_back(o);
    const int nchunks = (int)offsets.size();
    // fit_batch_size: keep the batch count the target implies, spread chunks evenly.
    int eff = batch;
    if (nchunks <= batch) eff = std::max(1, nchunks);
    else {
      int batches = (nchunks + batch - 1) / batch;
      eff = (nchunks + batches - 1) / batches;
    }

    // Overlap-add window (triangle, transition_power 1).
    std::vector<float> win(seg);
    {
      int half = seg / 2;
      std::vector<float> w;
      for (int i = 1; i <= half; ++i) w.push_back((float)i);
      for (int i = seg - half; i >= 1; --i) w.push_back((float)i);
      float mxw = 0;
      for (float v : w) mxw = std::max(mxw, v);
      for (int i = 0; i < seg; ++i) win[i] = w[i] / mxw;
    }
    const int nout = kSources * kChannels;
    std::vector<float> acc((size_t)nout * len_s, 0.0f);
    std::vector<float> wsum((size_t)len_s, 0.0f);

    auto forward = [&](const array &x) -> array {
      int B = x.shape(0);
      if (!m->use_compile) return (*m->net)(x);
      auto it = m->compiled.find(B);
      if (it == m->compiled.end()) {
        HTDemucs *net = m->net.get();
        it = m->compiled
                 .emplace(B, mx::compile([net](const std::vector<array> &in) {
                   return std::vector<array>{(*net)(in[0])};
                 }))
                 .first;
      }
      return it->second({x})[0];
    };

    // Build one batch: each chunk padded (centred) to a full segment, reading neighbouring
    // samples of the padded mix as TensorChunk.padded does.
    auto build = [&](int b0, int nb) {
      std::vector<float> in((size_t)nb * kChannels * seg, 0.0f);
      for (int j = 0; j < nb; ++j) {
        int64_t off = offsets[b0 + j];
        int64_t clen = std::min<int64_t>(seg, len_s - off);
        int64_t start = shift + off - (seg - clen) / 2;
        for (int c = 0; c < kChannels; ++c) {
          float *dst = &in[((size_t)j * kChannels + c) * seg];
          const float *src = &padded[(size_t)c * total];
          int64_t i0 = std::max<int64_t>(0, -start), i1 = std::min<int64_t>(seg, total - start);
          if (i1 > i0) std::memcpy(dst + i0, src + start + i0, (size_t)(i1 - i0) * sizeof(float));
        }
      }
      array x(in.data(), {nb, kChannels, seg}, mx::float32);
      array y = mx::contiguous(forward(x));  // (nb, 4, 2, seg)
      mx::async_eval(y);
      return y;
    };
    // Weighted overlap-add of one finished batch (center_trim each chunk to its own length).
    auto add = [&](int b0, int nb, array &y) {
      mx::eval(y);
      const float *yp = y.data<float>();
      for (int j = 0; j < nb; ++j) {
        int64_t off = offsets[b0 + j];
        int clen = (int)std::min<int64_t>(seg, len_s - off);
        int st = (seg - clen) / 2;
        for (int i = 0; i < clen; ++i) wsum[(size_t)(off + i)] += win[i];
        for (int s = 0; s < nout; ++s) {
          const float *src = yp + ((size_t)j * nout + s) * seg + st;
          float *dst = &acc[(size_t)s * len_s + off];
          for (int i = 0; i < clen; ++i) dst[i] += src[i] * win[i];
        }
      }
    };
    // Pipelined: the GPU runs batch k+1 while the CPU overlap-adds batch k.
    std::optional<std::pair<int, array>> pending;
    for (int b0 = 0; b0 < nchunks; b0 += eff) {
      if (cancel && *cancel) throw std::runtime_error("cancelled");
      int nb = std::min(eff, nchunks - b0);
      array y = build(b0, nb);
      if (pending) {
        int p0 = pending->first;
        add(p0, std::min(eff, nchunks - p0), pending->second);
        if (progress) progress(user, (double)(p0 + std::min(eff, nchunks - p0)) / nchunks);
      }
      pending.emplace(b0, y);
    }
    if (pending) {
      int p0 = pending->first;
      add(p0, std::min(eff, nchunks - p0), pending->second);
      if (progress) progress(user, 1.0);
    }
    pending.reset();

    // Normalise and drop the shift: output frame t = shifted frame t + (max_shift - shift).
    const int64_t drop = max_shift - shift;
    for (int s = 0; s < nout; ++s) {
      float *o = out + (size_t)s * length;
      const float *a = &acc[(size_t)s * len_s];
      for (int64_t t = 0; t < length; ++t) {
        float w = wsum[(size_t)(t + drop)];
        o[t] = w > 1e-11f ? a[t + drop] / w : 0.0f;
      }
    }
    return 0;
  } catch (const std::exception &e) {
    set_err(err, errlen, e.what());
    return 1;
  }
}

}  // extern "C"
