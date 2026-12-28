//! Core types for MiruOffice: document kinds, safety caps, and the display
//! list that layout produces and the GPUI renderer paints.
//!
//! This crate has no GPUI dependency. Parsers turn a file into a document
//! model, layout turns the model into a [`DisplayList`] in page coordinates,
//! and `miruoffice-gpui` paints it. The display list is the testable seam:
//! layout fidelity is checked by comparing display lists and rendered
//! captures against Microsoft Office output for the same files.

/// Largest document file accepted, in bytes.
pub const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;
/// Largest decompressed size of a single package part, in bytes.
pub const MAX_PART_BYTES: u64 = 32 * 1024 * 1024;
/// Most parts a package may contain before it is rejected as not an Office
/// document worth listing.
pub const MAX_PARTS: usize = 50_000;
/// Deepest element nesting a parser will follow.
pub const MAX_DEPTH: usize = 256;

/// The kind of Office document, by the application that owns the format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocumentKind {
    Word,
    Excel,
    PowerPoint,
}

/// A concrete file format MiruOffice can open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Docx,
    Docm,
    Xlsx,
    Xlsm,
    Xlsb,
    Pptx,
    Pptm,
    /// Legacy binary Word (OLE compound file).
    Doc,
    /// Legacy binary Excel (OLE compound file).
    Xls,
    /// Legacy binary PowerPoint (OLE compound file).
    Ppt,
}

impl Format {
    pub fn kind(self) -> DocumentKind {
        match self {
            Format::Docx | Format::Docm | Format::Doc => DocumentKind::Word,
            Format::Xlsx | Format::Xlsm | Format::Xlsb | Format::Xls => DocumentKind::Excel,
            Format::Pptx | Format::Pptm | Format::Ppt => DocumentKind::PowerPoint,
        }
    }

    /// True for the pre-2007 binary formats stored in an OLE compound file.
    pub fn is_legacy(self) -> bool {
        matches!(self, Format::Doc | Format::Xls | Format::Ppt)
    }

    /// True for macro-enabled formats. Macros are never executed; the
    /// document is viewed as its macro-free counterpart.
    pub fn is_macro_enabled(self) -> bool {
        matches!(self, Format::Docm | Format::Xlsm | Format::Pptm)
    }

    pub fn from_extension(extension: &str) -> Option<Format> {
        let format = match extension.to_ascii_lowercase().as_str() {
            "docx" => Format::Docx,
            "docm" => Format::Docm,
            "xlsx" => Format::Xlsx,
            "xlsm" => Format::Xlsm,
            "xlsb" => Format::Xlsb,
            "pptx" => Format::Pptx,
            "pptm" | "ppsx" | "ppsm" | "potx" | "potm" => Format::Pptm,
            "doc" | "dot" => Format::Doc,
            "xls" | "xlt" => Format::Xls,
            "ppt" | "pps" | "pot" => Format::Ppt,
            _ => return None,
        };
        Some(format)
    }
}

/// Signature of an OLE compound file: legacy binary formats, and also
/// password-protected OOXML wrapping an encrypted package.
pub const OLE_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// What the leading bytes of a file say about its container, independent of
/// the file name. Parsers cross-check this against the claimed format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// A zip package: OOXML (`.docx`, `.xlsx`, `.pptx`, ...).
    Zip,
    /// An OLE compound file: legacy binary format or encrypted OOXML.
    Ole,
    Unknown,
}

pub fn sniff_container(bytes: &[u8]) -> Container {
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        Container::Zip
    } else if bytes.starts_with(&OLE_MAGIC) {
        Container::Ole
    } else {
        Container::Unknown
    }
}

/// An RGBA color, channels in `0..=255`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Color = Color::rgb(0, 0, 0);
    pub const WHITE: Color = Color::rgb(255, 255, 255);
    pub const TRANSPARENT: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };

    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }
}

/// A point in page coordinates, in points (1/72 inch), origin at the
/// top-left of the page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// An axis-aligned rectangle in page coordinates, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub origin: Point,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect {
            origin: Point { x, y },
            width,
            height,
        }
    }

    pub fn right(&self) -> f32 {
        self.origin.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.origin.y + self.height
    }
}

/// Font metrics used by layout measurement and by text runs.
#[derive(Debug, Clone, PartialEq)]
pub struct FontSpec {
    pub family: String,
    /// Size in points.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
}

impl FontSpec {
    pub fn new(family: impl Into<String>, size: f32, bold: bool, italic: bool) -> FontSpec {
        FontSpec {
            family: family.into(),
            size,
            bold,
            italic,
        }
    }
}

/// A run of text sharing one style, positioned by its baseline start.
#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    pub text: String,
    pub origin: Point,
    /// Font family name as written in the document; substitution happens at
    /// paint time against system fonts.
    pub font_family: String,
    pub font_size: f32,
    pub bold: bool,
    pub italic: bool,
    pub color: Color,
    /// Draw a single underline under the run (hyperlinks, styled underline).
    pub underline: bool,
    /// Clockwise rotation in degrees around `origin`. 0 is upright.
    pub rotation_deg: f32,
}

/// One segment of a path in page coordinates.
#[derive(Debug, Clone, PartialEq)]
pub enum PathSeg {
    MoveTo(Point),
    LineTo(Point),
    CubicTo { c1: Point, c2: Point, to: Point },
    QuadTo { ctrl: Point, to: Point },
    Close,
}

/// One drawing operation in a display list.
#[derive(Debug, Clone, PartialEq)]
pub enum DrawCmd {
    FillRect {
        rect: Rect,
        color: Color,
    },
    StrokeRect {
        rect: Rect,
        color: Color,
        width: f32,
    },
    Line {
        from: Point,
        to: Point,
        color: Color,
        width: f32,
    },
    Text(TextRun),
    /// An image placed into `rect`; `image` indexes the document's image
    /// table held by the renderer.
    Image {
        rect: Rect,
        image: u32,
    },
    /// An image placed into `rect`, referenced by its package zip path
    /// (for example `xl/media/image1.png`). Layout does not decode bytes.
    ImagePath {
        rect: Rect,
        path: String,
    },
    FillPath {
        segs: Vec<PathSeg>,
        color: Color,
    },
    StrokePath {
        segs: Vec<PathSeg>,
        color: Color,
        width: f32,
        /// Empty means a solid stroke. Otherwise dash/gap lengths in points.
        dash: Vec<f32>,
    },
    PushClip {
        rect: Rect,
    },
    PopClip,
}

/// One laid-out page (a Word page, an Excel sheet view, a PowerPoint slide).
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// Page size in points.
    pub width: f32,
    pub height: f32,
    pub commands: Vec<DrawCmd>,
}

/// A whole document laid out for painting, page by page.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayList {
    pub kind: DocumentKind,
    pub pages: Vec<Page>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_map_to_formats() {
        assert_eq!(Format::from_extension("docx"), Some(Format::Docx));
        assert_eq!(Format::from_extension("XLS"), Some(Format::Xls));
        assert_eq!(Format::from_extension("dot"), Some(Format::Doc));
        assert_eq!(Format::from_extension("xlt"), Some(Format::Xls));
        assert_eq!(Format::from_extension("pot"), Some(Format::Ppt));
        assert_eq!(Format::from_extension("ppsx"), Some(Format::Pptm));
        assert_eq!(Format::from_extension("pdf"), None);
    }

    #[test]
    fn legacy_and_macro_flags() {
        assert!(Format::Doc.is_legacy());
        assert!(!Format::Docx.is_legacy());
        assert!(Format::Xlsm.is_macro_enabled());
        assert_eq!(Format::Ppt.kind(), DocumentKind::PowerPoint);
    }

    #[test]
    fn containers_are_sniffed() {
        assert_eq!(sniff_container(b"PK\x03\x04rest"), Container::Zip);
        assert_eq!(sniff_container(&OLE_MAGIC), Container::Ole);
        assert_eq!(sniff_container(b"%PDF-"), Container::Unknown);
        assert_eq!(sniff_container(b""), Container::Unknown);
    }
}
