use image::DynamicImage;
use ratatui_image::picker::Picker;
use ratatui_image::protocol::StatefulProtocol;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

struct CachedImage {
    protocol: StatefulProtocol,
    width: u32,
    height: u32,
}

pub struct ImageCache {
    protocols: HashMap<String, CachedImage>,
    lru_order: VecDeque<String>,
    pending_fetches: HashSet<String>,
    max_capacity: usize,
    picker: Arc<Picker>,
}

/// Compute terminal cell dimensions for an image, accounting for font cell aspect ratio.
/// Returns `(render_cols, render_rows)`.
pub fn fit_image_to_cells(
    img_w: u32,
    img_h: u32,
    max_cols: u16,
    max_rows: u16,
    font_w: u16,
    font_h: u16,
) -> (u16, u16) {
    let font_w = font_w.max(1) as f32;
    let font_h = font_h.max(1) as f32;
    let max_cols = max_cols.max(1);
    let max_rows = max_rows.max(1);

    let max_px_w = max_cols as f32 * font_w;
    let max_px_h = max_rows as f32 * font_h;

    let img_w = img_w.max(1) as f32;
    let img_h = img_h.max(1) as f32;

    let scale = (max_px_w / img_w).min(max_px_h / img_h).min(1.0);
    let scaled_px_w = img_w * scale;
    let scaled_px_h = img_h * scale;

    let render_cols = (scaled_px_w / font_w).ceil().max(1.0) as u16;
    let render_rows = (scaled_px_h / font_h).ceil().max(1.0) as u16;

    (
        render_cols.min(max_cols),
        render_rows.min(max_rows),
    )
}

impl ImageCache {
    pub fn new(picker: Arc<Picker>) -> Self {
        Self {
            protocols: HashMap::new(),
            lru_order: VecDeque::new(),
            pending_fetches: HashSet::new(),
            max_capacity: 128,
            picker,
        }
    }

    pub fn set_picker(&mut self, picker: Arc<Picker>) {
        self.picker = picker;
    }

    pub fn font_size(&self) -> (u16, u16) {
        let fs = self.picker.font_size();
        (fs.width.max(1), fs.height.max(1))
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut StatefulProtocol> {
        if self.protocols.contains_key(key) {
            if let Some(pos) = self.lru_order.iter().position(|k| k == key) {
                let item = self.lru_order.remove(pos).unwrap();
                self.lru_order.push_back(item);
            }
            self.protocols.get_mut(key).map(|c| &mut c.protocol)
        } else {
            None
        }
    }

    pub fn dimensions(&self, key: &str) -> Option<(u32, u32)> {
        self.protocols.get(key).map(|c| (c.width, c.height))
    }

    pub fn contains(&self, key: &str) -> bool {
        self.protocols.contains_key(key)
    }

    pub fn is_pending(&self, key: &str) -> bool {
        self.pending_fetches.contains(key)
    }

    pub fn mark_pending(&mut self, key: String) -> bool {
        self.pending_fetches.insert(key)
    }

    pub fn insert(&mut self, key: String, dyn_img: DynamicImage) {
        self.pending_fetches.remove(&key);
        if let Some(pos) = self.lru_order.iter().position(|k| k == &key) {
            self.lru_order.remove(pos);
        }

        let width = dyn_img.width().max(1);
        let height = dyn_img.height().max(1);
        let protocol = self.picker.new_resize_protocol(dyn_img);

        while self.protocols.len() >= self.max_capacity && !self.protocols.contains_key(&key) {
            if let Some(oldest) = self.lru_order.pop_front() {
                self.protocols.remove(&oldest);
            } else {
                break;
            }
        }

        self.lru_order.push_back(key.clone());
        self.protocols.insert(
            key,
            CachedImage {
                protocol,
                width,
                height,
            },
        );
    }

    pub fn remove(&mut self, key: &str) {
        self.pending_fetches.remove(key);
        self.protocols.remove(key);
        if let Some(pos) = self.lru_order.iter().position(|k| k == key) {
            self.lru_order.remove(pos);
        }
    }

    pub fn remove_matching(&mut self, needle: &str) {
        self.pending_fetches.retain(|k| !k.contains(needle));
        self.protocols.retain(|k, _| !k.contains(needle));
        self.lru_order.retain(|k| !k.contains(needle));
    }

    pub fn clear_pending(&mut self, key: &str) {
        self.pending_fetches.remove(key);
    }

    pub fn clear_pending_for_account(&mut self, account_id: &str) {
        if account_id.is_empty() {
            return;
        }
        let needle = format!(":{}:", account_id);
        self.pending_fetches.retain(|k| {
            let mut parts = k.split(':');
            let _prefix = parts.next();
            parts.next() != Some(account_id) && !k.contains(&needle)
        });
    }
}
