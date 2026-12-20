//! Transform OS display coordinates into a normalized, fitted workspace.
use super::{CANVAS_H, CANVAS_PAD};
use rikka_core::topology::{self, CanvasTransform, Rect, Side};
use rikka_session::{Device, DisplayInfo, Edge};

fn side_to_edge(side: Side) -> Edge {
    match side {
        Side::Left => Edge::Left,
        Side::Right => Edge::Right,
        Side::Top => Edge::Top,
        Side::Bottom => Edge::Bottom,
    }
}

fn default_displays(label: &str) -> Vec<DisplayInfo> {
    vec![DisplayInfo {
        probe: Default::default(),
        id: "primary".into(),
        name: label.to_owned(),
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
        scale: 1.0,
        primary: true,
        hidden: false,
    }]
}

pub(super) fn visible_displays(list: &[DisplayInfo], fallback_label: &str) -> Vec<DisplayInfo> {
    let visible: Vec<DisplayInfo> = list.iter().filter(|d| !d.hidden).cloned().collect();
    if list.is_empty() {
        default_displays(fallback_label)
    } else {
        visible
    }
}

pub(super) fn group_bounds(displays: &[DisplayInfo]) -> Rect {
    let mut rects = displays
        .iter()
        .map(|d| Rect::new(d.x, d.y, d.width, d.height));
    let first = rects.next().unwrap_or(Rect::new(0, 0, 1920, 1080));
    rects.fold(first, Rect::union)
}

pub(super) fn derive_edge(local: Rect, placed: Rect, fallback: Edge) -> Edge {
    if let Some(seam) = topology::shared_seam(local, placed, 6) {
        return side_to_edge(seam.side);
    }
    let dx = (placed.x + placed.width / 2) - (local.x + local.width / 2);
    let dy = (placed.y + placed.height / 2) - (local.y + local.height / 2);
    if dx == 0 && dy == 0 {
        fallback
    } else if dx.abs() >= dy.abs() {
        if dx < 0 { Edge::Left } else { Edge::Right }
    } else if dy < 0 {
        Edge::Top
    } else {
        Edge::Bottom
    }
}

pub(super) struct PlacedPeer<'a> {
    pub(super) device: &'a Device,
    pub(super) origin: (i32, i32),
    pub(super) displays: Vec<DisplayInfo>,
    pub(super) bounds: Rect,
}

pub(super) fn compute_layout<'a>(
    local_displays: &[DisplayInfo],
    peers: &[&'a Device],
    positions: &std::collections::BTreeMap<String, (i32, i32)>,
    width: f32,
) -> (Rect, Vec<Rect>, Vec<PlacedPeer<'a>>, CanvasTransform) {
    let local_raw = group_bounds(local_displays);
    let local_rects: Vec<Rect> = local_displays
        .iter()
        .map(|d| Rect::new(d.x - local_raw.x, d.y - local_raw.y, d.width, d.height))
        .collect();
    let local_bounds = Rect::new(0, 0, local_raw.width, local_raw.height);

    let mut placed = Vec::with_capacity(peers.len());

    for &dev in peers {
        let displays = visible_displays(&dev.displays, &dev.name);
        if displays.is_empty() {
            continue;
        }
        let raw = group_bounds(&displays);
        let (ox, oy) = positions[&dev.id];
        let bounds = raw.translated(ox, oy);
        placed.push(PlacedPeer {
            device: dev,
            origin: (ox, oy),
            displays,
            bounds,
        });
    }

    let mut all_rects = local_rects.clone();
    for p in &placed {
        all_rects.push(p.bounds);
    }
    let tf = CanvasTransform::fit(&all_rects, width, CANVAS_H, CANVAS_PAD);
    (local_bounds, local_rects, placed, tf)
}
