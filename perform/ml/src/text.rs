//! CLAP text tower: "search a vibe" (text → unit vector in CLAP's audio space), as `clap_text.py` did.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use tokenizers::Tokenizer;

use crate::{dsp, models};

fn tokenizer() -> Result<&'static Tokenizer, String> {
    static T: OnceLock<Result<Tokenizer, String>> = OnceLock::new();
    T.get_or_init(|| {
        let p = models::tokenizer_path();
        let mut t = Tokenizer::from_file(&p).map_err(|e| format!("tokenizer {}: {e}", p.display()))?;
        // the saved fast tokenizer may carry padding/truncation settings; we pad ourselves
        t.with_padding(None);
        let _ = t.with_truncation(Some(tokenizers::TruncationParams { max_length: 512, ..Default::default() }));
        Ok(t)
    })
    .as_ref()
    .map_err(|e| e.clone())
}

fn cache() -> &'static Mutex<HashMap<String, Vec<f32>>> {
    static C: OnceLock<Mutex<HashMap<String, Vec<f32>>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Unit-normalised text embeddings (one per text). Recent queries are kept in memory.
pub fn embed(texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
    let mut out: Vec<Option<Vec<f32>>> = {
        let c = cache().lock().unwrap();
        texts.iter().map(|t| c.get(*t).cloned()).collect()
    };
    let missing: Vec<usize> = (0..texts.len()).filter(|&i| out[i].is_none()).collect();
    if !missing.is_empty() {
        let tok = tokenizer()?;
        let encs = tok
            .encode_batch(missing.iter().map(|&i| texts[i]).collect::<Vec<_>>(), true)
            .map_err(|e| format!("tokenize: {e}"))?;
        let l = encs.iter().map(|e| e.get_ids().len()).max().unwrap_or(2).max(2);
        let b = encs.len();
        let mut ids = vec![1i64; b * l]; // RoBERTa <pad> = 1
        let mut mask = vec![0i64; b * l];
        for (r, e) in encs.iter().enumerate() {
            for (k, &id) in e.get_ids().iter().enumerate() {
                ids[r * l + k] = id as i64;
                mask[r * l + k] = 1;
            }
        }
        let embs = models::run_clap_text(&ids, &mask, b, l)?;
        let mut c = cache().lock().unwrap();
        if c.len() > 2048 {
            c.clear();
        }
        for (&i, mut e) in missing.iter().zip(embs) {
            dsp::l2_normalize(&mut e);
            c.insert(texts[i].to_string(), e.clone());
            out[i] = Some(e);
        }
    }
    Ok(out.into_iter().map(Option::unwrap).collect())
}

/// Token ids as the model sees them (for tests / the inspect view).
pub fn token_ids(text: &str) -> Result<Vec<u32>, String> {
    Ok(tokenizer()?.encode(text, true).map_err(|e| e.to_string())?.get_ids().to_vec())
}
