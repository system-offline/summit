"""DEV FALLBACK ONLY (SUMMIT_STEMS_BACKEND=python): the original Summit Perform stem separation worker
(HTDemucs on MLX / Metal via demucs-mlx). The app separates in process (perform/stems/native); this
worker is kept as the parity reference. Nothing starts it unless that variable is set.

Started by the Rust crate `perform_stems` (perform/stems) and kept alive so the model stays loaded.
Talks JSON lines: requests on stdin, events on stdout (one object per line). Logs go to stderr.

Request:  {"id": 1, "pcm": "/path/in.f32", "rate": 44100, "out": "/cache/dir", "model": "htdemucs"}
          `pcm` is interleaved stereo float32 at `rate` (44100: the model's rate), decoded and
          resampled by the engine's own decoder so the stems line up sample-for-sample with what
          the deck plays.
Events:   {"event": "ready", "model": ..., "load_ms": ..., "mlx": ...}
          {"id": 1, "event": "progress", "p": 0.42}
          {"id": 1, "event": "done", "separate_ms": ..., "encode_ms": ..., "scale": ..., "files": {...},
           "residual_db": ..., "levels_db": {...}}
          {"id": 1, "event": "error", "error": "..."}

Writes vocals.flac, drums.flac, bass.flac (16-bit, 44.1 kHz) into `out`. The fourth stem (inst =
"other") is not stored: the engine derives it as mix − vocals − drums − bass, so the four stems
always sum to the original exactly and "all stems on" is the mix itself. Every stem is multiplied
by `scale` (≤ 1, so nothing clips in 16 bits); the reader divides it back out.

Model weights live in ~/summit/models/stems (DEMUCS_MLX_CACHE_DIR), downloaded once (htdemucs:
160 MB, SHA-256 verified by demucs-mlx).
"""

from __future__ import annotations

import json
import os
import sys
import time
import traceback
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

STORED = ("vocals", "drums", "bass")


def emit(obj: dict) -> None:
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


class _Progress:
    """Stands in for tqdm inside demucs-mlx's apply_model: forwards segment progress."""

    current_id = None

    def __init__(self, total=0, **_kw):
        self.total = max(int(total or 0), 1)
        self.n = 0
        self._last = -1.0

    def update(self, k=1):
        self.n += int(k)
        p = min(self.n / self.total, 1.0)
        if p - self._last >= 0.02 or p >= 1.0:
            self._last = p
            emit({"id": _Progress.current_id, "event": "progress", "p": round(p, 3)})

    def close(self):
        pass


def main() -> int:
    os.environ.setdefault("DEMUCS_MLX_CACHE_DIR", str(Path.home() / "summit" / "models" / "stems"))
    import numpy as np
    import soundfile as sf
    import tqdm

    tqdm.tqdm = _Progress  # apply_model does `from tqdm import tqdm` at call time
    import mlx.core as mx
    from demucs_mlx import Separator

    seps: dict[str, Separator] = {}

    def separator(name: str) -> Separator:
        if name not in seps:
            t0 = time.time()
            seps[name] = Separator(model=name, progress=True, seed=0)
            emit({"event": "loaded", "model": name, "load_ms": round((time.time() - t0) * 1000)})
        return seps[name]

    t0 = time.time()
    default_model = os.environ.get("SUMMIT_STEMS_MODEL", "htdemucs")
    try:
        separator(default_model)
    except Exception as e:  # noqa: BLE001
        emit({"event": "fatal", "error": f"could not load model {default_model}: {e}"})
        return 1
    emit({
        "event": "ready",
        "model": default_model,
        "load_ms": round((time.time() - t0) * 1000),
        "mlx": getattr(mx, "__version__", "?"),
        "device": str(mx.default_device()),
        "weights": os.environ["DEMUCS_MLX_CACHE_DIR"],
    })

    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        rid = None
        try:
            req = json.loads(line)
            rid = req.get("id")
            if req.get("cmd") == "quit":
                break
            _Progress.current_id = rid
            sep = separator(req.get("model") or default_model)
            rate = int(req.get("rate", 44100))
            if rate != sep.samplerate:
                raise ValueError(f"pcm must be at {sep.samplerate} Hz, got {rate}")
            pcm = np.fromfile(req["pcm"], dtype=np.float32)
            x = np.ascontiguousarray(pcm.reshape(-1, 2).T)
            ts = time.time()
            _, stems = sep.separate_tensor(x)
            separate_ms = (time.time() - ts) * 1000
            te = time.time()
            peak = max(float(np.max(np.abs(stems[k]))) for k in STORED)
            scale = 1.0 if peak <= 0.999 else 0.999 / peak
            out = Path(req["out"])
            out.mkdir(parents=True, exist_ok=True)

            def write(k: str) -> int:
                tmp = out / f".{k}.tmp.flac"
                sf.write(tmp, (stems[k] * scale).T, sep.samplerate, subtype="PCM_16", format="FLAC")
                dst = out / f"{k}.flac"
                os.replace(tmp, dst)
                return dst.stat().st_size

            with ThreadPoolExecutor(len(STORED)) as pool:  # libsndfile releases the GIL
                files = dict(zip(STORED, pool.map(write, STORED)))
            encode_ms = (time.time() - te) * 1000
            mix_e = float(np.mean(x.astype(np.float64) ** 2)) + 1e-20
            total = sum(stems.values())
            res_e = float(np.mean((total - x).astype(np.float64) ** 2)) + 1e-20
            levels = {k: round(10 * np.log10(float(np.mean(v.astype(np.float64) ** 2)) / mix_e + 1e-20), 1)
                      for k, v in stems.items()}
            emit({
                "id": rid,
                "event": "done",
                "model": sep.model_name,
                "frames": int(x.shape[1]),
                "separate_ms": round(separate_ms),
                "encode_ms": round(encode_ms),
                "scale": scale,
                "files": files,
                "residual_db": round(10 * np.log10(res_e / mix_e), 1),
                "levels_db": levels,
            })
        except Exception as e:  # noqa: BLE001
            traceback.print_exc(file=sys.stderr)
            emit({"id": rid, "event": "error", "error": f"{type(e).__name__}: {e}"})
    return 0


if __name__ == "__main__":
    sys.exit(main())
