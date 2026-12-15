//! Web Mercator math stays in f64; only viewport-relative pixels go to Iced.
#![allow(
    clippy::cast_possible_truncation,
    reason = "tile indices fit i32 at zoom <= 19; canvas uses f32 pixels"
)]
use crate::{App, Message};
use iced::{
    Color, Point, Rectangle, Renderer, Size, Theme, Vector, mouse,
    widget::canvas::{self, Action, Frame, Geometry, Path},
};
use otak_cot::{Feature, Kind, Pin, Vertex};
use std::f64::consts::{PI, TAU};

#[derive(Debug, Copy, Clone, Hash, Eq, PartialEq)]
pub struct Tile(pub u8, pub i32, pub i32);

#[derive(Debug, Clone, Copy)]
pub struct Viewport {
    x: f64,
    y: f64,
    pub zoom: u8,
    pub size: Size,
}

fn project(lat: f64, lon: f64) -> (f64, f64) {
    (
        (lon + 180.) / 360.,
        0.5 - lat.to_radians().tan().asinh() / TAU,
    )
}

impl Viewport {
    pub fn new(size: Size) -> Self {
        let (x, y) = project(40.73, -73.99);
        Self {
            x,
            y,
            zoom: 12,
            size,
        }
    }
    fn scale(self) -> f64 {
        f64::from(256 << self.zoom)
    }
    fn origin(self) -> (f64, f64) {
        (
            self.x * self.scale() - f64::from(self.size.width) / 2.,
            self.y * self.scale() - f64::from(self.size.height) / 2.,
        )
    }
    pub fn center(&mut self, pin: Pin) {
        (self.x, self.y) = project(pin.lat, pin.lon);
    }
    pub fn center_vertex(&mut self, v: Vertex) {
        (self.x, self.y) = project(v.lat, v.lon);
    }
    pub fn center_lat(self) -> f64 {
        (PI - TAU * self.y).sinh().atan().to_degrees()
    }
    pub fn pan(&mut self, delta: Vector) {
        self.x = (self.x - f64::from(delta.x) / self.scale()).rem_euclid(1.);
        self.y = (self.y - f64::from(delta.y) / self.scale()).clamp(0., 1.);
    }
    pub fn zoom(&mut self, step: i8, anchor: Option<Point>) {
        let offset = anchor.map_or(Vector::ZERO, |p| {
            p - Rectangle::with_size(self.size).center()
        });
        self.pan(-offset);
        self.zoom = self.zoom.saturating_add_signed(step).clamp(2, 19);
        self.pan(offset);
    }
    fn vertex(self, p: Point) -> Option<Vertex> {
        let (left, top) = self.origin();
        let y = (top + f64::from(p.y)) / self.scale();
        if !(0.0..=1.0).contains(&y) {
            return None;
        }
        Some(Vertex {
            lat: (PI - TAU * y).sinh().atan().to_degrees(),
            lon: ((left + f64::from(p.x)) / self.scale()).rem_euclid(1.) * 360. - 180.,
        })
    }
    fn positions(self, pin: Vertex) -> impl Iterator<Item = Point> {
        let (x, y) = project(pin.lat, pin.lon);
        let (left, top) = self.origin();
        let world = self.scale();
        let start = (x * world - left + 16.).rem_euclid(world) - 16.;
        std::iter::successors(Some(start), move |x| Some(x + world))
            .take_while(move |x| *x < f64::from(self.size.width) + 16.)
            .map(move |x| Point::new(x as f32, (y * world - top) as f32))
    }
    fn path_points(self, vertices: &[Vertex]) -> impl Iterator<Item = (f64, f64)> + Clone {
        let (left, top) = self.origin();
        let world = self.scale();
        // Unwrap each edge against the previous vertex, not the viewport.
        vertices.iter().scan(self.x, move |previous, vertex| {
            let (x, y) = project(vertex.lat, vertex.lon);
            let unwrapped = x + (*previous - x).round();
            *previous = unwrapped;
            Some((unwrapped * world - left, y * world - top))
        })
    }

    fn draw_path(
        self,
        frame: &mut Frame,
        vertices: &[Vertex],
        kind: Kind,
        draft: bool,
        selected: bool,
    ) {
        if vertices.is_empty() {
            return;
        }
        let points = self.path_points(vertices);
        let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY);
        for (x, y) in points.clone() {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        if min_y > f64::from(self.size.height) + 6. || max_y < -6. {
            return;
        }
        let closed = kind == Kind::Polygon && vertices.len() >= 3;
        let ink = if draft {
            iced::color!(0x98_3a_08)
        } else if kind == Kind::Polygon {
            iced::color!(0x00_63_58)
        } else {
            iced::color!(0x54_32_a8)
        };
        let world = self.scale();
        let mut shift = ((-6. - max_x) / world).ceil() * world;
        while min_x + shift <= f64::from(self.size.width) + 6. {
            let screen = points
                .clone()
                .map(|(x, y)| Point::new((x + shift) as f32, y as f32));
            if vertices.len() >= 2 {
                let path = Path::new(|builder| {
                    for (i, p) in screen.clone().enumerate() {
                        if i == 0 {
                            builder.move_to(p);
                        } else {
                            builder.line_to(p);
                        }
                    }
                    if closed {
                        builder.close();
                    }
                });
                if closed {
                    frame.fill(&path, Color { a: 0.22, ..ink });
                }
                let width = if selected { 4.5 } else { 3. };
                frame.stroke(
                    &path,
                    canvas::Stroke::default()
                        .with_color(Color::WHITE)
                        .with_width(width + 3.),
                );
                frame.stroke(
                    &path,
                    canvas::Stroke::default().with_color(ink).with_width(width),
                );
            }
            if draft || selected {
                for p in screen {
                    frame.fill(&Path::circle(p, 5.), ink);
                    frame.fill(&Path::circle(p, 2.5), Color::WHITE);
                }
            }
            shift += world;
        }
    }

    pub fn tiles(self) -> impl Iterator<Item = (Tile, Rectangle)> {
        let (left, top) = self.origin();
        let count = 1 << self.zoom;
        let xs = (left / 256.).floor() as i32
            ..((left + f64::from(self.size.width)) / 256.).ceil() as i32;
        let ys = (top / 256.).floor().max(0.) as i32
            ..(((top + f64::from(self.size.height)) / 256.).ceil() as i32).min(count);
        ys.flat_map(move |y| {
            xs.clone().map(move |x| {
                // Iced 0.13 rotates image bounds by 2π before tiny-skia
                // truncates them. Keep roundoff inside the intended pixel.
                let raster = |pixel: f64| (pixel.round() + 0.25 * pixel.signum()) as f32;
                let position = Point::new(
                    raster(f64::from(x * 256) - left),
                    raster(f64::from(y * 256) - top),
                );
                (
                    Tile(self.zoom, x.rem_euclid(count), y),
                    Rectangle::new(position, Size::new(256., 256.)),
                )
            })
        })
    }
}

pub struct Base<'a>(pub &'a App);
impl canvas::Program<Message> for Base<'_> {
    type State = ();
    fn draw(
        &self,
        (): &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        for (key, rect) in self.0.map.tiles() {
            if let Some(tile) = self.0.tiles.get(&key) {
                frame.draw_image(rect, &tile.handle);
            }
        }
        let dim = (1.0 - self.0.basemaps.opacity).clamp(0.0, 0.85);
        if dim > 0.01 {
            frame.fill_rectangle(
                Point::ORIGIN,
                bounds.size(),
                Color::from_rgba(0.0, 0.0, 0.0, dim),
            );
        }
        vec![frame.into_geometry()]
    }
}

#[derive(Default)]
pub struct Drag {
    start: Option<Point>,
    moving: bool,
}
impl canvas::Program<Message> for App {
    type State = Drag;
    fn update(
        &self,
        drag: &mut Drag,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        use mouse::{
            Button::Left,
            Event::{ButtonPressed, ButtonReleased, CursorMoved, WheelScrolled},
            ScrollDelta,
        };
        let here = cursor.position_in(bounds);
        let msg = match event {
            canvas::Event::Mouse(ButtonPressed(Left)) if here.is_some() => {
                drag.start = here;
                drag.moving = false;
                None
            }
            canvas::Event::Mouse(CursorMoved { .. }) if drag.start.is_some() => {
                here.zip(drag.start).and_then(|(end, start)| {
                    drag.moving |= end.distance(start) > 4.;
                    if drag.moving {
                        drag.start = here;
                        Some(Message::Pan(end - start))
                    } else {
                        None
                    }
                })
            }
            canvas::Event::Mouse(CursorMoved { .. }) => {
                return Some(Action::publish(Message::CursorMoved(
                    here.and_then(|p| self.map.vertex(p)),
                )));
            }
            canvas::Event::Mouse(ButtonReleased(Left)) if drag.start.take().is_some() => {
                if drag.moving {
                    None
                } else if let Some(point) = here {
                    if let Some(uid) = live_at(self, point, bounds) {
                        Some(Message::SelectLive(Some(uid)))
                    } else {
                        self.map.vertex(point).map(Message::Click)
                    }
                } else {
                    None
                }
            }
            canvas::Event::Mouse(WheelScrolled {
                delta: ScrollDelta::Lines { y, .. } | ScrollDelta::Pixels { y, .. },
            }) if here.is_some() && *y != 0. => {
                Some(Message::Zoom(if *y > 0. { 1 } else { -1 }, here))
            }
            _ => return None,
        };
        Some(msg.map_or_else(Action::capture, |m| Action::publish(m).and_capture()))
    }
    fn mouse_interaction(
        &self,
        drag: &Drag,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if drag.start.is_some() {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }
    #[expect(clippy::too_many_lines, reason = "canvas draw dispatch")]
    fn draw(
        &self,
        _: &Drag,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        if self.show_grid {
            draw_grid(self.map, &mut frame, bounds);
        }
        draw_overlays(self, &mut frame, bounds);
        for (i, feature) in self.features.iter().enumerate() {
            if let Feature::Drawing(drawing) = feature {
                self.map.draw_path(
                    &mut frame,
                    drawing.vertices(),
                    feature.kind(),
                    false,
                    i == self.selected,
                );
            }
        }
        for (i, feature) in self.features.iter().enumerate() {
            let Feature::Pin(pin) = feature else {
                continue;
            };
            for tip in self.map.positions(Vertex {
                lat: pin.lat,
                lon: pin.lon,
            }) {
                if tip.y < 0. || tip.y > bounds.height + 32. {
                    continue;
                }
                let center = tip - Vector::new(0., 20.);
                let outline = Path::new(|path| {
                    path.move_to(tip);
                    path.bezier_curve_to(
                        tip + Vector::new(-5., -9.),
                        center + Vector::new(-11., 7.),
                        center - Vector::new(11., 0.),
                    );
                    path.bezier_curve_to(
                        center + Vector::new(-11., -15.),
                        center + Vector::new(11., -15.),
                        center + Vector::new(11., 0.),
                    );
                    path.bezier_curve_to(
                        center + Vector::new(11., 7.),
                        tip + Vector::new(5., -9.),
                        tip,
                    );
                    path.close();
                });
                frame.stroke(
                    &outline,
                    canvas::Stroke::default()
                        .with_width(4.)
                        .with_color(Color::WHITE),
                );
                frame.fill(
                    &outline,
                    if i == self.selected {
                        iced::color!(0xc3_30_21)
                    } else {
                        iced::color!(0x14_4b_77)
                    },
                );
                frame.fill(&Path::circle(center, 4.), Color::WHITE);
            }
        }
        for unit in self.live.units.values() {
            if self.show_trails && unit.trail.len() >= 2 {
                draw_trail(self.map, &mut frame, &unit.trail);
            }
            let Some(point) = self
                .map
                .positions(Vertex {
                    lat: unit.lat,
                    lon: unit.lon,
                })
                .next()
            else {
                continue;
            };
            if !point.x.is_finite()
                || !point.y.is_finite()
                || point.y < 0.
                || point.y > bounds.height
            {
                continue;
            }
            if self.conversation.as_deref() == Some(unit.uid.as_str()) {
                frame.stroke(
                    &Path::circle(point, 13.),
                    canvas::Stroke::default()
                        .with_width(2.)
                        .with_color(Color::WHITE),
                );
            }
            draw_2525_unit(&mut frame, unit, point);
        }
        self.map.draw_path(
            &mut frame,
            &self.editor.points,
            self.editor.kind,
            true,
            true,
        );
        if self.measure.active && !self.measure.points.is_empty() {
            draw_measure(self.map, &mut frame, &self.measure.points);
        }
        draw_alerts(self, &mut frame, bounds);
        vec![frame.into_geometry()]
    }
}

fn draw_overlays(app: &App, frame: &mut Frame, bounds: Rectangle) {
    for feature in app.overlays.visible_features() {
        match feature {
            Feature::Drawing(drawing) => {
                app.map
                    .draw_path(frame, drawing.vertices(), feature.kind(), false, false);
            }
            Feature::Pin(pin) => {
                for tip in app.map.positions(Vertex {
                    lat: pin.lat,
                    lon: pin.lon,
                }) {
                    if tip.y >= 0. && tip.y <= bounds.height {
                        frame.fill(&Path::circle(tip, 6.), iced::color!(0x2b_b8_84));
                        frame.stroke(
                            &Path::circle(tip, 6.),
                            canvas::Stroke::default()
                                .with_width(1.5)
                                .with_color(Color::WHITE),
                        );
                    }
                }
            }
        }
    }
}

fn draw_grid(map: Viewport, frame: &mut Frame, bounds: Rectangle) {
    let step = match map.zoom {
        0..=5 => 10.0,
        6..=9 => 1.0,
        10..=13 => 0.1,
        _ => 0.01,
    };
    let (Some(nw), Some(se)) = (
        map.vertex(Point::ORIGIN),
        map.vertex(Point::new(bounds.width, bounds.height)),
    ) else {
        return;
    };
    let stroke = canvas::Stroke::default()
        .with_width(1.0)
        .with_color(Color::from_rgba(1.0, 1.0, 1.0, 0.28));
    let lat_min = (se.lat.min(nw.lat) / step).floor() * step;
    let lat_max = (se.lat.max(nw.lat) / step).ceil() * step;
    let mut lat = lat_min;
    while lat <= lat_max && lat <= 85.0 {
        if lat >= -85.0
            && let Some(p) = map.positions(Vertex { lat, lon: nw.lon }).next()
        {
            let line = Path::line(Point::new(0., p.y), Point::new(bounds.width, p.y));
            frame.stroke(&line, stroke);
        }
        lat += step;
    }
    let lon_min = (nw.lon.min(se.lon) / step).floor() * step;
    let lon_max = (nw.lon.max(se.lon) / step).ceil() * step;
    let mut lon = lon_min;
    while lon <= lon_max && lon <= 180.0 {
        if lon >= -180.0
            && let Some(p) = map.positions(Vertex { lat: nw.lat, lon }).next()
        {
            let line = Path::line(Point::new(p.x, 0.), Point::new(p.x, bounds.height));
            frame.stroke(&line, stroke);
        }
        lon += step;
    }
}

fn draw_alerts(app: &App, frame: &mut Frame, bounds: Rectangle) {
    let red = iced::color!(0xe5_39_35);
    for alert in &app.alerts.items {
        if alert.cancelled {
            continue;
        }
        let Some(pt) = app
            .map
            .positions(Vertex {
                lat: alert.lat,
                lon: alert.lon,
            })
            .next()
        else {
            continue;
        };
        if !pt.x.is_finite() || !pt.y.is_finite() || pt.y < 0. || pt.y > bounds.height {
            continue;
        }
        frame.fill(&Path::circle(pt, 14.0), Color { a: 0.25, ..red });
        frame.stroke(
            &Path::circle(pt, 14.0),
            canvas::Stroke::default().with_width(2.5).with_color(red),
        );
        frame.fill(&Path::circle(pt, 5.0), red);
        frame.fill_text(canvas::Text {
            content: format!("! {} ({})", alert.callsign, alert.kind_label),
            position: pt + Vector::new(16.0, -6.0),
            color: red,
            size: 12.0.into(),
            ..canvas::Text::default()
        });
    }
}

fn draw_measure(map: Viewport, frame: &mut Frame, points: &[Vertex]) {
    let screen: Vec<Point> = map
        .path_points(points)
        .map(|(x, y)| Point::new(x as f32, y as f32))
        .collect();
    let amber = iced::color!(0xff_c1_07);
    if screen.len() >= 2 {
        let path = Path::new(|b| {
            for (i, p) in screen.iter().copied().enumerate() {
                if i == 0 {
                    b.move_to(p);
                } else {
                    b.line_to(p);
                }
            }
        });
        frame.stroke(
            &path,
            canvas::Stroke::default().with_width(3.0).with_color(amber),
        );
    }
    for p in screen {
        frame.fill(&Path::circle(p, 5.0), amber);
        frame.fill(&Path::circle(p, 2.5), Color::BLACK);
    }
}

fn draw_trail(map: Viewport, frame: &mut Frame, trail: &[Vertex]) {
    let path = Path::new(|builder| {
        for (idx, (x, y)) in map.path_points(trail).enumerate() {
            let pt = Point::new(x as f32, y as f32);
            if idx == 0 {
                builder.move_to(pt);
            } else {
                builder.line_to(pt);
            }
        }
    });
    frame.stroke(
        &path,
        canvas::Stroke::default()
            .with_width(2.0)
            .with_color(Color::from_rgba(0.5, 0.88, 1.0, 0.7)),
    );
}

fn draw_2525_unit(frame: &mut Frame, unit: &crate::live::LiveUnit, point: Point) {
    let badge = crate::tactical::classify_2525(&unit.cot_type);
    let (fill, sym_path) = match badge.affiliation {
        crate::tactical::Affiliation::Friendly => (
            iced::color!(0x80_e0_ff),
            Path::rectangle(point - Vector::new(9., 6.), Size::new(18., 12.)),
        ),
        crate::tactical::Affiliation::Hostile => (
            iced::color!(0xff_80_80),
            Path::new(|p| {
                p.move_to(point + Vector::new(0., -9.));
                p.line_to(point + Vector::new(9., 0.));
                p.line_to(point + Vector::new(0., 9.));
                p.line_to(point + Vector::new(-9., 0.));
                p.close();
            }),
        ),
        crate::tactical::Affiliation::Neutral => (
            iced::color!(0xaa_ff_aa),
            Path::rectangle(point - Vector::new(7., 7.), Size::new(14., 14.)),
        ),
        crate::tactical::Affiliation::Unknown => {
            (iced::color!(0xff_ff_80), Path::circle(point, 7.))
        }
    };
    frame.fill(&sym_path, fill);
    frame.stroke(
        &sym_path,
        canvas::Stroke::default()
            .with_width(1.5)
            .with_color(Color::BLACK),
    );
    if let Some(course) = unit.course_deg {
        let rad = course.to_radians();
        let tip = point + Vector::new((rad.sin() * 18.0) as f32, (-rad.cos() * 18.0) as f32);
        frame.stroke(
            &Path::line(point, tip),
            canvas::Stroke::default()
                .with_width(2.0)
                .with_color(Color::WHITE),
        );
    }
    frame.fill_text(canvas::Text {
        content: unit.callsign.clone(),
        position: point + Vector::new(12., -6.),
        color: Color::WHITE,
        size: 12.0.into(),
        ..canvas::Text::default()
    });
}

fn live_at(app: &App, point: Point, bounds: Rectangle) -> Option<String> {
    app.live.units.values().find_map(|unit| {
        let position = app
            .map
            .positions(Vertex {
                lat: unit.lat,
                lon: unit.lon,
            })
            .next()?;
        (position.y >= 0. && position.y <= bounds.height && position.distance(point) <= 14.)
            .then(|| unit.uid.clone())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn line_crosses_dateline_without_spanning_the_map() {
        let mut map = Viewport::new(Size::new(900., 600.));
        map.x = 0.;
        let vertices = [
            Vertex {
                lat: 0.,
                lon: 179.99,
            },
            Vertex {
                lat: 0.,
                lon: -179.99,
            },
        ];
        let mut points = map.path_points(&vertices);
        let (left, _) = points.next().unwrap();
        let (right, _) = points.next().unwrap();
        assert!(left < 450. && right > 450. && right - left < 60.);
    }

    #[test]
    fn click_round_trips_across_zoom_and_dateline() {
        let mut map = Viewport::new(Size::new(900., 600.));
        map.x = 0.999_99;
        let click = Point::new(720., 120.);
        let pin = map.vertex(click).unwrap();
        assert!(pin.lon < -179.);
        map.zoom(6, Some(click));
        assert!(map.positions(pin).next().unwrap().distance(click) < 0.01);
        map.pan(Vector::new(-13., 22.));
        assert!(
            map.positions(pin)
                .next()
                .unwrap()
                .distance(Point::new(707., 142.))
                < 0.01
        );
    }
}
