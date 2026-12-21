//! The background PDF engine: one raster thread + rayon post-processing + LRU cache.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender};
use parking_lot::{Condvar, Mutex};

use crate::cache::PageCache;
use crate::mips::build_mip_chain;
use crate::raster::{Rasterizer, RasterizerFactory};
use crate::types::{DocId, DocumentInfo, PageImage, PageKey, RenderRequest};

#[derive(Debug)]
pub enum PdfEvent {
    /// The backend failed to initialise (e.g. `pdfium.dll` not found). Fatal for PDFs.
    BackendFailed(String),
    Opened(DocumentInfo),
    OpenFailed {
        doc: DocId,
        path: PathBuf,
        error: String,
    },
    PageReady(Arc<PageImage>),
    /// Text (with character positions) of a page, from [`PdfEngine::request_text`].
    TextReady {
        doc: DocId,
        text: Arc<crate::PageText>,
    },
    PageFailed {
        doc: DocId,
        key: PageKey,
        error: String,
    },
}

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// RAM budget for rendered pages (all mip levels included).
    pub cache_budget_bytes: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            cache_budget_bytes: 384 * 1024 * 1024,
        }
    }
}

struct QueueState {
    pending_open: Option<(DocId, PathBuf)>,
    /// Sorted so that `pop()` yields the *most urgent* (lowest priority value) request.
    queue: Vec<RenderRequest>,
    /// Pages whose text to extract, done only when no page render is waiting.
    text_queue: std::collections::VecDeque<u32>,
    shutdown: bool,
}

struct Shared {
    state: Mutex<QueueState>,
    wake: Condvar,
    cache: Mutex<PageCache>,
    in_flight: Mutex<HashSet<PageKey>>,
    current_doc: AtomicU64,
    backend_error: Mutex<Option<String>>,
    events: Sender<PdfEvent>,
    notify: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn send(&self, ev: PdfEvent) {
        let _ = self.events.send(ev);
        (self.notify)();
    }

    fn is_current(&self, doc: DocId) -> bool {
        self.current_doc.load(Ordering::Acquire) == doc
    }
}

pub struct PdfEngine {
    shared: Arc<Shared>,
    events: Receiver<PdfEvent>,
    thread: Option<JoinHandle<()>>,
    next_doc: DocId,
}

impl PdfEngine {
    /// Start the raster thread. `factory` builds the backend on that thread; `notify` is
    /// called (from any thread) whenever new events are available — the app uses it to
    /// wake the winit event loop via an `EventLoopProxy`.
    pub fn start(
        factory: RasterizerFactory,
        config: EngineConfig,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        let shared = Arc::new(Shared {
            state: Mutex::new(QueueState {
                pending_open: None,
                queue: Vec::new(),
                text_queue: Default::default(),
                shutdown: false,
            }),
            wake: Condvar::new(),
            cache: Mutex::new(PageCache::new(config.cache_budget_bytes)),
            in_flight: Mutex::new(HashSet::new()),
            current_doc: AtomicU64::new(0),
            backend_error: Mutex::new(None),
            events: tx,
            notify: Box::new(notify),
        });
        let worker = shared.clone();
        let thread = std::thread::Builder::new()
            .name("pdf-raster".into())
            .spawn(move || raster_thread(worker, factory))
            .expect("spawn pdf raster thread");
        Self {
            shared,
            events: rx,
            thread: Some(thread),
            next_doc: 1,
        }
    }

    /// Open a document asynchronously. Returns its [`DocId`]; an `Opened`/`OpenFailed`
    /// event follows. Any queued work for the previous document is discarded.
    pub fn open(&mut self, path: &Path) -> DocId {
        let doc = self.next_doc;
        self.next_doc += 1;
        if let Some(err) = self.shared.backend_error.lock().clone() {
            self.shared.send(PdfEvent::OpenFailed {
                doc,
                path: path.into(),
                error: err,
            });
            return doc;
        }
        self.shared.current_doc.store(doc, Ordering::Release);
        self.shared.cache.lock().clear();
        let mut st = self.shared.state.lock();
        st.queue.clear();
        st.text_queue.clear();
        st.pending_open = Some((doc, path.to_path_buf()));
        drop(st);
        self.shared.wake.notify_one();
        doc
    }

    /// Replace the render queue with `requests` for `doc`. Requests already satisfied by
    /// the RAM cache produce an immediate `PageReady`; requests that are currently being
    /// rendered are not duplicated. Everything previously queued but not listed again is
    /// dropped — this is how prefetch for spreads the reader flipped past gets cancelled.
    pub fn request(&self, doc: DocId, requests: &[RenderRequest]) {
        if !self.shared.is_current(doc) {
            return;
        }
        let mut misses = Vec::with_capacity(requests.len());
        {
            let mut cache = self.shared.cache.lock();
            let in_flight = self.shared.in_flight.lock();
            for r in requests {
                if let Some(img) = cache.get(&r.key) {
                    let _ = self.shared.events.send(PdfEvent::PageReady(img));
                } else if !in_flight.contains(&r.key) {
                    misses.push(*r);
                }
            }
        }
        misses.sort_by_key(|r| std::cmp::Reverse(r.priority));
        misses.dedup_by_key(|r| r.key);
        let mut st = self.shared.state.lock();
        st.queue = misses;
        drop(st);
        self.shared.wake.notify_one();
        (self.shared.notify)();
    }

    /// Queue text extraction for `pages` of `doc` (background, after any page renders).
    pub fn request_text(&self, doc: DocId, pages: impl IntoIterator<Item = u32>) {
        if !self.shared.is_current(doc) {
            return;
        }
        let mut st = self.shared.state.lock();
        st.text_queue.extend(pages);
        drop(st);
        self.shared.wake.notify_one();
    }

    /// Drain all pending events (non-blocking).
    pub fn poll(&self) -> impl Iterator<Item = PdfEvent> + '_ {
        self.events.try_iter()
    }

    pub fn cache_stats(&self) -> (usize, usize) {
        let c = self.shared.cache.lock();
        (c.len(), c.bytes())
    }
}

impl Drop for PdfEngine {
    fn drop(&mut self) {
        self.shared.state.lock().shutdown = true;
        self.shared.wake.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn raster_thread(shared: Arc<Shared>, factory: RasterizerFactory) {
    let mut raster: Box<dyn Rasterizer> = match factory() {
        Ok(r) => r,
        Err(e) => {
            let msg = e.to_string();
            log::error!("PDF backend failed: {msg}");
            *shared.backend_error.lock() = Some(msg.clone());
            shared.send(PdfEvent::BackendFailed(msg));
            return;
        }
    };

    loop {
        let mut st = shared.state.lock();
        while !st.shutdown
            && st.pending_open.is_none()
            && st.queue.is_empty()
            && st.text_queue.is_empty()
        {
            shared.wake.wait(&mut st);
        }
        if st.shutdown {
            break;
        }
        if let Some((doc, path)) = st.pending_open.take() {
            drop(st);
            raster.close();
            let ev = match raster.open(doc, &path) {
                Ok(info) => PdfEvent::Opened(info),
                Err(e) => PdfEvent::OpenFailed {
                    doc,
                    path,
                    error: e.to_string(),
                },
            };
            shared.send(ev);
            continue;
        }
        let Some(req) = st.queue.pop() else {
            // No page to render: extract one page of text, then check again.
            if let Some(page) = st.text_queue.pop_front() {
                drop(st);
                let doc = shared.current_doc.load(Ordering::Acquire);
                match raster.page_text(page) {
                    Ok(text) => shared.send(PdfEvent::TextReady {
                        doc,
                        text: Arc::new(text),
                    }),
                    Err(e) => log::debug!("no text for page {page}: {e}"),
                }
            }
            continue;
        };
        drop(st);

        let doc = shared.current_doc.load(Ordering::Acquire);
        if shared.cache.lock().contains(&req.key) || !shared.in_flight.lock().insert(req.key) {
            continue;
        }

        // TODO(perf): for zoom levels beyond the top tier, render visible *tiles* of the
        // page (PdfRenderConfig clip/translate) instead of ever-larger whole bitmaps.
        let started = std::time::Instant::now();
        match raster.render(req.key.page, req.key.tier.height_px()) {
            Ok(img) => {
                log::debug!(
                    "rasterised page {} @{}px in {:?}",
                    req.key.page,
                    img.height,
                    started.elapsed()
                );
                // Hand the CPU-heavy mip chain to rayon and immediately go back to
                // rasterising the next page.
                let shared = shared.clone();
                rayon::spawn(move || {
                    let mips = build_mip_chain(img.rgba, img.width, img.height);
                    let page = Arc::new(PageImage {
                        doc,
                        key: req.key,
                        width: img.width,
                        height: img.height,
                        mips,
                    });
                    shared.in_flight.lock().remove(&req.key);
                    if shared.is_current(doc) {
                        shared.cache.lock().insert(page.clone());
                        shared.send(PdfEvent::PageReady(page));
                    }
                });
            }
            Err(e) => {
                shared.in_flight.lock().remove(&req.key);
                shared.send(PdfEvent::PageFailed {
                    doc,
                    key: req.key,
                    error: e.to_string(),
                });
            }
        }
    }
    raster.close();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo_backend::DemoRasterizer;
    use crate::types::ResolutionTier;
    use std::time::Duration;

    fn wait_for<F: FnMut(&PdfEvent) -> bool>(engine: &PdfEngine, mut f: F) -> PdfEvent {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(ev) = engine.events.recv_timeout(Duration::from_millis(50)) {
                if f(&ev) {
                    return ev;
                }
            }
            assert!(std::time::Instant::now() < deadline, "timed out");
        }
    }

    #[test]
    fn opens_renders_and_caches() {
        let mut engine =
            PdfEngine::start(DemoRasterizer::factory(12), EngineConfig::default(), || {});
        let doc = engine.open(Path::new("demo.pdf"));
        let PdfEvent::Opened(info) = wait_for(&engine, |e| matches!(e, PdfEvent::Opened(_))) else {
            unreachable!()
        };
        assert_eq!((info.doc, info.page_count), (doc, 12));

        let key = PageKey {
            page: 3,
            tier: ResolutionTier(0),
        };
        engine.request(doc, &[RenderRequest { key, priority: 0 }]);
        let PdfEvent::PageReady(img) = wait_for(&engine, |e| matches!(e, PdfEvent::PageReady(_)))
        else {
            unreachable!()
        };
        assert_eq!(img.key, key);
        assert_eq!(img.height, ResolutionTier(0).height_px());
        assert!(img.mips.len() > 5);

        // Second request is a cache hit → event arrives without hitting the raster thread.
        engine.request(doc, &[RenderRequest { key, priority: 0 }]);
        assert!(matches!(
            engine.events.try_recv(),
            Ok(PdfEvent::PageReady(_))
        ));
        assert_eq!(engine.cache_stats().0, 1);
    }

    #[test]
    fn stale_document_requests_are_ignored() {
        let mut engine =
            PdfEngine::start(DemoRasterizer::factory(4), EngineConfig::default(), || {});
        let old = engine.open(Path::new("a.pdf"));
        let new = engine.open(Path::new("b.pdf"));
        assert_ne!(old, new);
        let key = PageKey {
            page: 0,
            tier: ResolutionTier(0),
        };
        engine.request(old, &[RenderRequest { key, priority: 0 }]);
        assert!(engine.shared.state.lock().queue.is_empty());
    }

    #[test]
    fn backend_failure_is_reported() {
        let mut engine = PdfEngine::start(
            Box::new(|| Err(crate::RasterError::Library("missing".into()))),
            EngineConfig::default(),
            || {},
        );
        wait_for(&engine, |e| matches!(e, PdfEvent::BackendFailed(_)));
        engine.open(Path::new("x.pdf"));
        wait_for(&engine, |e| matches!(e, PdfEvent::OpenFailed { .. }));
    }
}
