//! JSON document model shared by the report host and the XLSX renderer.
//!
//! The host owns tag semantics and assembles this model; the plugin only lays
//! it out. Keeping the model free of tag names makes the renderer reusable
//! for any declarative report.

use serde::Deserialize;

/// One report document.
#[derive(Debug, Clone, Deserialize)]
pub struct Document {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub generated_at: String,
    #[serde(default = "default_sheet_name")]
    pub sheet_name: String,
    #[serde(default)]
    pub sections: Vec<Section>,
}

fn default_sheet_name() -> String {
    "Report".into()
}

/// A section is either a measurement matrix or a simple value table.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Section {
    /// Rows × measurement columns, with optional before/after subcolumns.
    Matrix {
        #[serde(default)]
        title: Option<String>,
        #[serde(default = "default_row_header")]
        row_header: String,
        #[serde(default)]
        columns: Vec<MatrixColumn>,
        #[serde(default)]
        rows: Vec<MatrixRow>,
    },
    /// Rows × named value columns.
    Table {
        #[serde(default)]
        title: Option<String>,
        #[serde(default = "default_row_header")]
        row_header: String,
        #[serde(default)]
        headers: Vec<String>,
        #[serde(default)]
        rows: Vec<TableRow>,
    },
}

fn default_row_header() -> String {
    "Indicator".into()
}

/// One measurement group: a header spanning one or more subcolumns.
#[derive(Debug, Clone, Deserialize)]
pub struct MatrixColumn {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub subcolumns: Vec<String>,
}

impl MatrixColumn {
    /// Width in worksheet columns (at least one).
    pub fn width(&self) -> usize {
        self.subcolumns.len().max(1)
    }
}

/// One matrix row. `merge_groups` means one cell per measurement group,
/// merged across all of the group's subcolumns (e.g. pressure delta).
#[derive(Debug, Clone, Deserialize)]
pub struct MatrixRow {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub merge_groups: bool,
    #[serde(default)]
    pub cells: Vec<Cell>,
}

/// One table row; the first worksheet column is the label.
#[derive(Debug, Clone, Deserialize)]
pub struct TableRow {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub cells: Vec<Cell>,
}

/// One value cell. `None` renders as a styled blank.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Cell {
    #[serde(default)]
    pub value: Option<f64>,
    #[serde(default)]
    pub format: Option<String>,
}

impl Cell {
    pub fn format(&self) -> CellFormat {
        CellFormat::parse(self.format.as_deref())
    }
}

/// Supported number formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellFormat {
    Int,
    Float0,
    Float1,
    Float2,
    Float3,
    General,
}

impl CellFormat {
    pub fn parse(value: Option<&str>) -> Self {
        match value.unwrap_or("float2").to_ascii_lowercase().as_str() {
            "int" | "integer" => Self::Int,
            "float0" => Self::Float0,
            "float1" | "f1" => Self::Float1,
            "float2" | "f2" | "float" => Self::Float2,
            "float3" | "f3" => Self::Float3,
            "general" | "text" => Self::General,
            _ => Self::Float2,
        }
    }
}
