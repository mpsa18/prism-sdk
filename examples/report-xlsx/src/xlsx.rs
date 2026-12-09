//! Minimal XLSX writer used by the report plugin.
//!
//! The report is a plain worksheet: title/subtitle, matrix sections with
//! merged measurement headers, and simple value tables. The writer produces a
//! valid OOXML package (ZIP with stored entries) without external crates, so
//! the same code compiles natively for tests and for `wasm32-wasip2`.

use crate::document::{CellFormat, Document, Section};

/// Render a document into XLSX bytes.
pub fn render(document: &Document) -> Result<Vec<u8>, String> {
    validate(document)?;

    let overall_width = document
        .sections
        .iter()
        .map(section_width)
        .max()
        .unwrap_or(2)
        .max(2);

    let mut builder = Builder::default();

    let title = if document.title.trim().is_empty() {
        "Report"
    } else {
        document.title.trim()
    };
    let title_row = builder.row(26.0);
    builder.fill(title_row, 0, overall_width - 1, Style::Title);
    builder.cell(title_row, 0, Style::Title, Some(Value::Text(title.into())));
    builder.merge(title_row, 0, title_row, overall_width - 1);

    let has_subtitle = document
        .subtitle
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    if has_subtitle || !document.generated_at.trim().is_empty() {
        let row = builder.row(20.0);
        if let Some(subtitle) = document.subtitle.as_deref() {
            if !subtitle.trim().is_empty() {
                builder.cell(row, 0, Style::Subtitle, Some(Value::Text(subtitle.into())));
            }
        }
        if !document.generated_at.trim().is_empty() {
            builder.cell(
                row,
                overall_width - 1,
                Style::Generated,
                Some(Value::Text(format!(
                    "Generated: {}",
                    document.generated_at.trim()
                ))),
            );
        }
    }

    builder.row(8.0);
    for section in &document.sections {
        render_section(&mut builder, section);
        builder.row(8.0);
    }

    let sheet_xml = builder.to_sheet_xml();
    let sheet_name = sanitize_sheet_name(&document.sheet_name);
    build_package(&sheet_name, &sheet_xml)
}

fn section_width(section: &Section) -> usize {
    match section {
        Section::Matrix { columns, .. } => {
            1 + columns
                .iter()
                .map(|column| column.subcolumns.len().max(1))
                .sum::<usize>()
        }
        Section::Table { headers, .. } => 1 + headers.len(),
    }
}

fn render_section(builder: &mut Builder, section: &Section) {
    match section {
        Section::Matrix {
            title,
            row_header,
            columns,
            rows,
        } => {
            let total_width = section_width(section);
            if let Some(title) = title.as_deref().filter(|t| !t.trim().is_empty()) {
                let row = builder.row(22.0);
                builder.fill(row, 0, total_width - 1, Style::Section);
                builder.cell(row, 0, Style::Section, Some(Value::Text(title.into())));
                builder.merge(row, 0, row, total_width - 1);
            }

            let group_row = builder.row(30.0);
            let sub_row = builder.row(30.0);
            builder.fill(group_row, 0, 0, Style::Header);
            builder.cell(
                group_row,
                0,
                Style::Header,
                Some(Value::Text(row_header.clone())),
            );
            builder.fill(sub_row, 0, 0, Style::Header);
            builder.merge(group_row, 0, sub_row, 0);

            let mut col = 1usize;
            for column in columns {
                let width = column.subcolumns.len().max(1);
                builder.fill(group_row, col, col + width - 1, Style::Header);
                builder.cell(
                    group_row,
                    col,
                    Style::Header,
                    Some(Value::Text(column.label.clone())),
                );
                if width > 1 {
                    builder.merge(group_row, col, group_row, col + width - 1);
                }

                if column.subcolumns.is_empty() {
                    builder.fill(sub_row, col, col + width - 1, Style::Header);
                } else {
                    for (offset, label) in column.subcolumns.iter().enumerate() {
                        builder.cell(
                            sub_row,
                            col + offset,
                            Style::Header,
                            Some(Value::Text(label.clone())),
                        );
                    }
                }
                col += width;
            }

            for row in rows {
                let sheet_row = builder.row(16.0);
                builder.fill(sheet_row, 0, 0, Style::Label);
                builder.cell(
                    sheet_row,
                    0,
                    Style::Label,
                    Some(Value::Text(row.label.clone())),
                );

                if row.merge_groups {
                    let mut col = 1usize;
                    for (index, column) in columns.iter().enumerate() {
                        let width = column.subcolumns.len().max(1);
                        let cell = row.cells.get(index).cloned().unwrap_or_default();
                        let style = Style::Data(cell.format());
                        builder.fill(sheet_row, col, col + width - 1, style);
                        if let Some(value) = cell.value {
                            builder.cell(sheet_row, col, style, Some(Value::Number(value)));
                        }
                        if width > 1 {
                            builder.merge(sheet_row, col, sheet_row, col + width - 1);
                        }
                        col += width;
                    }
                } else {
                    let mut col = 1usize;
                    let mut index = 0usize;
                    for column in columns {
                        for _ in 0..column.subcolumns.len().max(1) {
                            let cell = row.cells.get(index).cloned().unwrap_or_default();
                            let style = Style::Data(cell.format());
                            builder.cell(sheet_row, col, style, cell.value.map(Value::Number));
                            col += 1;
                            index += 1;
                        }
                    }
                }
            }
        }
        Section::Table {
            title,
            row_header,
            headers,
            rows,
        } => {
            let total_width = 1 + headers.len();
            if let Some(title) = title.as_deref().filter(|t| !t.trim().is_empty()) {
                let row = builder.row(22.0);
                builder.fill(row, 0, total_width - 1, Style::Section);
                builder.cell(row, 0, Style::Section, Some(Value::Text(title.into())));
                builder.merge(row, 0, row, total_width - 1);
            }

            let header_row = builder.row(28.0);
            builder.fill(header_row, 0, total_width - 1, Style::Header);
            builder.cell(
                header_row,
                0,
                Style::Header,
                Some(Value::Text(row_header.clone())),
            );
            for (index, label) in headers.iter().enumerate() {
                builder.cell(
                    header_row,
                    index + 1,
                    Style::Header,
                    Some(Value::Text(label.clone())),
                );
            }

            for row in rows {
                let sheet_row = builder.row(16.0);
                builder.fill(sheet_row, 0, 0, Style::Label);
                builder.cell(
                    sheet_row,
                    0,
                    Style::Label,
                    Some(Value::Text(row.label.clone())),
                );
                for index in 0..headers.len() {
                    let cell = row.cells.get(index).cloned().unwrap_or_default();
                    let style = Style::Data(cell.format());
                    builder.cell(sheet_row, index + 1, style, cell.value.map(Value::Number));
                }
            }
        }
    }
}

fn validate(document: &Document) -> Result<(), String> {
    if document.sections.is_empty() {
        return Err("report document has no sections".into());
    }
    if document.sections.len() > 64 {
        return Err("report document has too many sections".into());
    }

    let mut total_cells = 0usize;
    for section in &document.sections {
        match section {
            Section::Matrix { columns, rows, .. } => {
                if columns.is_empty() {
                    return Err("matrix section has no columns".into());
                }
                if columns.len() > 64 {
                    return Err("matrix section has too many columns".into());
                }
                if rows.len() > 2_000 {
                    return Err("matrix section has too many rows".into());
                }
                let expected: usize = columns
                    .iter()
                    .map(|column| column.subcolumns.len().max(1))
                    .sum();
                for row in rows {
                    let wanted = if row.merge_groups {
                        columns.len()
                    } else {
                        expected
                    };
                    if row.cells.len() != wanted {
                        return Err(format!(
                            "matrix row '{}' has {} cells, expected {}",
                            row.label,
                            row.cells.len(),
                            wanted
                        ));
                    }
                    total_cells = total_cells.saturating_add(row.cells.len());
                }
            }
            Section::Table { headers, rows, .. } => {
                if headers.is_empty() {
                    return Err("table section has no value columns".into());
                }
                if headers.len() > 64 {
                    return Err("table section has too many columns".into());
                }
                if rows.len() > 2_000 {
                    return Err("table section has too many rows".into());
                }
                for row in rows {
                    if row.cells.len() > headers.len() {
                        return Err(format!(
                            "table row '{}' has {} cells, expected at most {}",
                            row.label,
                            row.cells.len(),
                            headers.len()
                        ));
                    }
                    total_cells = total_cells.saturating_add(row.cells.len());
                }
            }
        }
    }

    if total_cells > 200_000 {
        return Err("report document has too many cells".into());
    }
    Ok(())
}

// ─── Worksheet builder ──────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    Title,
    Subtitle,
    Section,
    Header,
    Label,
    Generated,
    Data(CellFormat),
}

impl Style {
    fn id(self) -> u8 {
        match self {
            Style::Title => 1,
            Style::Subtitle => 2,
            Style::Section => 3,
            Style::Header => 4,
            Style::Label => 5,
            Style::Data(CellFormat::Int) => 6,
            Style::Data(CellFormat::Float0) => 7,
            Style::Data(CellFormat::Float1) => 8,
            Style::Data(CellFormat::Float2) => 9,
            Style::Data(CellFormat::Float3) => 10,
            Style::Data(CellFormat::General) => 12,
            Style::Generated => 11,
        }
    }
}

#[derive(Debug, Clone)]
enum Value {
    Number(f64),
    Text(String),
}

#[derive(Debug, Clone)]
struct OutCell {
    col: usize,
    value: Option<Value>,
    style: Style,
}

#[derive(Debug, Clone, Default)]
struct OutRow {
    height: f64,
    cells: Vec<OutCell>,
}

#[derive(Debug, Default)]
struct Builder {
    rows: Vec<OutRow>,
    merges: Vec<String>,
    max_col: usize,
}

impl Builder {
    fn row(&mut self, height: f64) -> usize {
        self.rows.push(OutRow {
            height,
            cells: Vec::new(),
        });
        self.rows.len() - 1
    }

    fn cell(&mut self, row: usize, col: usize, style: Style, value: Option<Value>) {
        self.max_col = self.max_col.max(col);
        let cells = &mut self.rows[row].cells;
        if let Some(cell) = cells.iter_mut().find(|cell| cell.col == col) {
            cell.style = style;
            cell.value = value;
        } else {
            cells.push(OutCell { col, value, style });
        }
    }

    fn fill(&mut self, row: usize, first_col: usize, last_col: usize, style: Style) {
        for col in first_col..=last_col {
            self.cell(row, col, style, None);
        }
    }

    fn merge(&mut self, row1: usize, col1: usize, row2: usize, col2: usize) {
        if row1 == row2 && col1 == col2 {
            return;
        }
        let reference = format!(
            "{}{}:{}{}",
            col_name(col1),
            row1 + 1,
            col_name(col2),
            row2 + 1
        );
        if !self.merges.contains(&reference) {
            self.merges.push(reference);
        }
    }

    fn to_sheet_xml(&self) -> String {
        let rows = self.rows.len().max(1);
        let cols = self.max_col + 1;
        let mut xml = String::with_capacity(16 * 1024);
        xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>");
        xml.push_str(
            "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
        );
        xml.push_str("<sheetPr><pageSetUpPr fitToPage=\"1\"/></sheetPr>");
        xml.push_str(&format!(
            "<dimension ref=\"A1:{}{}\"/>",
            col_name(cols.saturating_sub(1)),
            rows
        ));
        xml.push_str("<sheetViews><sheetView workbookViewId=\"0\"/></sheetViews>");
        xml.push_str("<sheetFormatPr defaultRowHeight=\"15\"/>");
        xml.push_str("<cols>");
        xml.push_str("<col min=\"1\" max=\"1\" width=\"24\" customWidth=\"1\"/>");
        if cols > 1 {
            xml.push_str(&format!(
                "<col min=\"2\" max=\"{cols}\" width=\"12\" customWidth=\"1\"/>"
            ));
        }
        xml.push_str("</cols>");
        xml.push_str("<sheetData>");

        for (row_index, row) in self.rows.iter().enumerate() {
            let excel_row = row_index + 1;
            xml.push_str(&format!("<row r=\"{excel_row}\""));
            if row.height > 0.0 {
                xml.push_str(&format!(
                    " ht=\"{}\" customHeight=\"1\"",
                    trim_number(row.height)
                ));
            }
            if row.cells.is_empty() {
                xml.push_str("/>");
                continue;
            }
            xml.push('>');
            let mut cells: Vec<&OutCell> = row.cells.iter().collect();
            cells.sort_by_key(|cell| cell.col);
            for cell in cells {
                let reference = format!("{}{}", col_name(cell.col), excel_row);
                match &cell.value {
                    Some(Value::Number(value)) => {
                        xml.push_str(&format!(
                            "<c r=\"{reference}\" s=\"{}\"><v>{}</v></c>",
                            cell.style.id(),
                            trim_number(*value)
                        ));
                    }
                    Some(Value::Text(text)) => {
                        xml.push_str(&format!(
                            "<c r=\"{reference}\" s=\"{}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                            cell.style.id(),
                            xml_escape(text)
                        ));
                    }
                    None => {
                        xml.push_str(&format!("<c r=\"{reference}\" s=\"{}\"/>", cell.style.id()));
                    }
                }
            }
            xml.push_str("</row>");
        }

        xml.push_str("</sheetData>");
        if !self.merges.is_empty() {
            xml.push_str(&format!("<mergeCells count=\"{}\">", self.merges.len()));
            for reference in &self.merges {
                xml.push_str(&format!("<mergeCell ref=\"{reference}\"/>"));
            }
            xml.push_str("</mergeCells>");
        }
        xml.push_str("<printOptions horizontalCentered=\"1\"/>");
        xml.push_str(
            "<pageMargins left=\"0.3\" right=\"0.3\" top=\"0.5\" bottom=\"0.5\" header=\"0.2\" footer=\"0.2\"/>",
        );
        xml.push_str(
            "<pageSetup paperSize=\"9\" orientation=\"landscape\" fitToWidth=\"1\" fitToHeight=\"0\"/>",
        );
        xml.push_str("</worksheet>");
        xml
    }
}

fn trim_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

fn col_name(mut col: usize) -> String {
    let mut name = String::new();
    col += 1;
    while col > 0 {
        let rem = (col - 1) % 26;
        name.insert(0, (b'A' + rem as u8) as char);
        col = (col - 1) / 26;
    }
    name
}

fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' | '\r' | '\t' => out.push(' '),
            ch if ch.is_control() => out.push(' '),
            ch => out.push(ch),
        }
    }
    out
}

fn sanitize_sheet_name(value: &str) -> String {
    let mut out: String = value
        .chars()
        .map(|ch| match ch {
            '[' | ']' | ':' | '*' | '?' | '/' | '\\' => '_',
            ch if ch.is_control() => '_',
            ch => ch,
        })
        .take(31)
        .collect();
    if out.trim().is_empty() {
        out = "Report".into();
    }
    out
}

// ─── OOXML package ──────────────────────────────────────────────────────────

fn build_package(sheet_name: &str, sheet_xml: &str) -> Result<Vec<u8>, String> {
    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
</Types>"#;

    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;

    let workbook = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="{}" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#,
        xml_escape(sheet_name)
    );

    let workbook_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;

    let styles = styles_xml();

    let mut zip = Zip::new();
    zip.add("[Content_Types].xml", content_types.as_bytes())?;
    zip.add("_rels/.rels", root_rels.as_bytes())?;
    zip.add("xl/workbook.xml", workbook.as_bytes())?;
    zip.add("xl/_rels/workbook.xml.rels", workbook_rels.as_bytes())?;
    zip.add("xl/styles.xml", styles.as_bytes())?;
    zip.add("xl/worksheets/sheet1.xml", sheet_xml.as_bytes())?;
    Ok(zip.finish())
}

fn styles_xml() -> String {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<numFmts count="3">
<numFmt numFmtId="164" formatCode="0.0"/>
<numFmt numFmtId="165" formatCode="0.00"/>
<numFmt numFmtId="166" formatCode="0.000"/>
</numFmts>
<fonts count="4">
<font><sz val="11"/><name val="Calibri"/><family val="2"/></font>
<font><b/><sz val="11"/><name val="Calibri"/><family val="2"/></font>
<font><b/><sz val="14"/><name val="Calibri"/><family val="2"/></font>
<font><b/><sz val="12"/><name val="Calibri"/><family val="2"/></font>
</fonts>
<fills count="4">
<fill><patternFill patternType="none"/></fill>
<fill><patternFill patternType="gray125"/></fill>
<fill><patternFill patternType="solid"><fgColor rgb="FFD9E2F3"/><bgColor indexed="64"/></patternFill></fill>
<fill><patternFill patternType="solid"><fgColor rgb="FFF2F2F2"/><bgColor indexed="64"/></patternFill></fill>
</fills>
<borders count="2">
<border><left/><right/><top/><bottom/><diagonal/></border>
<border>
<left style="thin"><color rgb="FF808080"/></left>
<right style="thin"><color rgb="FF808080"/></right>
<top style="thin"><color rgb="FF808080"/></top>
<bottom style="thin"><color rgb="FF808080"/></bottom>
<diagonal/>
</border>
</borders>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="13">
<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
<xf numFmtId="0" fontId="2" fillId="0" borderId="0" xfId="0" applyFont="1" applyAlignment="1"><alignment horizontal="center" vertical="center"/></xf>
<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0" applyAlignment="1"><alignment horizontal="left" vertical="center" wrapText="1"/></xf>
<xf numFmtId="0" fontId="3" fillId="3" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="left" vertical="center"/></xf>
<xf numFmtId="0" fontId="1" fillId="2" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center" wrapText="1"/></xf>
<xf numFmtId="0" fontId="0" fillId="0" borderId="1" xfId="0" applyBorder="1" applyAlignment="1"><alignment horizontal="left" vertical="center" wrapText="1"/></xf>
<xf numFmtId="1" fontId="0" fillId="0" borderId="1" xfId="0" applyNumberFormat="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center"/></xf>
<xf numFmtId="1" fontId="0" fillId="0" borderId="1" xfId="0" applyNumberFormat="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center"/></xf>
<xf numFmtId="164" fontId="0" fillId="0" borderId="1" xfId="0" applyNumberFormat="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center"/></xf>
<xf numFmtId="165" fontId="0" fillId="0" borderId="1" xfId="0" applyNumberFormat="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center"/></xf>
<xf numFmtId="166" fontId="0" fillId="0" borderId="1" xfId="0" applyNumberFormat="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center"/></xf>
<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0" applyAlignment="1"><alignment horizontal="right" vertical="center"/></xf>
<xf numFmtId="0" fontId="0" fillId="0" borderId="1" xfId="0" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center"/></xf>
</cellXfs>
<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>
</styleSheet>"#
        .into()
}

// ─── ZIP (stored entries) ───────────────────────────────────────────────────

struct Zip {
    data: Vec<u8>,
    central: Vec<u8>,
    count: u16,
}

impl Zip {
    fn new() -> Self {
        Self {
            data: Vec::new(),
            central: Vec::new(),
            count: 0,
        }
    }

    fn add(&mut self, name: &str, content: &[u8]) -> Result<(), String> {
        if self.count == u16::MAX {
            return Err("too many files in report archive".into());
        }
        if content.len() > u32::MAX as usize || name.len() > u16::MAX as usize {
            return Err("report file is too large".into());
        }
        let crc = crc32(content);
        let size = content.len() as u32;
        let name_bytes = name.as_bytes();
        let offset = self.data.len() as u32;

        // Local file header (stored, UTF-8 names).
        self.data.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        self.data.extend_from_slice(&20u16.to_le_bytes());
        self.data.extend_from_slice(&0x0800u16.to_le_bytes());
        self.data.extend_from_slice(&0u16.to_le_bytes());
        self.data.extend_from_slice(&0u16.to_le_bytes()); // DOS time
        self.data.extend_from_slice(&0x0021u16.to_le_bytes()); // DOS date 1980-01-01
        self.data.extend_from_slice(&crc.to_le_bytes());
        self.data.extend_from_slice(&size.to_le_bytes());
        self.data.extend_from_slice(&size.to_le_bytes());
        self.data
            .extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        self.data.extend_from_slice(&0u16.to_le_bytes());
        self.data.extend_from_slice(name_bytes);
        self.data.extend_from_slice(content);

        // Central directory entry.
        self.central
            .extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        self.central.extend_from_slice(&20u16.to_le_bytes());
        self.central.extend_from_slice(&20u16.to_le_bytes());
        self.central.extend_from_slice(&0x0800u16.to_le_bytes());
        self.central.extend_from_slice(&0u16.to_le_bytes());
        self.central.extend_from_slice(&0u16.to_le_bytes());
        self.central.extend_from_slice(&0x0021u16.to_le_bytes());
        self.central.extend_from_slice(&crc.to_le_bytes());
        self.central.extend_from_slice(&size.to_le_bytes());
        self.central.extend_from_slice(&size.to_le_bytes());
        self.central
            .extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        self.central.extend_from_slice(&0u16.to_le_bytes());
        self.central.extend_from_slice(&0u16.to_le_bytes());
        self.central.extend_from_slice(&0u16.to_le_bytes());
        self.central.extend_from_slice(&0u16.to_le_bytes());
        self.central.extend_from_slice(&0u32.to_le_bytes());
        self.central.extend_from_slice(&offset.to_le_bytes());
        self.central.extend_from_slice(name_bytes);

        self.count += 1;
        Ok(())
    }

    fn finish(mut self) -> Vec<u8> {
        let central_offset = self.data.len() as u32;
        let central_size = self.central.len() as u32;
        self.data.extend_from_slice(&self.central);
        self.data.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        self.data.extend_from_slice(&0u16.to_le_bytes());
        self.data.extend_from_slice(&0u16.to_le_bytes());
        self.data.extend_from_slice(&self.count.to_le_bytes());
        self.data.extend_from_slice(&self.count.to_le_bytes());
        self.data.extend_from_slice(&central_size.to_le_bytes());
        self.data.extend_from_slice(&central_offset.to_le_bytes());
        self.data.extend_from_slice(&0u16.to_le_bytes());
        self.data
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    }

    fn sample_document() -> Document {
        let json = r#"{
            "title": "Test Report",
            "subtitle": "Oil Test Stand",
            "generated_at": "11.11.2026 14:30:00",
            "sheet_name": "Report",
            "sections": [
                {
                    "kind": "matrix",
                    "title": "Particle Size Distribution",
                    "row_header": "Range",
                    "columns": [
                        {"label": "Measurement 1", "subcolumns": ["Before", "After"]},
                        {"label": "Average Values", "subcolumns": ["Before", "After"]}
                    ],
                    "rows": [
                        {"label": "2 µm", "merge_groups": false, "cells": [
                            {"value": 12.0, "format": "int"},
                            {"value": 3.0, "format": "int"},
                            {"value": 7.5, "format": "float1"},
                            {"value": 2.5, "format": "float1"}
                        ]},
                        {"label": "Pressure Drop", "merge_groups": true, "cells": [
                            {"value": 0.12, "format": "float2"},
                            {"value": 0.12, "format": "float2"}
                        ]}
                    ]
                },
                {
                    "kind": "table",
                    "title": "Efficiency (Filtration)",
                    "row_header": "Indicator",
                    "headers": ["E, %"],
                    "rows": [
                        {"label": "2 µm", "cells": [{"value": 99.9, "format": "float1"}]}
                    ]
                }
            ]
        }"#;
        serde_json::from_str(json).expect("sample document")
    }

    #[test]
    fn renders_valid_zip_with_worksheet() {
        let bytes = render(&sample_document()).expect("render");
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        assert!(contains(&bytes, b"xl/worksheets/sheet1.xml"));
        assert!(contains(&bytes, b"xl/styles.xml"));
        assert!(contains(&bytes, "<mergeCell ref=\"B8:C8\"/>".as_bytes()));
        assert!(contains(&bytes, "<mergeCell ref=\"D8:E8\"/>".as_bytes()));
        assert!(contains(&bytes, "<v>12</v>".as_bytes()));
        assert!(contains(&bytes, "Test Report".as_bytes()));
    }

    #[test]
    fn escapes_xml_in_text() {
        let mut document = sample_document();
        document.title = "A & B <C> \"D\"".into();
        let bytes = render(&document).expect("render");
        assert!(contains(&bytes, b"A &amp; B &lt;C&gt; &quot;D&quot;"));
    }

    #[test]
    fn rejects_matrix_with_wrong_cell_count() {
        let mut document = sample_document();
        if let Section::Matrix { rows, .. } = &mut document.sections[0] {
            rows[0].cells.pop();
        }
        assert!(render(&document).is_err());
    }

    #[test]
    fn sheet_name_is_sanitized() {
        assert_eq!(sanitize_sheet_name("a/b:c*d?e[f]g\\h"), "a_b_c_d_e_f_g_h");
        assert_eq!(sanitize_sheet_name("   "), "Report");
        assert_eq!(sanitize_sheet_name(&"x".repeat(50)).len(), 31);
    }
}
