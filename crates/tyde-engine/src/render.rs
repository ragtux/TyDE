//! The bitmap cache and the threads that fill it.
//!
//! Views ask for bitmaps from their paint code, every frame, for what is visible: a request either
//! returns a cached bitmap at once or queues a job and returns. Render threads take the newest job
//! first (what was asked for last is what is on screen now), the queue is short and drops its
//! oldest jobs, so scrolling past a hundred pages does not leave a hundred renders behind it.
//! When a job is done the engine's wake callback runs and the view, painting again, finds it.
//!
//! Bitmaps are keyed by content, not by revision: a page by the hash of its frame, a band by the
//! hash of the band's own frame (see [`crate::raster`]). An edit that leaves a page or a band
//! unchanged therefore costs no render. The cache is bounded in bytes and forgets the least
//! recently used bitmaps first.
//!
//! A band's content key is only known once the band has been cut out of its page and hashed,
//! which walks the whole page frame: a fraction of a millisecond per band, but an endless page
//! of thousands of blocks asks for twenty bands at once after every compilation. That work is
//! a job of its own on the render threads too, so that asking from the UI thread never costs
//! more than a lookup: the first request of a band of a new document returns `None` (the view
//! keeps its previous image), and the wake that follows finds the bitmap, usually the cached
//! one of the same content.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use crate::document::Document;
use crate::raster::{self, Bitmap};
use crate::{View, Wake};

/// A bitmap handed to a view.
#[derive(Debug, Clone)]
pub struct Raster {
    pub bitmap: Arc<Bitmap>,
    /// The bitmap is of exactly what was asked for. When `false` it is a stand-in: the same page
    /// index as last rendered for the same view, from an older document or at another scale.
    /// Draw it scaled to the page's current size until the exact one arrives.
    pub exact: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    content: u128,
    scale: u32,
}

/// Memo of band keys, so that asking for the same band every frame costs one lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct BandRequest {
    document: u64,
    page: usize,
    y0: u64,
    y1: u64,
    scale: u32,
}

/// What a job is known by, for dropping duplicates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum JobKey {
    /// A page, or a band whose content is being rendered.
    Render(Key),
    /// A band still to be cut out of its page and hashed.
    Band(BandRequest),
}

enum Target {
    Page(usize),
    /// The band `y0..y1` (points, clamped to the page) of a page.
    Band {
        page: usize,
        y0: f64,
        y1: f64,
    },
}

struct Job {
    key: JobKey,
    document: Arc<Document>,
    target: Target,
    scale: f32,
}

struct Entry {
    bitmap: Arc<Bitmap>,
    used: u64,
}

struct State {
    cache: HashMap<Key, Entry>,
    bytes: usize,
    budget: usize,
    clock: u64,
    queue: Vec<Job>,
    pending: HashSet<JobKey>,
    /// Per view and page index, the last page bitmap rendered or handed out: the stand-in, as
    /// long as the cache still has it.
    last: HashMap<(View, usize), Key>,
    bands: HashMap<BandRequest, Key>,
    shutdown: bool,
}

/// Jobs beyond this many are dropped, oldest first.
const QUEUE: usize = 64;
/// Band keys remembered before the memo is cleared.
const BAND_MEMO: usize = 4096;

pub(crate) struct Renderer {
    state: Mutex<State>,
    work: Condvar,
    wake: Wake,
}

impl Renderer {
    pub(crate) fn start(budget: usize, threads: usize, wake: Wake) -> Arc<Self> {
        let renderer = Arc::new(Self {
            state: Mutex::new(State {
                cache: HashMap::new(),
                bytes: 0,
                budget,
                clock: 0,
                queue: Vec::new(),
                pending: HashSet::new(),
                last: HashMap::new(),
                bands: HashMap::new(),
                shutdown: false,
            }),
            work: Condvar::new(),
            wake,
        });
        for i in 0..threads.max(1) {
            let renderer = renderer.clone();
            std::thread::Builder::new()
                .name(format!("tyde-render-{i}"))
                .spawn(move || renderer.run())
                .expect("spawning a render thread");
        }
        renderer
    }

    pub(crate) fn shutdown(&self) {
        self.lock().shutdown = true;
        self.work.notify_all();
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn page(&self, document: &Arc<Document>, page: usize, scale: f32) -> Option<Raster> {
        let info = document.pages().get(page)?;
        let scale = raster::clamp_scale(scale);
        let key = Key {
            content: info.hash,
            scale: scale.to_bits(),
        };
        let mut state = self.lock();
        if let Some(bitmap) = state.hit(key) {
            // A page that stayed the same across an edit is the current stand-in too.
            state.last.insert((document.view(), page), key);
            return Some(Raster {
                bitmap,
                exact: true,
            });
        }
        self.enqueue(
            &mut state,
            Job {
                key: JobKey::Render(key),
                document: document.clone(),
                target: Target::Page(page),
                scale,
            },
        );
        let stand_in = *state.last.get(&(document.view(), page))?;
        state.hit(stand_in).map(|bitmap| Raster {
            bitmap,
            exact: false,
        })
    }

    pub(crate) fn band(
        &self,
        document: &Arc<Document>,
        page: usize,
        y0: f64,
        y1: f64,
        scale: f32,
    ) -> Option<Arc<Bitmap>> {
        let (_, y0, y1) = document.band(page, y0, y1)?;
        let scale = raster::clamp_scale(scale);
        let request = BandRequest {
            document: document.id(),
            page,
            y0: y0.to_bits(),
            y1: y1.to_bits(),
            scale: scale.to_bits(),
        };
        let mut state = self.lock();
        if let Some(key) = state.bands.get(&request).copied() {
            if let Some(bitmap) = state.hit(key) {
                return Some(bitmap);
            }
        }
        // Cut, hashed and rendered (or found in the cache) on a render thread.
        self.enqueue(
            &mut state,
            Job {
                key: JobKey::Band(request),
                document: document.clone(),
                target: Target::Band { page, y0, y1 },
                scale,
            },
        );
        None
    }

    fn enqueue(&self, state: &mut State, job: Job) {
        if !state.pending.insert(job.key) {
            // Queued or rendering already; move a queued one to the front.
            if let Some(i) = state.queue.iter().position(|j| j.key == job.key) {
                let job = state.queue.remove(i);
                state.queue.push(job);
            }
            return;
        }
        state.queue.push(job);
        if state.queue.len() > QUEUE {
            let dropped = state.queue.remove(0);
            state.pending.remove(&dropped.key);
        }
        self.work.notify_one();
    }

    fn run(&self) {
        loop {
            let job = {
                let mut state = self.lock();
                loop {
                    if state.shutdown {
                        return;
                    }
                    if let Some(job) = state.queue.pop() {
                        break job;
                    }
                    state = self.work.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            };
            match job.target {
                Target::Page(page) => {
                    let JobKey::Render(key) = job.key else {
                        continue;
                    };
                    let bitmap = match job.document.typst().pages().get(page) {
                        Some(p) => Arc::new(raster::render(p, job.scale)),
                        None => {
                            self.lock().pending.remove(&job.key);
                            continue;
                        }
                    };
                    let mut state = self.lock();
                    state.pending.remove(&job.key);
                    state.last.insert((job.document.view(), page), key);
                    state.insert(key, bitmap);
                }
                Target::Band { page, y0, y1 } => {
                    if !self.band_job(&job, page, y0, y1) {
                        continue;
                    }
                }
            }
            (self.wake)();
        }
    }

    /// Cuts a band out of its page and hashes it, then renders it unless a bitmap of the same
    /// content is cached or being rendered. Whether the view should be woken.
    fn band_job(&self, job: &Job, page: usize, y0: f64, y1: f64) -> bool {
        let JobKey::Band(request) = job.key else {
            return false;
        };
        let Some(page_ref) = job.document.typst().pages().get(page) else {
            self.lock().pending.remove(&job.key);
            return false;
        };
        let band = raster::band_page(page_ref, y0, y1);
        let key = Key {
            content: typst::utils::hash128(&(&band.frame, &band.fill)),
            scale: job.scale.to_bits(),
        };
        {
            let mut state = self.lock();
            state.pending.remove(&job.key);
            if state.bands.len() >= BAND_MEMO {
                state.bands.clear();
            }
            state.bands.insert(request, key);
            if state.cache.contains_key(&key) {
                return true;
            }
            // Another thread renders the same content; its wake will do.
            if !state.pending.insert(JobKey::Render(key)) {
                return false;
            }
        }
        let bitmap = Arc::new(raster::render(&band, job.scale));
        let mut state = self.lock();
        state.pending.remove(&JobKey::Render(key));
        state.insert(key, bitmap);
        true
    }
}

impl State {
    fn hit(&mut self, key: Key) -> Option<Arc<Bitmap>> {
        self.clock += 1;
        let clock = self.clock;
        let entry = self.cache.get_mut(&key)?;
        entry.used = clock;
        Some(entry.bitmap.clone())
    }

    fn insert(&mut self, key: Key, bitmap: Arc<Bitmap>) {
        self.clock += 1;
        self.bytes += bitmap.byte_len();
        if let Some(old) = self.cache.insert(
            key,
            Entry {
                bitmap,
                used: self.clock,
            },
        ) {
            self.bytes -= old.bitmap.byte_len();
        }
        while self.bytes > self.budget && self.cache.len() > 1 {
            let Some((&oldest, _)) = self
                .cache
                .iter()
                .filter(|(k, _)| **k != key)
                .min_by_key(|(_, e)| e.used)
            else {
                break;
            };
            if let Some(entry) = self.cache.remove(&oldest) {
                self.bytes -= entry.bitmap.byte_len();
            }
        }
    }
}
