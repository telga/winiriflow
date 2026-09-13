use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke, Text};
use iced::{Color, Point, Rectangle, Renderer, Size};
use layout::{NamedRect, ScreenKind, Topology, ViewTransform};
use theme::{SLATE_100, SLATE_400, SLATE_700, SLATE_800, SLATE_900, SKY_400};

#[derive(Debug, Clone, Default)]
pub struct DragState {
    pub dragging: bool,
    pub last: Option<Point>,
}

#[derive(Debug, Clone)]
pub struct LayoutCanvas {
    pub topology: Topology,
    pub selected: Option<String>,
    pub controlling_client: bool,
}

#[derive(Debug, Clone)]
pub enum CanvasMessage {
    Drag { dx: i32, dy: i32 },
    DragEnd,
    Select(Option<String>),
}

impl canvas::Program<crate::app::Message> for LayoutCanvas {
    type State = DragState;

    fn update(
        &self,
        state: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<crate::app::Message>) {
        let Some(world) = self.topology.world_bounds() else {
            return (canvas::event::Status::Ignored, None);
        };
        let xf = ViewTransform::fit(world, bounds.width, bounds.height, 28.0);

        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_in(bounds) {
                    let (wx, wy) = xf.to_world(pos.x, pos.y);
                    let hit = self
                        .topology
                        .client
                        .iter()
                        .find(|s| s.rect.contains(wx, wy))
                        .map(|s| s.id.clone());
                    state.dragging = hit.is_some();
                    state.last = Some(pos);
                    return (
                        canvas::event::Status::Captured,
                        Some(crate::app::Message::Canvas(CanvasMessage::Select(hit))),
                    );
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if state.dragging {
                    if let (Some(pos), Some(last)) = (cursor.position_in(bounds), state.last) {
                        let (wx, wy) = xf.to_world(pos.x, pos.y);
                        let (lx, ly) = xf.to_world(last.x, last.y);
                        state.last = Some(pos);
                        return (
                            canvas::event::Status::Captured,
                            Some(crate::app::Message::Canvas(CanvasMessage::Drag {
                                dx: wx - lx,
                                dy: wy - ly,
                            })),
                        );
                    }
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if state.dragging {
                    state.dragging = false;
                    state.last = None;
                    return (
                        canvas::event::Status::Captured,
                        Some(crate::app::Message::Canvas(CanvasMessage::DragEnd)),
                    );
                }
            }
            _ => {}
        }
        (canvas::event::Status::Ignored, None)
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &iced::Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), SLATE_900);

        if let Some(world) = self.topology.world_bounds() {
            let xf = ViewTransform::fit(world, bounds.width, bounds.height, 28.0);
            for screen in self.topology.all() {
                draw_screen(
                    &mut frame,
                    screen,
                    xf,
                    self.selected.as_deref() == Some(screen.id.as_str()),
                    self.controlling_client && screen.kind == ScreenKind::Client,
                );
            }
        } else {
            frame.fill_text(Text {
                content: "No displays reported yet".into(),
                position: Point::new(bounds.width * 0.5, bounds.height * 0.5),
                color: SLATE_400,
                size: iced::Pixels(15.0),
                horizontal_alignment: iced::alignment::Horizontal::Center,
                vertical_alignment: iced::alignment::Vertical::Center,
                ..Text::default()
            });
        }

        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.dragging {
            mouse::Interaction::Grabbing
        } else {
            mouse::Interaction::Pointer
        }
    }
}

fn draw_screen(
    frame: &mut Frame,
    screen: &NamedRect,
    xf: ViewTransform,
    selected: bool,
    active: bool,
) {
    let (x, y) = xf.to_canvas(screen.rect.x, screen.rect.y);
    let (w, h) = xf.size(screen.rect.w, screen.rect.h);
    let rect = Path::rounded_rectangle(
        Point::new(x, y),
        Size::new(w.max(8.0), h.max(8.0)),
        10.0.into(),
    );
    let fill = match screen.kind {
        ScreenKind::Host => SLATE_800,
        ScreenKind::Client => Color::from_rgb(0.145, 0.227, 0.322),
    };
    frame.fill(&rect, fill);
    let border = if selected || active { SKY_400 } else { SLATE_700 };
    frame.stroke(
        &rect,
        Stroke::default()
            .with_color(border)
            .with_width(if selected { 2.4 } else { 1.2 }),
    );

    let title = match screen.kind {
        ScreenKind::Host => format!("{} · Windows", screen.name),
        ScreenKind::Client => format!("{} · Linux / Niri", screen.name),
    };
    frame.fill_text(Text {
        content: title,
        position: Point::new(x + 12.0, y + 14.0),
        color: SLATE_100,
        size: iced::Pixels(13.0),
        ..Text::default()
    });
    frame.fill_text(Text {
        content: format!("{}×{}", screen.rect.w, screen.rect.h),
        position: Point::new(x + 12.0, y + 32.0),
        color: SLATE_400,
        size: iced::Pixels(12.0),
        ..Text::default()
    });
}
