//! Lädt Poster im Hintergrund und hält sie als Texturen im Speicher.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

use eframe::egui::{self, Color32, ColorImage, Context, Rect, Rounding, Shape, TextureHandle, TextureOptions};

use crate::core::net::Net;
use crate::theme::SURFACE_VARIANT;

enum Entry {
    Loading,
    Ready(TextureHandle),
    Failed,
}

struct Item {
    entry: Entry,
    last_used: u64,
}

const MAX_READY: usize = 200;
const KEEP_READY: usize = 150;

pub struct Posters {
    net: Net,
    items: HashMap<String, Item>,
    rx: Receiver<(String, Result<ColorImage, String>)>,
    tx: Sender<(String, Result<ColorImage, String>)>,
    tick: u64,
}

impl Posters {
    pub fn new(net: Net) -> Posters {
        let (tx, rx) = channel();
        Posters {
            net,
            items: HashMap::new(),
            rx,
            tx,
            tick: 0,
        }
    }

    /// Holt fertige Downloads ab und legt sie als Textur an. Einmal pro Frame aufrufen.
    pub fn poll(&mut self, ctx: &Context) {
        while let Ok((url, result)) = self.rx.try_recv() {
            match result {
                Ok(image) => {
                    let texture = ctx.load_texture(
                        format!("poster:{url}"),
                        image,
                        TextureOptions::LINEAR,
                    );
                    if let Some(item) = self.items.get_mut(&url) {
                        if matches!(item.entry, Entry::Loading) {
                            item.entry = Entry::Ready(texture);
                        }
                    }
                }
                Err(_) => {
                    if let Some(item) = self.items.get_mut(&url) {
                        if matches!(item.entry, Entry::Loading) {
                            item.entry = Entry::Failed;
                        }
                    }
                }
            }
        }
        self.prune();
    }

    fn prune(&mut self) {
        let ready: usize = self
            .items
            .values()
            .filter(|i| matches!(i.entry, Entry::Ready(_)))
            .count();
        if ready <= MAX_READY {
            return;
        }
        let mut used: Vec<(String, u64)> = self
            .items
            .iter()
            .filter(|(_, i)| matches!(i.entry, Entry::Ready(_)))
            .map(|(k, i)| (k.clone(), i.last_used))
            .collect();
        used.sort_by_key(|(_, t)| *t);
        let remove = ready.saturating_sub(KEEP_READY);
        for (key, _) in used.into_iter().take(remove) {
            self.items.remove(&key);
        }
    }

    fn request(&mut self, url: &str, ctx: &Context) {
        if self.items.contains_key(url) {
            return;
        }
        self.items.insert(
            url.to_string(),
            Item {
                entry: Entry::Loading,
                last_used: 0,
            },
        );
        let net = self.net.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let url_owned = url.to_string();
        thread::spawn(move || {
            let result = fetch_image(&net, &url_owned);
            let _ = tx.send((url_owned, result));
            ctx.request_repaint();
        });
    }

    /// Zeichnet ein Poster in `rect` (ausgefüllt, nie verzerrt).
    pub fn paint(&mut self, ui: &egui::Ui, url: Option<&str>, rect: Rect, rounding: f32) {
        let painter = ui.painter();
        painter.rect_filled(rect, Rounding::same(rounding), SURFACE_VARIANT);
        let Some(url) = url.map(str::trim).filter(|u| !u.is_empty()) else {
            return;
        };
        let ctx = ui.ctx().clone();
        self.request(url, &ctx);
        self.tick += 1;
        let tick = self.tick;
        let Some(item) = self.items.get_mut(url) else {
            return;
        };
        item.last_used = tick;
        let Entry::Ready(texture) = &item.entry else {
            return;
        };
        let size = texture.size_vec2();
        if size.x <= 0.0 || size.y <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        let scale = (rect.width() / size.x).max(rect.height() / size.y);
        let uvw = (rect.width() / (size.x * scale)).clamp(0.0, 1.0);
        let uvh = (rect.height() / (size.y * scale)).clamp(0.0, 1.0);
        let uv = Rect::from_min_max(
            egui::pos2((1.0 - uvw) / 2.0, (1.0 - uvh) / 2.0),
            egui::pos2((1.0 + uvw) / 2.0, (1.0 + uvh) / 2.0),
        );
        painter.add(Shape::image(texture.id(), rect, uv, Color32::WHITE));
    }
}

fn fetch_image(net: &Net, url: &str) -> Result<ColorImage, String> {
    let bytes = net.bytes(url, None).map_err(|e| e.user_message())?;
    if bytes.len() > 25 * 1024 * 1024 {
        return Err("Bild zu groß".into());
    }
    let image = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
    // Große Poster etwas verkleinern, damit die Textur klein bleibt.
    let image = if image.width() > 600 || image.height() > 900 {
        image.thumbnail(600, 900)
    } else {
        image
    };
    let rgba = image.to_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    Ok(ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw()))
}
