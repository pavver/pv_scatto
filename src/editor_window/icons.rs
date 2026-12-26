//! The editor's own single-colour icons, for tools and actions the design system's icon set has
//! no picture for. Each is a 24-unit SVG; the design system fills it white and tints it.

use anyhow::Result;
use operator_ui_egui::Icon;

use super::tool::Tool;

/// A 24-unit SVG document of the parts given.
macro_rules! svg {
    ($($body:expr),* $(,)?) => {
        concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\">",
            $($body,)*
            "</svg>"
        )
    };
}

/// A stroked path: `d` drawn with a round 2-unit white line.
macro_rules! stroke {
    ($d:literal) => {
        concat!(
            "<path d=\"",
            $d,
            "\" fill=\"none\" stroke=\"#fff\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
        )
    };
}

const SELECT: &str = svg!("<path d=\"M5 3 L19 11 L13 12.5 L10 19 Z\"/>");
const TEXT: &str = svg!("<path d=\"M5 4h14v4h-2V6h-4v12h2v2H9v-2h2V6H7v2H5z\"/>");
const LINE: &str = svg!(stroke!("M4 20 L20 4"));
const ARROW: &str = svg!(stroke!("M4 20 L17 7"), "<path d=\"M21 3 L19 12 L12 5 Z\"/>");
const RECTANGLE: &str = svg!(stroke!("M4 6h16v12H4z"));
const ELLIPSE: &str = svg!(
    "<ellipse cx=\"12\" cy=\"12\" rx=\"8.5\" ry=\"6.5\" fill=\"none\" stroke=\"#fff\" stroke-width=\"2\"/>"
);
const HIGHLIGHTER: &str = svg!(
    "<path d=\"M15 2.5 L20.5 8 L13 15.5 H8.5 V11 Z\"/>",
    "<path d=\"M3 18h18v3H3z\" opacity=\"0.55\"/>"
);
const STEP: &str = svg!(
    "<circle cx=\"12\" cy=\"12\" r=\"9\" fill=\"none\" stroke=\"#fff\" stroke-width=\"2\"/>",
    "<path d=\"M12.8 7v10h-2V9.6l-1.6.9V8.4L11.2 7z\"/>"
);
const BLUR: &str = svg!(
    "<circle cx=\"7\" cy=\"7\" r=\"2.6\"/><circle cx=\"17\" cy=\"7\" r=\"1.8\"/>",
    "<circle cx=\"12\" cy=\"12\" r=\"1.3\"/><circle cx=\"7\" cy=\"17\" r=\"1.8\"/>",
    "<circle cx=\"17\" cy=\"17\" r=\"2.6\"/>"
);
const PIXELATE: &str =
    svg!("<path d=\"M4 4h5v5H4z M14 4h5v5h-5z M9 9h5v5H9z M4 14h5v5H4z M14 14h5v5h-5z\"/>");
const CROP: &str = svg!(stroke!("M7 2v15h15"), stroke!("M2 7h15v15"));
const IMAGE: &str = svg!(
    stroke!("M3 5h18v14H3z"),
    "<path d=\"M5 17 L10 11 L13 14.5 L15.5 12 L19 17 Z\"/><circle cx=\"16\" cy=\"8.5\" r=\"1.6\"/>"
);
const EFFECTS: &str = svg!(
    stroke!("M4 20 L15 9"),
    "<path d=\"M17 2 L18.2 5.8 L22 7 L18.2 8.2 L17 12 L15.8 8.2 L12 7 L15.8 5.8 Z\"/>",
    "<path d=\"M7 3 L7.7 5.3 L10 6 L7.7 6.7 L7 9 L6.3 6.7 L4 6 L6.3 5.3 Z\"/>"
);
const SHARE: &str = svg!(
    stroke!("M12 15V3"),
    stroke!("M7 8 L12 3 L17 8"),
    stroke!("M5 12v8h14v-8")
);
const UNDO: &str = svg!(
    stroke!("M8 5 L3 10 L8 15"),
    stroke!("M3 10h11a6 6 0 0 1 0 12h-3")
);
const REDO: &str = svg!(
    stroke!("M16 5 L21 10 L16 15"),
    stroke!("M21 10H10a6 6 0 0 0 0 12h3")
);
const ZOOM_IN: &str = svg!(
    stroke!("M10 3a7 7 0 1 0 0.01 0z"),
    stroke!("M15 15 L21 21"),
    stroke!("M7 10h6 M10 7v6")
);
const ZOOM_OUT: &str = svg!(
    stroke!("M10 3a7 7 0 1 0 0.01 0z"),
    stroke!("M15 15 L21 21"),
    stroke!("M7 10h6")
);
const FIT: &str = svg!(stroke!("M3 8V3h5 M16 3h5v5 M21 16v5h-5 M8 21H3v-5"));
const ACTUAL: &str = svg!(
    stroke!("M6 7v10 M18 7v10"),
    "<circle cx=\"12\" cy=\"9.5\" r=\"1.3\"/><circle cx=\"12\" cy=\"14.5\" r=\"1.3\"/>"
);
const PROJECT: &str = svg!(
    stroke!("M12 3 L21 8 L12 13 L3 8 Z"),
    stroke!("M3 12.5 L12 17.5 L21 12.5"),
    stroke!("M3 17 L12 22 L21 17")
);
const SAVE_AS: &str = svg!(
    stroke!("M5 3h11l4 4v6"),
    stroke!("M5 3v18h7"),
    stroke!("M8 3v5h7V3"),
    stroke!("M15 16l2 2 4-4")
);

const PIN: &str = svg!("<path d=\"M9 3h6v2l-1 1v5l3 3v2h-4v6l-1 1-1-1v-6H6v-2l3-3V6L8 5V3z\"/>");

/// Every icon of the editor, checked once when the window opens.
pub struct Icons {
    pub select: Icon,
    pub text: Icon,
    pub line: Icon,
    pub arrow: Icon,
    pub rectangle: Icon,
    pub ellipse: Icon,
    pub highlighter: Icon,
    pub step: Icon,
    pub blur: Icon,
    pub pixelate: Icon,
    pub crop: Icon,
    pub undo: Icon,
    pub redo: Icon,
    pub zoom_in: Icon,
    pub zoom_out: Icon,
    pub fit: Icon,
    pub actual: Icon,
    pub project: Icon,
    pub save_as: Icon,
    pub pin: Icon,
    pub image: Icon,
    pub effects: Icon,
    pub share: Icon,
}

impl Icons {
    /// Checks and makes every icon; fails naming the first whose SVG cannot be drawn.
    pub fn load() -> Result<Self> {
        let icon = |name: &'static str, svg: &'static str| Icon::custom(name, svg);
        Ok(Self {
            select: icon("pv-select", SELECT)?,
            text: icon("pv-text", TEXT)?,
            line: icon("pv-line", LINE)?,
            arrow: icon("pv-arrow", ARROW)?,
            rectangle: icon("pv-rectangle", RECTANGLE)?,
            ellipse: icon("pv-ellipse", ELLIPSE)?,
            highlighter: icon("pv-highlighter", HIGHLIGHTER)?,
            step: icon("pv-step", STEP)?,
            blur: icon("pv-blur", BLUR)?,
            pixelate: icon("pv-pixelate", PIXELATE)?,
            crop: icon("pv-crop", CROP)?,
            undo: icon("pv-undo", UNDO)?,
            redo: icon("pv-redo", REDO)?,
            zoom_in: icon("pv-zoom-in", ZOOM_IN)?,
            zoom_out: icon("pv-zoom-out", ZOOM_OUT)?,
            fit: icon("pv-fit", FIT)?,
            actual: icon("pv-actual", ACTUAL)?,
            project: icon("pv-project", PROJECT)?,
            save_as: icon("pv-save-as", SAVE_AS)?,
            pin: icon("pv-pin", PIN)?,
            image: icon("pv-image", IMAGE)?,
            effects: icon("pv-effects", EFFECTS)?,
            share: icon("pv-share", SHARE)?,
        })
    }

    /// The icon of `tool`.
    pub fn tool(&self, tool: Tool) -> Icon {
        match tool {
            Tool::Select => self.select,
            Tool::Text => self.text,
            Tool::Line => self.line,
            Tool::Arrow => self.arrow,
            Tool::Rectangle => self.rectangle,
            Tool::Ellipse => self.ellipse,
            Tool::Highlighter => self.highlighter,
            Tool::Step => self.step,
            Tool::Blur => self.blur,
            Tool::Pixelate => self.pixelate,
            Tool::Crop => self.crop,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_draws_and_each_tool_has_its_own() -> Result<()> {
        let icons = Icons::load()?;
        let mut names: Vec<_> = Tool::ALL.iter().map(|&t| icons.tool(t).name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Tool::ALL.len());
        let picture = operator_ui_egui::core::icon::rasterize(&icons.arrow.svg(), 24, 24)
            .map_err(anyhow::Error::msg)?;
        assert!(
            picture.pixels().iter().any(|p| p.a() > 0),
            "the arrow shows"
        );
        Ok(())
    }
}
