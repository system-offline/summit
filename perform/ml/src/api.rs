//! `ml.*` JSON methods, reached through `sc_call` (perform_ffi routes the prefix here). Tracks by uid.
//!
//! | method | params | result |
//! |---|---|---|
//! | `ml.status` | – | runtime, model files, counts (embedded / queued / failed / unplaced), index, last job, paused |
//! | `ml.search` | `q`, `n`=60, `mode`=vibe\|both | `[{uid, score}]` (score 0…1, best first), `ms` |
//! | `ml.similar` | `uid`, `k`=10, `space`=combined | `[uid]` |
//! | `ml.suggest` | `uids`, `k`=20, `space` | `[uid]` |
//! | `ml.discover` | `space`, `n`=20, `exclude`=[uid] | `{far, near, basis}` |
//! | `ml.layout_new` | `uids`? | places tracks without a map point: `{placed: {space: n}, ms}` |
//! | `ml.queue_missing` | – | queues tracks without embeddings: count |
//! | `ml.track` | `uid` | the "why" view for one track |
//! | `ml.pause` | `paused` | Live mode: hold embedding jobs |
//! | `ml.consistency` | `space`, `sample`=300 | leave-one-out check of map placement |
//! | `ml.warm` | – | load the text model in the background (first search is then fast) |

use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Value};
use summit_core::db::now_ms;
use summit_core::jobs::Queue;
use summit_core::Db;

use crate::service::{self, service};
use crate::{layout, text};

pub fn handles(method: &str) -> bool {
    method.starts_with("ml.")
}

fn s<'a>(p: &'a Value, k: &str) -> Option<&'a str> {
    p.get(k).and_then(Value::as_str)
}
fn u(p: &Value, k: &str, d: usize) -> usize {
    p.get(k).and_then(Value::as_u64).map(|x| x as usize).unwrap_or(d)
}
fn uids(p: &Value, k: &str) -> Vec<String> {
    p.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

pub fn call(db: &Arc<Db>, queue: Option<&Queue>, method: &str, p: &Value) -> summit_core::Result<Value> {
    let svc = service(db);
    let space = s(p, "space").unwrap_or(crate::index::DEFAULT_SPACE).to_string();
    Ok(match method {
        "ml.status" => svc.status(queue)?,
        "ml.search" => {
            let q = s(p, "q").unwrap_or("").trim().to_string();
            if q.is_empty() {
                return Ok(json!({"hits": [], "ms": 0}));
            }
            let t0 = Instant::now();
            let v = text::embed(&[q.as_str()])?;
            let ix = svc.index()?;
            let hits = ix.search(&v[0], &q, u(p, "n", 60), s(p, "mode").unwrap_or("vibe"));
            let ms = t0.elapsed().as_secs_f64() * 1e3;
            svc.note_search_ms(ms);
            json!({"hits": hits.into_iter().map(|(uid, score)| json!({"uid": uid, "score": score})).collect::<Vec<_>>(), "ms": ms})
        }
        "ml.similar" => {
            let uid = s(p, "uid").ok_or("uid missing")?;
            json!(svc.index()?.similar(uid, u(p, "k", 10), &space))
        }
        "ml.suggest" => json!(svc.index()?.suggest(&uids(p, "uids"), u(p, "k", 20), &space)),
        "ml.discover" => {
            let ix = svc.index()?;
            let seed = now_ms() as u64 ^ 0x9E37_79B9_7F4A_7C15;
            let d = db.read(|c| Ok(ix.discover(c, &space, u(p, "n", 20), &uids(p, "exclude"), now_ms(), seed)?))?;
            serde_json::to_value(d)?
        }
        "ml.layout_new" => {
            let only: Vec<i64> = if p.get("uids").is_some() {
                let ix = svc.index()?;
                uids(p, "uids").iter().filter_map(|u| ix.by_uid.get(u).map(|&i| ix.ids[i])).collect()
            } else {
                vec![]
            };
            serde_json::to_value(svc.place(&only)?)?
        }
        "ml.queue_missing" => {
            let n = service::queue_missing(db)?;
            if let Some(q) = queue {
                q.notify();
            }
            json!(n)
        }
        "ml.track" => svc.track(s(p, "uid").ok_or("uid missing")?)?,
        "ml.pause" => {
            svc.set_paused(p.get("paused").and_then(Value::as_bool).unwrap_or(true));
            json!({"paused": svc.paused()})
        }
        "ml.consistency" => {
            let ix = svc.index()?;
            let r = db.read(|c| Ok(layout::consistency(c, &ix, &space, u(p, "sample", 300))?))?;
            serde_json::to_value(r)?
        }
        "ml.warm" => {
            std::thread::spawn(|| {
                let _ = text::embed(&["warm up"]);
            });
            json!(true)
        }
        other => return Err(format!("unknown method {other}").into()),
    })
}

/// `call` with string in / string out: `{"ok": result}` or `{"error": "…"}`.
pub fn call_json(db: &Arc<Db>, queue: Option<&Queue>, method: &str, params: &str) -> String {
    let p: Value = if params.trim().is_empty() { json!({}) } else {
        match serde_json::from_str(params) {
            Ok(v) => v,
            Err(e) => return json!({"error": format!("params: {e}")}).to_string(),
        }
    };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(db, queue, method, &p))) {
        Ok(Ok(v)) => json!({"ok": v}).to_string(),
        Ok(Err(e)) => json!({"error": e.to_string()}).to_string(),
        Err(_) => json!({"error": format!("{method}: internal panic")}).to_string(),
    }
}
