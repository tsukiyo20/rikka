//! Transform OS display coordinates into a normalized, fitted workspace.
use super::{
    CANVAS_PAD,
    sizes::{self, Pair},
};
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
    pub(super) displays: Vec<DisplayInfo>,
    pub(super) tiles: Vec<Rect>,
    pub(super) bounds: Pair,
}

fn panels(list: &[DisplayInfo]) -> (Rect, Vec<Rect>) {
    let raw: Vec<_> = list
        .iter()
        .map(|d| Rect::new(d.x, d.y, d.width, d.height))
        .collect();
    let mut tiles = sizes::layout(&raw, &list.iter().map(sizes::size).collect::<Vec<_>>());
    let bounds = tiles
        .iter()
        .copied()
        .reduce(Rect::union)
        .unwrap_or(Rect::new(0, 0, 523, 294));
    for tile in &mut tiles {
        tile.x -= bounds.x;
        tile.y -= bounds.y;
    }
    (bounds.translated(0, 0), tiles)
}

pub(super) fn compute_layout<'a>(
    local_displays: &[DisplayInfo],
    peers: &[&'a Device],
    positions: &std::collections::BTreeMap<String, (i32, i32)>,
    width: f32,
    height: f32,
) -> (Pair, Vec<Rect>, Vec<PlacedPeer<'a>>, CanvasTransform) {
    let (visual, local_rects) = panels(local_displays);
    let local = Pair {
        logical: group_bounds(local_displays).translated(0, 0),
        visual,
    };
    let mut placed = Vec::new();
    let mut raw = Vec::new();
    let mut dims = Vec::new();
    if !local_rects.is_empty() {
        raw.push(local.logical);
        dims.push((visual.width, visual.height));
    }
    let skip = raw.len();
    for &device in peers {
        let displays = visible_displays(&device.displays, &device.name);
        if displays.is_empty() {
            continue;
        }
        let (x, y) = positions[&device.id];
        let logical = group_bounds(&displays).translated(x, y);
        let (visual, tiles) = panels(&displays);
        raw.push(logical);
        dims.push((visual.width, visual.height));
        placed.push(PlacedPeer {
            device,
            displays,
            tiles,
            bounds: Pair { logical, visual },
        });
    }
    let all = sizes::layout(&raw, &dims);
    for (p, r) in placed.iter_mut().zip(&all[skip..]) {
        p.bounds.visual = *r;
    }
    let tf = CanvasTransform::fit(&all, width, height, CANVAS_PAD);
    (local, local_rects, placed, tf)
}

/// A drawn seam needs a corresponding pointer route between the same panels.
pub(super) fn paired_tiles(displays: &[DisplayInfo], tiles: &[Rect], bounds: Pair) -> Vec<Pair> {
    let raw = group_bounds(displays);
    displays
        .iter()
        .zip(tiles)
        .map(|(d, r)| Pair {
            logical: d.rect().translated(
                bounds.logical.x + d.x - raw.x,
                bounds.logical.y + d.y - raw.y,
            ),
            visual: r.translated(bounds.visual.x + r.x, bounds.visual.y + r.y),
        })
        .collect()
}
