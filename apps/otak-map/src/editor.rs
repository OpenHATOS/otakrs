use crate::Message;
use iced::{
    Alignment, Element,
    widget::{button, row, text},
};
use otak_cot::{Drawing, Feature, Kind, Pin, Vertex};
use uuid::Uuid;

pub struct Editor {
    pub kind: Kind,
    pub points: Vec<Vertex>,
    pub saving: bool,
}

impl Editor {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            points: Vec::new(),
            saving: false,
        }
    }

    pub fn click(&mut self, v: Vertex) -> Option<Feature> {
        if self.kind == Kind::Pin {
            return Some(Feature::Pin(Pin {
                uid: Uuid::new_v4(),
                lat: v.lat,
                lon: v.lon,
            }));
        }
        if !self.saving
            && self.points.len() < Drawing::MAX_VERTICES
            && self.points.last() != Some(&v)
            && self.points.first() != Some(&v)
        {
            self.points.push(v);
        }
        None
    }

    pub fn finish(&mut self) -> Option<Feature> {
        if self.saving {
            return None;
        }
        // Keep the editable vertices until the server acknowledges the drawing.
        let drawing = Drawing::new(Uuid::new_v4(), self.kind, self.points.clone())?;
        self.saving = true;
        Some(Feature::Drawing(drawing))
    }

    pub fn tools(&self) -> Element<'_, Message> {
        let mut tools = row![].spacing(4);
        for (kind, label) in [
            (Kind::Pin, "Pin"),
            (Kind::Line, "Line"),
            (Kind::Polygon, "Polygon"),
        ] {
            let active = self.kind == kind;
            tools = tools.push(
                button(text(label).size(15))
                    .style(if active {
                        button::primary
                    } else {
                        button::secondary
                    })
                    .on_press_maybe(
                        (self.points.is_empty() || active).then_some(Message::Tool(kind)),
                    ),
            );
        }
        tools.into()
    }

    pub fn controls(&self) -> Element<'_, Message> {
        let count = self.points.len();
        let ready = Drawing::valid(self.kind, &self.points);
        let hint = if self.saving {
            "Saving…".to_owned()
        } else if count == 0 {
            "Click to start".to_owned()
        } else if count == Drawing::MAX_VERTICES {
            format!("{count} points · limit")
        } else if ready {
            format!("{count} points")
        } else if self.kind == Kind::Polygon && count == 1 {
            "Add 2 points".to_owned()
        } else {
            "Add a point".to_owned()
        };
        row![
            text(hint).size(15),
            button("Undo")
                .style(button::secondary)
                .on_press_maybe((count > 0 && !self.saving).then_some(Message::Undo)),
            button("Cancel")
                .style(button::secondary)
                .on_press_maybe((!self.saving).then_some(Message::Cancel)),
            button("Finish").on_press_maybe((ready && !self.saving).then_some(Message::Finish))
        ]
        .align_y(Alignment::Center)
        .spacing(10)
        .into()
    }
}
