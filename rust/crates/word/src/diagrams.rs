//! Offline Mermaid → SVG → PNG. Only the renderer produces SVG. Neither local
//! nor remote references in its output may resolve to additional resources.
use crate::media::Picture;
use mermaid_rs_renderer::{self as mermaid, DiagramKind};
use resvg::{tiny_skia, usvg};
use std::sync::{Arc, LazyLock};

static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
    let mut fonts = usvg::fontdb::Database::new();
    fonts.load_system_fonts();
    Arc::new(fonts)
});

pub(crate) struct Diagrams {
    attempts: usize,
    bytes_left: usize,
}

impl Default for Diagrams {
    fn default() -> Self {
        Self {
            attempts: 12,
            bytes_left: 8 * 1024 * 1024,
        }
    }
}

impl Diagrams {
    // A diagram that cannot be projected reliably stays visible as source.
    pub fn render(&mut self, source: &str) -> Option<Picture> {
        self.attempts = self.attempts.checked_sub(1)?;
        if self.bytes_left == 0
            || source.len() > 8192
            || source.lines().count() > 128
            || source.contains("%%{")
            || !matches!(
                source.split_whitespace().next(),
                Some("graph" | "flowchart" | "sequenceDiagram")
            )
        {
            return None;
        }
        let picture = std::panic::catch_unwind(|| render(source)).ok()??;
        self.bytes_left = self.bytes_left.checked_sub(picture.png.len())?;
        Some(picture)
    }
}

fn render(source: &str) -> Option<Picture> {
    let graph = mermaid::parse_mermaid_strict(source).ok()?.graph;
    if !matches!(graph.kind, DiagramKind::Flowchart | DiagramKind::Sequence)
        || graph.nodes.is_empty()
        || graph.nodes.len() > 64
        || graph.edges.len() > 96
        || !graph.node_links.is_empty()
        || FONTS.is_empty()
    {
        return None;
    }
    let theme = mermaid::Theme {
        font_family: "Roboto, Arial, DejaVu Sans, Liberation Sans, sans-serif".into(),
        ..mermaid::Theme::modern()
    };
    let config = mermaid::LayoutConfig {
        // Avoid a second system-font scan and a renderer-specific disk cache.
        fast_text_metrics: true,
        ..Default::default()
    };
    let layout = mermaid::compute_layout(&graph, &theme, &config);
    let svg = mermaid::render_svg(&layout, &theme, &config);
    let options = usvg::Options {
        fontdb: Arc::clone(&FONTS),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(&svg, &options).ok()?;
    // Draw at up to 2x for print. Store logical dimensions for Word (96 dpi).
    let size = tree.size();
    let scale = (1240.0 / size.width()).min(1640.0 / size.height()).min(2.0);
    let mut pixmap = tiny_skia::Pixmap::new(
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    )?;
    pixmap.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some(Picture {
        png: pixmap.encode_png().ok()?,
        width: size.width().ceil() as u32,
        height: size.height().ceil() as u32,
    })
}
