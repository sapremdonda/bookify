//! Byte-budgeted LRU cache of rendered pages (CPU side).
//!
//! The GPU keeps its own, smaller LRU of uploaded textures (`render_3d::TextureCache`);
//! this cache sits behind it so flipping back to a recently read page re-uploads from
//! RAM instead of re-rasterising.

use std::sync::Arc;

use lru::LruCache;

use crate::types::{PageImage, PageKey};

pub struct PageCache {
    entries: LruCache<PageKey, Arc<PageImage>>,
    bytes: usize,
    budget: usize,
}

impl PageCache {
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            entries: LruCache::unbounded(),
            bytes: 0,
            budget: budget_bytes,
        }
    }

    pub fn get(&mut self, key: &PageKey) -> Option<Arc<PageImage>> {
        self.entries.get(key).cloned()
    }

    pub fn contains(&self, key: &PageKey) -> bool {
        self.entries.contains(key)
    }

    pub fn insert(&mut self, img: Arc<PageImage>) {
        let size = img.byte_size();
        if let Some(old) = self.entries.put(img.key, img) {
            self.bytes -= old.byte_size();
        }
        self.bytes += size;
        // Always keep at least the newest entry, even if it alone exceeds the budget.
        while self.bytes > self.budget && self.entries.len() > 1 {
            if let Some((_, evicted)) = self.entries.pop_lru() {
                self.bytes -= evicted.byte_size();
            }
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ResolutionTier;

    fn img(page: u32, bytes: usize) -> Arc<PageImage> {
        Arc::new(PageImage {
            doc: 1,
            key: PageKey {
                page,
                tier: ResolutionTier(0),
            },
            width: 1,
            height: 1,
            mips: vec![vec![0; bytes]],
        })
    }

    #[test]
    fn evicts_least_recently_used_over_budget() {
        let mut c = PageCache::new(300);
        c.insert(img(1, 100));
        c.insert(img(2, 100));
        c.insert(img(3, 100));
        let k1 = PageKey {
            page: 1,
            tier: ResolutionTier(0),
        };
        assert!(c.get(&k1).is_some()); // touch 1 → 2 is now LRU
        c.insert(img(4, 100));
        assert!(c.contains(&k1));
        assert!(!c.contains(&PageKey {
            page: 2,
            tier: ResolutionTier(0)
        }));
        assert_eq!(c.bytes(), 300);
    }

    #[test]
    fn replacing_an_entry_updates_byte_count() {
        let mut c = PageCache::new(1000);
        c.insert(img(1, 100));
        c.insert(img(1, 250));
        assert_eq!((c.len(), c.bytes()), (1, 250));
    }
}
