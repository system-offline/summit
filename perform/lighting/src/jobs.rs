//! Light-show generation jobs: analyse + generate + save on a worker thread, with progress for
//! the UI. Threads exist only while a job runs; dropping `Jobs` cancels and joins them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use crate::analysis::{analyze, AnalysisRequest};
use crate::generate::generate;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobState {
    pub id: u64,
    pub track_id: String,
    /// 0..1 (analysis is 0..0.9, generation + save the rest).
    pub progress: f32,
    pub done: bool,
    pub error: Option<String>,
    /// Saved show file when done.
    pub show_path: Option<String>,
    pub elapsed_ms: f64,
    /// The track's active show is user-edited, so the new show was kept aside
    /// (`shows/<id>.generated.json`) instead of replacing the edit (see `edit.rs`).
    pub kept_user_edit: bool,
    /// [songform2] What the job is doing, for the progress line: "analyse" (decode + analysis), "stems" (the
    /// section model is having the track's stems separated), "model" (the section model is listening),
    /// "show" (generating + saving), "themes" (the colour set's variants).
    pub stage: String,
    /// Whether the section model's view went into the show's sections (None until the analysis is done).
    pub model_used: Option<bool>,
    /// The model did not listen but would on a pass that may separate stems (a batch's first, fast pass).
    pub model_pending: bool,
    /// Why the model did not listen ("" when it did, or when Sections is not a fused choice).
    pub model_note: String,
    /// [colorsets] Themed variants made with the show (the colour set's themes; 0 = none asked).
    pub themes: usize,
}

struct Job {
    state: Arc<Mutex<JobState>>,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// [zerocopy] Generation jobs running now (process-wide), for the lighting region: no lock to read.
pub static RUNNING: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[derive(Default)]
pub struct Jobs {
    next: u64,
    jobs: Vec<Job>,
}

impl Jobs {
    pub fn new() -> Jobs {
        Jobs::default()
    }

    /// Start generating a show for a track; returns the job id.
    pub fn start(&mut self, req: AnalysisRequest, style: String) -> u64 {
        self.reap();
        self.next += 1;
        let id = self.next;
        let state = Arc::new(Mutex::new(JobState { id, track_id: req.track_id.clone(), ..Default::default() }));
        let cancel = Arc::new(AtomicBool::new(false));
        let (st, c) = (state.clone(), cancel.clone());
        RUNNING.fetch_add(1, Ordering::Relaxed); // [zerocopy]
        let thread = std::thread::Builder::new()
            .name("summit-lighting-gen".into())
            .spawn(move || {
                let t0 = Instant::now();
                let set = |f: &dyn Fn(&mut JobState)| {
                    let mut s = st.lock().unwrap();
                    f(&mut s);
                    s.elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
                };
                let prog = |x: f32| set(&|s: &mut JobState| s.progress = x.clamp(0.0, 1.0) * 0.9);
                // [fuse] making a show is the user asking for this track: the section model may separate its
                // stems. Not in a batch (`"bulk": true` in the parameters): a library-wide Generate uses only
                // stems that are already prepared.
                let bulk = serde_json::from_str::<serde_json::Value>(&style).ok().is_some_and(|v| v.get("bulk").and_then(|b| b.as_bool()) == Some(true));
                // [r35] A library-wide run stays below the UI and the decks.
                #[cfg(target_os = "macos")]
                if bulk {
                    // SAFETY: changes only this thread's scheduling class.
                    unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0) };
                }
                let allow = if bulk { summit_analysis::sections_ml::Stems::Cached } else { summit_analysis::sections_ml::Stems::Separate };
                set(&|s: &mut JobState| s.stage = "analyse".into());
                let st2 = st.clone();
                let staged = move |name: &str| st2.lock().unwrap().stage = name.to_string();
                let r = summit_analysis::sections_ml::with_stage(staged, || summit_analysis::sections_ml::with_stems(allow, || analyze(&req, &prog, &c))).and_then(|mut a| {
                    if c.load(Ordering::Relaxed) {
                        return Err("cancelled".to_string());
                    }
                    set(&|s: &mut JobState| {
                        s.stage = "show".into();
                        if let Some(rep) = &a.fused {
                            s.model_used = Some(rep.model_used);
                            s.model_pending = rep.model_pending;
                            s.model_note = rep.model_note.clone();
                        }
                    });
                    // an empty show would play dark: without one the track keeps the automatic look
                    if a.beats.is_empty() || a.sections.is_empty() {
                        return Err("no beats found in this track (too short or silent): it keeps the automatic look".into());
                    }
                    // cached for "regenerate this section" (best effort)
                    let _ = crate::edit::save_analysis(&a);
                    let sync = crate::dropsync::before_generate(&mut a); // [dropsync] drops onto the analysis layer's
                    let mut show = generate(&a, &style);
                    show.sync = Some(sync); // [dropsync]
                    // [fuse] what made the sections, for the timeline's "why"
                    if let Some(rep) = &a.fused {
                        show.meta.notes.push(rep.summary());
                    }
                    show.meta.created = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                    // [energy] the Low variant: same analysis, same parameters, the Low profile; kept
                    // beside the show (`shows-low/`), stamped with this show's fingerprint
                    let mut low = crate::energy::store::generate_low(&a, &style);
                    let saved = crate::edit::save_generated(&show)?;
                    let _ = crate::energy::store::save_low(&show, &mut low);
                    // [colorsets] "Generate with <colour set>": the same plan in each of the set's
                    // themes, High and Low, kept beside the show (`shows-themes/`)
                    if !saved.kept_user_edit && style.contains("\"colorset\"") {
                        set(&|s: &mut JobState| s.stage = "themes".into());
                        let (n, ms) = crate::colorsets::store::generate_variants(&a, &style, &show);
                        set(&|s: &mut JobState| s.themes = n);
                        let _ = ms;
                    }
                    Ok(saved)
                });
                match r {
                    Ok(g) => set(&|s: &mut JobState| {
                        s.progress = 1.0;
                        s.done = true; RUNNING.fetch_sub(1, Ordering::Relaxed);
                        s.show_path = Some(g.path.clone());
                        s.kept_user_edit = g.kept_user_edit;
                    }),
                    Err(e) => set(&|s: &mut JobState| {
                        s.done = true; RUNNING.fetch_sub(1, Ordering::Relaxed);
                        s.error = Some(e.clone());
                    }),
                }
            })
            .expect("spawn generator");
        self.jobs.push(Job { state, cancel, thread: Some(thread) });
        id
    }

    pub fn state(&self, id: u64) -> Option<JobState> {
        self.jobs.iter().map(|j| j.state.lock().unwrap().clone()).find(|s| s.id == id)
    }

    pub fn cancel(&self, id: u64) {
        for j in &self.jobs {
            if j.state.lock().unwrap().id == id {
                j.cancel.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Join finished workers; keep the last 32 finished states for polling.
    pub fn reap(&mut self) {
        for j in &mut self.jobs {
            if j.state.lock().unwrap().done {
                if let Some(t) = j.thread.take() {
                    let _ = t.join();
                }
            }
        }
        let finished = self.jobs.iter().filter(|j| j.thread.is_none()).count();
        if finished > 32 {
            let mut drop_n = finished - 32;
            self.jobs.retain(|j| {
                if drop_n > 0 && j.thread.is_none() {
                    drop_n -= 1;
                    false
                } else {
                    true
                }
            });
        }
    }

    pub fn running(&self) -> usize {
        self.jobs.iter().filter(|j| !j.state.lock().unwrap().done).count()
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        for j in &self.jobs {
            j.cancel.store(true, Ordering::Relaxed);
        }
        for j in &mut self.jobs {
            if let Some(t) = j.thread.take() {
                let _ = t.join();
            }
        }
    }
}
