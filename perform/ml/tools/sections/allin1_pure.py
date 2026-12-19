"""All-In-One (mir-aidj/all-in-one, Kim & Nam 2023, MIT) in plain PyTorch: no NATTEN, no madmom, no hydra.

The published model uses NATTEN's C++ neighbourhood attention. Here the same attention is written with gathers, so
the network exports to ONNX with a dynamic number of frames. Module and parameter names match the published
checkpoints (`taejunkim/allinone` on Hugging Face), so `load_state_dict(strict=True)` works.

Neighbourhood attention as NATTEN (<= 0.14) defines it, per axis of length L, kernel k, dilation d:
a token at index i belongs to the class r = i mod d, at position p = i // d of that class (which has
Lc = (L - 1 - r) // d + 1 tokens). It attends to k consecutive tokens of its class, starting at
s = clamp(p - k//2, 0, Lc - k); the relative position bias of neighbour j is rpb[(s + j - p) + k - 1].
"""

import math

import torch
import torch.nn as nn
import torch.nn.functional as F

LABELS = ["start", "end", "intro", "outro", "break", "bridge", "inst", "solo", "verse", "chorus"]
KERNEL = 5
HEADS = 2
DIM = 24
DEPTH = 11
STEMS = 4
BINS = 81


@torch.jit.script
def na_index(keys: torch.Tensor, query: torch.Tensor, axis: int, kernel: int, dilation: int):
    """Neighbour indices (queries, kernel) into `keys`' axis, and the bias indices, for the tokens of `query`
    (the first ones of the axis). The lengths are read here, inside the scripted function, so they stay dynamic
    in the exported graph."""
    length = keys.shape[axis]
    queries = query.shape[2]
    i = torch.arange(queries)
    r = i % dilation
    p = torch.div(i, dilation, rounding_mode="floor")
    lc = torch.div(length - 1 - r, dilation, rounding_mode="floor") + 1
    s = torch.minimum(torch.clamp(p - kernel // 2, min=0), lc - kernel)
    cls = s.unsqueeze(1) + torch.arange(kernel).unsqueeze(0)
    idx = r.unsqueeze(1) + cls * dilation
    bias = cls - p.unsqueeze(1) + (kernel - 1)
    return idx, bias


@torch.jit.script
def pad3(x: torch.Tensor, window: int):
    """(B, T, C): zeros appended on the frame axis up to `window` frames, as the reference's `maybe_pad`."""
    n = max(window - x.shape[1], 0)
    return torch.cat([x, torch.zeros([x.shape[0], n, x.shape[2]], dtype=x.dtype)], dim=1)


@torch.jit.script
def pad4(x: torch.Tensor, window: int):
    """(N, K, T, C): the same on dim 2."""
    n = max(window - x.shape[2], 0)
    return torch.cat([x, torch.zeros([x.shape[0], x.shape[1], n, x.shape[3]], dtype=x.dtype)], dim=2)


class NA1d(nn.Module):
    def __init__(self, dilation: int):
        super().__init__()
        self.dilation = dilation
        self.query = nn.Linear(DIM, DIM)
        self.key = nn.Linear(DIM, DIM)
        self.value = nn.Linear(DIM, DIM)
        self.rpb = nn.Parameter(torch.zeros(HEADS, 2 * KERNEL - 1))

    def forward(self, x: torch.Tensor, frames: int):
        # x: (B, L, C), L >= frames (padded); the result is for the first `frames` tokens
        b, l, c = x.shape
        dh = DIM // HEADS
        q = self.query(x[:, :frames]).view(b, frames, HEADS, dh).permute(0, 2, 1, 3) / math.sqrt(dh)
        k = self.key(x).view(b, l, HEADS, dh).permute(0, 2, 1, 3)
        v = self.value(x).view(b, l, HEADS, dh).permute(0, 2, 1, 3)
        idx, bias = na_index(k, q, 2, KERNEL, self.dilation)
        flat = idx.reshape(-1)
        kg = k.index_select(2, flat).view(b, HEADS, frames, KERNEL, dh)
        vg = v.index_select(2, flat).view(b, HEADS, frames, KERNEL, dh)
        # products and sums, not matmul: ONNX Runtime's MatMul is slow on millions of 5×12 matrices
        scores = (kg * q.unsqueeze(3)).sum(-1)  # (B, H, T, K)
        scores = scores + self.rpb.index_select(1, bias.reshape(-1)).view(HEADS, frames, KERNEL)
        a = torch.softmax(scores, dim=-1)
        out = (a.unsqueeze(-1) * vg).sum(3)  # (B, H, T, dh)
        return out.permute(0, 2, 1, 3).reshape(b, frames, c)


class NA2d(nn.Module):
    """Kernel 5, dilation 1 over (instrument, frame). The 4 instruments are padded with one row of zeros to 5,
    so every instrument attends to all 5 rows."""

    def __init__(self):
        super().__init__()
        self.query = nn.Linear(DIM, DIM)
        self.key = nn.Linear(DIM, DIM)
        self.value = nn.Linear(DIM, DIM)
        self.rpb = nn.Parameter(torch.zeros(HEADS, 2 * KERNEL - 1, 2 * KERNEL - 1))

    def forward(self, x: torch.Tensor, frames: int):
        # x: (N, 5, L, C) (row 4 = padding); result (N, 4, frames, C)
        n, rows, l, c = x.shape
        dh = DIM // HEADS
        q = self.query(x[:, :STEMS, :frames]).view(n, STEMS, frames, HEADS, dh).permute(0, 3, 2, 1, 4) / math.sqrt(dh)
        k = self.key(x).view(n, rows, l, HEADS, dh).permute(0, 3, 1, 2, 4)  # (N, H, 5, L, dh)
        v = self.value(x).view(n, rows, l, HEADS, dh).permute(0, 3, 1, 2, 4)
        idx, bias = na_index(k, q, 3, KERNEL, 1)
        flat = idx.reshape(-1)
        # (N, H, 5, T, K, dh) -> (N, H, T, 5*K, dh)
        kg = k.index_select(3, flat).view(n, HEADS, rows, frames, KERNEL, dh).permute(0, 1, 3, 2, 4, 5).reshape(n, HEADS, frames, rows * KERNEL, dh)
        vg = v.index_select(3, flat).view(n, HEADS, rows, frames, KERNEL, dh).permute(0, 1, 3, 2, 4, 5).reshape(n, HEADS, frames, rows * KERNEL, dh)
        # here matmul is the fast form (one 4×12 · 12×25 product per frame; the broadcast product is 5× the memory)
        scores = torch.matmul(q, kg.transpose(-1, -2))  # (N, H, T, 4, 25)
        # bias[h, i, m, t, j] = rpb[h, m - i + 4, bias_t[t, j]]
        ri = (torch.arange(rows).unsqueeze(0) - torch.arange(STEMS).unsqueeze(1) + (KERNEL - 1)).reshape(-1)  # (4*5)
        rb = self.rpb.index_select(1, ri).index_select(2, bias.reshape(-1))  # (H, 20, T*K)
        rb = rb.view(HEADS, STEMS, rows, frames, KERNEL).permute(0, 3, 1, 2, 4).reshape(HEADS, frames, STEMS, rows * KERNEL)
        a = torch.softmax(scores + rb, dim=-1)
        out = torch.matmul(a, vg)  # (N, H, T, 4, dh)
        return out.permute(0, 3, 2, 1, 4).reshape(n, STEMS, frames, c)


class Dense(nn.Module):
    def __init__(self, i: int, o: int):
        super().__init__()
        self.dense = nn.Linear(i, o)

    def forward(self, x):
        return self.dense(x)


class Attn1d(nn.Module):
    def __init__(self, dilation: int):
        super().__init__()
        self.self = NA1d(dilation)
        self.output = Dense(DIM, DIM)

    def forward(self, x, frames: int):
        return self.output(self.self(x, frames))


class Attn2d(nn.Module):
    def __init__(self):
        super().__init__()
        self.self = NA2d()
        self.output = Dense(DIM, DIM)

    def forward(self, x, frames: int):
        return self.output(self.self(x, frames))


class TimeLayer(nn.Module):
    def __init__(self, dilation: int):
        super().__init__()
        self.window = KERNEL * dilation * 2
        self.layernorm_before = nn.LayerNorm(DIM, eps=1e-5)
        self.attention = Attn1d(dilation)
        self.attention2 = Attn1d(dilation * 2)
        self.layernorm_after = nn.LayerNorm(2 * DIM, eps=1e-5)
        self.intermediate = Dense(2 * DIM, 8 * DIM)
        self.output = Dense(8 * DIM, DIM)

    def forward(self, x):
        frames = x.shape[1]
        h = pad3(self.layernorm_before(x), self.window)
        a = x + self.attention(h, frames)
        b = x + self.attention2(h, frames)
        y = self.layernorm_after(torch.cat([a, b], dim=-1))
        return (a + b) / 2.0 + self.output(F.gelu(self.intermediate(y)))


class InstLayer(nn.Module):
    def __init__(self):
        super().__init__()
        self.layernorm_before = nn.LayerNorm(DIM, eps=1e-5)
        self.attention = Attn2d()
        self.layernorm_after = nn.LayerNorm(DIM, eps=1e-5)
        self.intermediate = Dense(DIM, 4 * DIM)
        self.output = Dense(4 * DIM, DIM)

    def forward(self, x):
        # x: (N, 4, T, C)
        frames = x.shape[2]
        h = self.layernorm_before(x)
        h = torch.cat([h, torch.zeros_like(h[:, :1])], dim=1)  # the padded fifth instrument
        h = pad4(h, KERNEL)
        a = x + self.attention(h, frames)
        return a + self.output(F.gelu(self.intermediate(self.layernorm_after(a))))


class Block(nn.Module):
    def __init__(self, dilation: int):
        super().__init__()
        self.timelayer = TimeLayer(dilation)
        self.instlayer = InstLayer()

    def forward(self, x):
        nk, t, c = x.shape
        x = self.timelayer(x)
        x = self.instlayer(x.view(nk // STEMS, STEMS, t, c))
        return x.view(nk, t, c)


class Encoder(nn.Module):
    def __init__(self):
        super().__init__()
        self.layers = nn.ModuleList([Block(2**i) for i in range(DEPTH)])

    def forward(self, x):
        for layer in self.layers:
            x = layer(x)
        return x


class Embeddings(nn.Module):
    def __init__(self):
        super().__init__()
        self.conv0 = nn.Conv2d(1, DIM // 2, (3, 3), padding=(1, 0))
        self.conv1 = nn.Conv2d(DIM // 2, DIM, (1, 12))
        self.conv2 = nn.Conv2d(DIM, DIM, (3, 3), padding=(1, 0))
        self.norm = nn.LayerNorm(DIM)

    def forward(self, x):
        x = F.elu(F.max_pool2d(self.conv0(x), (1, 3)))
        x = F.elu(F.max_pool2d(self.conv1(x), (1, 3)))
        x = F.elu(F.max_pool2d(self.conv2(x), (1, 3)))
        return self.norm(x.squeeze(-1).permute(0, 2, 1))


class Head(nn.Module):
    def __init__(self, classes: int):
        super().__init__()
        self.classifier = nn.Linear(STEMS * DIM, classes)

    def forward(self, x):
        # x: (N, K, T, C) -> (N, T, classes)
        n, k, t, c = x.shape
        return self.classifier(x.permute(0, 2, 1, 3).reshape(n, t, k * c))


class AllInOne(nn.Module):
    def __init__(self):
        super().__init__()
        self.embeddings = Embeddings()
        self.encoder = Encoder()
        self.norm = nn.LayerNorm(DIM, eps=1e-5)
        self.beat_classifier = Head(1)
        self.downbeat_classifier = Head(1)
        self.section_classifier = Head(1)
        self.function_classifier = Head(len(LABELS))

    def forward(self, spec):
        """spec (N, 4, T, 81): bass, drums, other, vocals. Returns logits: beat, downbeat, section (N, T); function (N, T, 10)."""
        n, k, t, f = spec.shape
        x = self.embeddings(spec.reshape(n * k, 1, t, f))
        x = self.norm(self.encoder(x).view(n, k, t, DIM))
        return (
            self.beat_classifier(x).squeeze(-1),
            self.downbeat_classifier(x).squeeze(-1),
            self.section_classifier(x).squeeze(-1),
            self.function_classifier(x),
        )


class Ensemble(nn.Module):
    """Mean of the folds' logits (what `allin1`'s `harmonix-all` does)."""

    def __init__(self, models):
        super().__init__()
        self.models = nn.ModuleList(models)

    def forward(self, spec):
        outs = [m(spec) for m in self.models]
        return tuple(torch.stack([o[i] for o in outs], 0).mean(0) for i in range(4))
