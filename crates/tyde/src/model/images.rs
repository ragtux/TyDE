//! Engine bitmaps as gpui images.
//!
//! The engine renders to [`Bitmap`]s: BGRA, straight alpha, tightly packed, which is
//! exactly what a gpui [`RenderImage`] holds, so turning one into the other is a copy of
//! the pixels. A `RenderImage` becomes a texture in the window's sprite atlas the first
//! time it is painted and stays there until it is dropped with `drop_image`, so a view
//! that paints bitmaps keeps them in an [`Images`]: one image per bitmap id, made on first
//! use, and dropped from the atlas once a frame no longer asks for it.
//!
//! Paint one with `img(ImageSource::Render(image))` sized explicitly to the page's size in
//! logical pixels (points × zoom): the image carries no scale of its own, and the bitmap
//! should be rendered at points × zoom × `window.scale_factor()` pixels per point.

use gpui::{App, RenderImage, Window};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tyde_engine::Bitmap;

/// A copy of the bitmap's pixels as a gpui image.
pub fn render_image(bitmap: &Bitmap) -> RenderImage {
    let buffer =
        image::RgbaImage::from_raw(bitmap.width(), bitmap.height(), bitmap.bgra().to_vec())
            .expect("a bitmap holds width * height * 4 bytes");
    RenderImage::new(vec![image::Frame::new(buffer)])
}

/// The images one view paints, by bitmap id. See the module documentation.
#[derive(Default)]
pub struct Images {
    live: HashMap<u64, Arc<RenderImage>>,
    asked: HashSet<u64>,
}

impl Images {
    /// The image of `bitmap`, made the first time it is asked for.
    pub fn get(&mut self, bitmap: &Bitmap) -> Arc<RenderImage> {
        self.asked.insert(bitmap.id());
        self.live
            .entry(bitmap.id())
            .or_insert_with(|| Arc::new(render_image(bitmap)))
            .clone()
    }

    /// Ends a frame: drops from the atlas every image not asked for since the last call.
    /// Call it at the end of the view's `render`.
    pub fn finish_frame(&mut self, window: &mut Window, cx: &mut App) {
        let asked = std::mem::take(&mut self.asked);
        let stale: Vec<u64> = self
            .live
            .keys()
            .filter(|id| !asked.contains(id))
            .copied()
            .collect();
        for id in stale {
            if let Some(image) = self.live.remove(&id) {
                cx.drop_image(image, Some(window));
            }
        }
    }
}
