//! An open book: document info, spread layout, turn state, persisted annotations, and the
//! policy deciding which pages to rasterise at which resolution.

use book_state::{BookId, Library, SpreadLayout};
use pdf_loader::{DocId, DocumentInfo, PageKey, RenderRequest, ResolutionTier};
use render_3d::{BookGeometry, Camera, PageSlot, PageTurner, TextureCache, TurnDir, TurningSheet};

pub struct Reader {
    pub doc: DocId,
    pub info: DocumentInfo,
    pub book_id: BookId,
    pub layout: SpreadLayout,
    pub turner: PageTurner,
    pub bookmarks: Vec<(u32, String)>,
    pub notes: Vec<(u32, String)>,
    pub toc: Vec<ui_hud::TocItem>,
    last_requests: Vec<RenderRequest>,
}

impl Reader {
    pub fn new(info: DocumentInfo, library: &Library) -> anyhow::Result<Self> {
        let record = library.open_book(&info.path, &info.title, info.page_count)?;
        let layout = SpreadLayout::new(info.page_count);
        let spread = layout.spread_of_page(record.current_page);
        let toc = info
            .outline
            .iter()
            .map(|e| ui_hud::TocItem {
                title: e.title.clone(),
                page: e.page,
                depth: e.depth,
            })
            .collect();
        let mut reader = Self {
            doc: info.doc,
            book_id: record.id,
            turner: PageTurner::new(spread, layout.last_spread()),
            layout,
            info,
            bookmarks: Vec::new(),
            notes: Vec::new(),
            toc,
            last_requests: Vec::new(),
        };
        reader.reload_annotations(library)?;
        Ok(reader)
    }

    pub fn reload_annotations(&mut self, library: &Library) -> anyhow::Result<()> {
        self.bookmarks = library
            .bookmarks(self.book_id)?
            .into_iter()
            .map(|b| (b.page, b.label))
            .collect();
        self.notes = library
            .notes(self.book_id)?
            .into_iter()
            .map(|n| (n.page, n.body))
            .collect();
        Ok(())
    }

    pub fn spread(&self) -> usize {
        self.turner.spread()
    }

    /// Pages shown when nothing is turning.
    pub fn visible_pages(&self) -> (Option<u32>, Option<u32>) {
        let s = self.layout.spread(self.spread());
        (s.left, s.right)
    }

    pub fn progress_page(&self) -> u32 {
        self.layout.progress_page(self.spread())
    }

    pub fn is_bookmarked(&self) -> bool {
        let (l, r) = self.visible_pages();
        self.bookmarks
            .iter()
            .any(|(p, _)| Some(*p) == l || Some(*p) == r)
    }

    /// Toggle the bookmark for the current spread, labelled with the nearest TOC heading.
    pub fn toggle_bookmark(&mut self, library: &Library) -> anyhow::Result<()> {
        let (l, r) = self.visible_pages();
        let existing: Vec<u32> = self
            .bookmarks
            .iter()
            .map(|(p, _)| *p)
            .filter(|p| Some(*p) == l || Some(*p) == r)
            .collect();
        if existing.is_empty() {
            let page = self.progress_page();
            let label = self
                .toc
                .iter()
                .rfind(|t| t.page.is_some_and(|p| p <= page))
                .map(|t| t.title.clone())
                .unwrap_or_default();
            library.add_bookmark(self.book_id, page, &label)?;
        } else {
            for p in existing {
                library.remove_bookmark(self.book_id, p)?;
            }
        }
        self.reload_annotations(library)
    }

    /// Navigate to `page`: animate a few quick flips when close, jump when far.
    pub fn go_to_page(&mut self, page: u32) {
        let target = self.layout.spread_of_page(page);
        let from = self.turner.destination();
        let dist = target as i64 - from as i64;
        if dist == 0 {
            return;
        }
        if dist.abs() <= 3 && self.turner.is_idle() {
            let dir = if dist > 0 {
                TurnDir::Forward
            } else {
                TurnDir::Backward
            };
            for _ in 0..dist.abs() {
                self.turner.flip(dir);
            }
        } else {
            self.turner.jump_to(target, self.layout.last_spread());
        }
    }

    /// Book geometry for this frame (stack thickness follows the turn progress).
    pub fn geometry(&self) -> BookGeometry {
        let lf = match self.turner.active() {
            Some(t) => {
                let a = self.layout.left_fraction(t.sheet);
                let b = self.layout.left_fraction(t.sheet + 1);
                a + (b - a) * t.progress()
            }
            None => self.layout.left_fraction(self.spread()),
        };
        // TODO: per-page aspect for PDFs that mix page sizes (currently page 0 decides).
        BookGeometry::new(self.info.aspect(0), self.info.page_count, lf)
    }

    /// Static left/right pages and the turning sheet, if any.
    pub fn slots(&self) -> (PageSlot, PageSlot, Option<TurningSheet>) {
        match self.turner.active() {
            Some(t) => {
                let a = self.layout.spread(t.sheet);
                let b = self.layout.spread(t.sheet + 1);
                (
                    PageSlot::from_page(a.left),
                    PageSlot::from_page(b.right),
                    Some(TurningSheet {
                        front: PageSlot::from_page(a.right),
                        back: PageSlot::from_page(b.left),
                        curl: t.curl,
                    }),
                )
            }
            None => {
                let (l, r) = self.visible_pages();
                (PageSlot::from_page(l), PageSlot::from_page(r), None)
            }
        }
    }

    /// Resolution tier the visible pages deserve at the current zoom.
    pub fn wanted_tier(&self, camera: &Camera, max_texture: u32) -> ResolutionTier {
        // 1.15× headroom: pages slightly larger than the screen still look crisp,
        // and the turning sheet is often seen closer than the flat pages.
        ResolutionTier::for_height(camera.page_height_px(1.0) * 1.15, max_texture)
    }

    /// Build the prioritised render queue and send it if it changed.
    /// Returns how many on-screen pages are still below the wanted resolution.
    pub fn schedule(
        &mut self,
        engine: &pdf_loader::PdfEngine,
        gpu: &TextureCache,
        tier: ResolutionTier,
    ) -> usize {
        let mut wants: Vec<RenderRequest> = Vec::new();
        let mut missing_visible = 0;
        let want = |page: Option<u32>,
                    tier: ResolutionTier,
                    priority: u8,
                    wants: &mut Vec<RenderRequest>|
         -> bool {
            let Some(page) = page else { return false };
            let have = gpu.tier_of(page);
            if have.is_some_and(|t| t >= tier) {
                return false;
            }
            // Progressive: something low-res first, then the sharp version.
            if have.is_none() && tier > ResolutionTier::LOWEST {
                wants.push(RenderRequest {
                    key: PageKey {
                        page,
                        tier: ResolutionTier::LOWEST,
                    },
                    priority,
                });
            }
            wants.push(RenderRequest {
                key: PageKey { page, tier },
                priority: priority.saturating_add(1),
            });
            true
        };

        // 1. What is on screen right now (including both faces of a turning sheet).
        let (l, r, turning) = self.slots();
        for slot in [
            Some(l),
            Some(r),
            turning.map(|t| t.front),
            turning.map(|t| t.back),
        ]
        .into_iter()
        .flatten()
        {
            if let PageSlot::Page(p) = slot {
                if want(Some(p), tier, 0, &mut wants) {
                    missing_visible += 1;
                }
            }
        }
        // 2. Where queued flips will land.
        let dest = self.layout.spread(self.turner.destination());
        want(dest.left, tier, 2, &mut wants);
        want(dest.right, tier, 2, &mut wants);
        // 3. Read-ahead: three spreads forward, one back, at a modest resolution.
        let prefetch_tier = tier.min(ResolutionTier(1));
        let base = self.turner.destination() as i64;
        for (offset, prio) in [(1i64, 4u8), (-1, 5), (2, 6), (3, 8)] {
            let s = base + offset;
            if s < 0 || s > self.layout.last_spread() as i64 {
                continue;
            }
            let sp = self.layout.spread(s as usize);
            want(sp.left, prefetch_tier, prio, &mut wants);
            want(sp.right, prefetch_tier, prio, &mut wants);
        }

        if wants != self.last_requests {
            engine.request(self.doc, &wants);
            self.last_requests = wants;
        }
        missing_visible
    }
}
