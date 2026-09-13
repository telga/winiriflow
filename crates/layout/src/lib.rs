use protocol::Screen;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> i32 {
        self.x.saturating_add(self.w as i32)
    }

    pub fn bottom(self) -> i32 {
        self.y.saturating_add(self.h as i32)
    }

    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    pub fn clamp_point(self, x: i32, y: i32) -> (i32, i32) {
        let nx = x.clamp(self.x, self.right().saturating_sub(1));
        let ny = y.clamp(self.y, self.bottom().saturating_sub(1));
        (nx, ny)
    }

    pub fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let r = self.right().max(other.right());
        let b = self.bottom().max(other.bottom());
        Self {
            x,
            y,
            w: (r - x).max(0) as u32,
            h: (b - y).max(0) as u32,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NamedRect {
    pub id: String,
    pub name: String,
    pub rect: Rect,
    pub kind: ScreenKind,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ScreenKind {
    Host,
    Client,
}

#[derive(Debug, Clone, Default)]
pub struct Topology {
    pub host: Vec<NamedRect>,
    pub client: Vec<NamedRect>,
}

impl Topology {
    pub fn all(&self) -> impl Iterator<Item = &NamedRect> {
        self.host.iter().chain(self.client.iter())
    }

    pub fn host_bounds(&self) -> Option<Rect> {
        bounds(&self.host)
    }

    pub fn client_bounds(&self) -> Option<Rect> {
        bounds(&self.client)
    }

    pub fn world_bounds(&self) -> Option<Rect> {
        self.all()
            .map(|s| s.rect)
            .reduce(|a, b| a.union(b))
    }

    pub fn client_by_id(&self, id: &str) -> Option<&NamedRect> {
        self.client.iter().find(|s| s.id == id)
    }

    pub fn place_client_outputs(&mut self, origin_x: i32, origin_y: i32, screens: &[Screen]) {
        self.client = screens
            .iter()
            .map(|s| NamedRect {
                id: s.id.clone(),
                name: s.id.clone(),
                rect: Rect::new(origin_x + s.x, origin_y + s.y, s.w, s.h),
                kind: ScreenKind::Client,
            })
            .collect();
        if self.client.is_empty() {
            self.client.push(NamedRect {
                id: "niri".into(),
                name: "niri".into(),
                rect: Rect::new(origin_x, origin_y, 1920, 1080),
                kind: ScreenKind::Client,
            });
        }
    }

    pub fn set_client_origin(&mut self, origin_x: i32, origin_y: i32) {
        if let Some(bounds) = self.client_bounds() {
            let dx = origin_x - bounds.x;
            let dy = origin_y - bounds.y;
            for screen in &mut self.client {
                screen.rect.x += dx;
                screen.rect.y += dy;
            }
        }
    }

    /// Put the client on a host edge. Default 1920,0 is treated as "unset".
    pub fn pin_client_to_host_edge(&mut self, saved_x: i32, saved_y: i32) {
        let Some(host) = self.host_bounds() else {
            return;
        };
        let unset = saved_x == 1920 && saved_y == 0;
        if unset {
            self.set_client_origin(host.right(), host.y);
        } else {
            self.set_client_origin(saved_x, saved_y);
        }
        self.snap_client_to_host(80);
        let Some(client) = self.client_bounds() else {
            return;
        };
        let touching = (client.x - host.right()).abs() <= 2
            || (client.right() - host.x).abs() <= 2
            || (client.y - host.bottom()).abs() <= 2
            || (client.bottom() - host.y).abs() <= 2;
        if !touching {
            self.set_client_origin(host.right(), host.y);
        }
    }

    pub fn snap_client_to_host(&mut self, threshold: i32) {
        let Some(host) = self.host_bounds() else {
            return;
        };
        let Some(client) = self.client_bounds() else {
            return;
        };
        let mut nx = client.x;
        let mut ny = client.y;
        if (client.x - host.right()).abs() <= threshold {
            nx = host.right();
        }
        if (client.right() - host.x).abs() <= threshold {
            nx = host.x - client.w as i32;
        }
        if (client.y - host.bottom()).abs() <= threshold {
            ny = host.bottom();
        }
        if (client.bottom() - host.y).abs() <= threshold {
            ny = host.y - client.h as i32;
        }
        self.set_client_origin(nx, ny);
    }
}

fn bounds(screens: &[NamedRect]) -> Option<Rect> {
    screens.iter().map(|s| s.rect).reduce(|a, b| a.union(b))
}

#[derive(Debug, Clone)]
pub struct EnterClient {
    pub screen_id: String,
    pub x: f32,
    pub y: f32,
}

const EDGE_SLOP: i32 = 96;
/// Keep the returned host cursor off the enter strip so we do not bounce.
const RETURN_INSET: i32 = 80;
/// Land a few pixels inside the client so the first twitch does not leave.
const ENTER_INSET: f32 = 24.0;

/// If the host cursor sits on an edge facing a client screen, enter that screen.
pub fn try_enter_client(topo: &Topology, x: i32, y: i32) -> Option<EnterClient> {
    let Some(host) = topo.host_bounds() else {
        return None;
    };
    if !on_host_border(host, x, y) {
        return None;
    }

    for client in &topo.client {
        let r = client.rect;
        let y_on = y + EDGE_SLOP >= r.y && y < r.bottom() + EDGE_SLOP;
        let x_on = x + EDGE_SLOP >= r.x && x < r.right() + EDGE_SLOP;

        if x >= host.right() - 3 && is_east(host, r) && y_on {
            return Some(EnterClient {
                screen_id: client.id.clone(),
                x: ENTER_INSET,
                y: ((y - r.y).max(0) as u32).min(r.h.saturating_sub(1)) as f32,
            });
        }
        if x <= host.x + 2 && is_west(host, r) && y_on {
            return Some(EnterClient {
                screen_id: client.id.clone(),
                x: (r.w.saturating_sub(1) as f32 - ENTER_INSET).max(0.0),
                y: ((y - r.y).max(0) as u32).min(r.h.saturating_sub(1)) as f32,
            });
        }
        if y >= host.bottom() - 3 && is_south(host, r) && x_on {
            return Some(EnterClient {
                screen_id: client.id.clone(),
                x: ((x - r.x).max(0) as u32).min(r.w.saturating_sub(1)) as f32,
                y: ENTER_INSET,
            });
        }
        if y <= host.y + 2 && is_north(host, r) && x_on {
            return Some(EnterClient {
                screen_id: client.id.clone(),
                x: ((x - r.x).max(0) as u32).min(r.w.saturating_sub(1)) as f32,
                y: (r.h.saturating_sub(1) as f32 - ENTER_INSET).max(0.0),
            });
        }
    }
    None
}

fn is_east(host: Rect, client: Rect) -> bool {
    client.x + client.w as i32 / 2 >= host.right() - EDGE_SLOP
        || (client.x - host.right()).abs() <= EDGE_SLOP
}

fn is_west(host: Rect, client: Rect) -> bool {
    client.x + client.w as i32 / 2 <= host.x + EDGE_SLOP
        || (client.right() - host.x).abs() <= EDGE_SLOP
}

fn is_south(host: Rect, client: Rect) -> bool {
    client.y + client.h as i32 / 2 >= host.bottom() - EDGE_SLOP
        || (client.y - host.bottom()).abs() <= EDGE_SLOP
}

fn is_north(host: Rect, client: Rect) -> bool {
    client.y + client.h as i32 / 2 <= host.y + EDGE_SLOP
        || (client.bottom() - host.y).abs() <= EDGE_SLOP
}

fn on_host_border(host: Rect, x: i32, y: i32) -> bool {
    if !near_rect(host, x, y, 12) {
        return false;
    }
    x <= host.x + 2
        || x >= host.right() - 3
        || y <= host.y + 2
        || y >= host.bottom() - 3
}

fn near_rect(r: Rect, x: i32, y: i32, pad: i32) -> bool {
    x >= r.x - pad && x < r.right() + pad && y >= r.y - pad && y < r.bottom() + pad
}

#[derive(Debug, Clone)]
pub struct ReturnHost {
    pub x: i32,
    pub y: i32,
}

/// While the virtual cursor lives on a client screen, detect a move back onto the host.
pub fn try_leave_client(topo: &Topology, screen_id: &str, vx: f32, vy: f32) -> Option<ReturnHost> {
    let client = topo
        .client_by_id(screen_id)
        .or_else(|| topo.client.first())?;
    let r = client.rect;
    let abs_x = r.x as f32 + vx;
    let abs_y = r.y as f32 + vy;
    let host = topo.host_bounds()?;

    if r.contains(abs_x as i32, abs_y as i32) {
        return None;
    }

    if abs_x < r.x as f32 && is_east(host, r) {
        let y = (abs_y as i32).clamp(host.y, host.bottom().saturating_sub(1));
        return Some(ReturnHost {
            x: host.right().saturating_sub(1 + RETURN_INSET),
            y,
        });
    }
    if abs_x >= r.right() as f32 && is_west(host, r) {
        let y = (abs_y as i32).clamp(host.y, host.bottom().saturating_sub(1));
        return Some(ReturnHost {
            x: host.x + RETURN_INSET,
            y,
        });
    }
    if abs_y < r.y as f32 && is_south(host, r) {
        let x = (abs_x as i32).clamp(host.x, host.right().saturating_sub(1));
        return Some(ReturnHost {
            x,
            y: host.bottom().saturating_sub(1 + RETURN_INSET),
        });
    }
    if abs_y >= r.bottom() as f32 && is_north(host, r) {
        let x = (abs_x as i32).clamp(host.x, host.right().saturating_sub(1));
        return Some(ReturnHost {
            x,
            y: host.y + RETURN_INSET,
        });
    }

    // Still inside the client bounding box but off this output — clamp, no leave.
    if topo
        .client_bounds()
        .is_some_and(|b| b.contains(abs_x as i32, abs_y as i32))
    {
        return None;
    }
    None
}

#[derive(Debug, Clone, Copy)]
pub struct ViewTransform {
    pub scale: f32,
    pub ox: f32,
    pub oy: f32,
}

impl ViewTransform {
    pub fn fit(world: Rect, canvas_w: f32, canvas_h: f32, padding: f32) -> Self {
        let avail_w = (canvas_w - padding * 2.0).max(1.0);
        let avail_h = (canvas_h - padding * 2.0).max(1.0);
        let scale = (avail_w / world.w.max(1) as f32).min(avail_h / world.h.max(1) as f32);
        let used_w = world.w as f32 * scale;
        let used_h = world.h as f32 * scale;
        Self {
            scale,
            ox: padding + (avail_w - used_w) * 0.5 - world.x as f32 * scale,
            oy: padding + (avail_h - used_h) * 0.5 - world.y as f32 * scale,
        }
    }

    pub fn to_canvas(self, x: i32, y: i32) -> (f32, f32) {
        (
            self.ox + x as f32 * self.scale,
            self.oy + y as f32 * self.scale,
        )
    }

    pub fn to_world(self, cx: f32, cy: f32) -> (i32, i32) {
        (
            ((cx - self.ox) / self.scale).round() as i32,
            ((cy - self.oy) / self.scale).round() as i32,
        )
    }

    pub fn size(self, w: u32, h: u32) -> (f32, f32) {
        (w as f32 * self.scale, h as f32 * self.scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Topology {
        Topology {
            host: vec![NamedRect {
                id: "win".into(),
                name: "Windows".into(),
                rect: Rect::new(0, 0, 1920, 1080),
                kind: ScreenKind::Host,
            }],
            client: vec![NamedRect {
                id: "DP-1".into(),
                name: "niri".into(),
                rect: Rect::new(1920, 0, 1920, 1080),
                kind: ScreenKind::Client,
            }],
        }
    }

    #[test]
    fn enter_from_right_edge() {
        let topo = sample();
        let hit = try_enter_client(&topo, 1919, 200).unwrap();
        assert_eq!(hit.screen_id, "DP-1");
        assert_eq!(hit.x, 24.0);
        assert_eq!(hit.y, 200.0);
    }

    #[test]
    fn leave_back_to_host() {
        let topo = sample();
        let ret = try_leave_client(&topo, "DP-1", -2.0, 300.0).unwrap();
        assert_eq!(ret.x, 1919 - 80);
        assert_eq!(ret.y, 300);
    }

    #[test]
    fn enter_wide_host_with_default_client_origin() {
        let topo = Topology {
            host: vec![NamedRect {
                id: "win".into(),
                name: "Windows".into(),
                rect: Rect::new(0, 0, 2560, 1440),
                kind: ScreenKind::Host,
            }],
            client: vec![NamedRect {
                id: "DP-1".into(),
                name: "niri".into(),
                rect: Rect::new(1920, 0, 1920, 1080),
                kind: ScreenKind::Client,
            }],
        };
        let hit = try_enter_client(&topo, 2558, 400).unwrap();
        assert_eq!(hit.screen_id, "DP-1");
        assert_eq!(hit.x, 24.0);
    }
}
