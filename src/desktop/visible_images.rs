//! An image cache for long scrolling lists. gpui's own image cache keeps every image it has
//! drawn, in memory and in the GPU atlas, until the app quits. This one drops the images a
//! list stopped drawing, and all of them when the list goes away.

use std::{collections::HashMap, sync::Arc};

use futures::{FutureExt as _, future::Shared};
use gpui::{
    App, AppContext as _, Asset as _, AssetLogger, Entity, ImageAssetLoader, ImageCache,
    ImageCacheError, RenderImage, Resource, Task, Window,
};

type Loaded = Result<Arc<RenderImage>, ImageCacheError>;

enum Item {
    Loading(Shared<Task<Loaded>>),
    Ready(Loaded),
}

impl Item {
    fn get(&mut self) -> Option<Loaded> {
        match self {
            Item::Loading(task) => {
                let result = task.clone().now_or_never()?;
                *self = Item::Ready(result.clone());
                Some(result)
            }
            Item::Ready(result) => Some(result.clone()),
        }
    }

    fn release(mut self, window: Option<&mut Window>, cx: &mut App) {
        if let Some(Ok(image)) = self.get() {
            cx.drop_image(image, window);
        }
    }
}

/// Keeps the images drawn in the current and the previous render of its owner.
pub(super) struct VisibleImages {
    /// Each image with the render that last drew it.
    items: HashMap<Resource, (Item, u64)>,
    render: u64,
    swept: u64,
}

impl VisibleImages {
    pub fn new(cx: &mut App) -> Entity<Self> {
        let cache = cx.new(|_| Self {
            items: HashMap::new(),
            render: 0,
            swept: 0,
        });
        cx.observe_release(&cache, |cache, cx| {
            for (_, (item, _)) in cache.items.drain() {
                item.release(None, cx);
            }
        })
        .detach();
        cache
    }

    /// Starts a render of the list. Images it does not draw again are dropped on the next.
    pub fn next_render(&mut self) {
        self.render += 1;
    }

    /// Drops what neither this render nor the one before drew. Images on screen are drawn
    /// in every render, so only those scrolled out of range or filtered away go.
    fn sweep(&mut self, window: &mut Window, cx: &mut App) {
        if self.swept == self.render {
            return;
        }
        self.swept = self.render;
        let render = self.render;
        let stale: Vec<Resource> = self
            .items
            .iter()
            .filter(|(_, (_, drawn))| drawn + 1 < render)
            .map(|(resource, _)| resource.clone())
            .collect();
        for resource in stale {
            if let Some((item, _)) = self.items.remove(&resource) {
                item.release(Some(window), cx);
            }
        }
    }
}

impl ImageCache for VisibleImages {
    fn load(&mut self, resource: &Resource, window: &mut Window, cx: &mut App) -> Option<Loaded> {
        self.sweep(window, cx);
        let render = self.render;
        if let Some((item, drawn)) = self.items.get_mut(resource) {
            *drawn = render;
            return item.get();
        }
        let load = AssetLogger::<ImageAssetLoader>::load(resource.clone(), cx);
        let task = cx.background_executor().spawn(load).shared();
        self.items
            .insert(resource.clone(), (Item::Loading(task.clone()), render));
        // Redraw the list once the image arrives.
        let view = window.current_view();
        window
            .spawn(cx, async move |cx| {
                _ = task.await;
                cx.on_next_frame(move |_, cx| cx.notify(view));
            })
            .detach();
        None
    }
}
