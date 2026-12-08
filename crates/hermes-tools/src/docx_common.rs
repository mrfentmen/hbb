//! Shared helpers: paragraph iteration and run-preserving text replacement.
//!
//! Ported from `skills/productivity/microsoft-office/scripts/docx_common.py`
//! (92 LOC) @ a6d60ed. Upstream behavior is pinned by
//! `skills/productivity/microsoft-office/tests/test_docx_skill.py`
//! (`TestTemplate::test_fill_everywhere_non_ascii`,
//! `TestTemplate::test_strict_fails_on_unfilled`,
//! `TestEdit::test_replace_preserves_formatting`, and the nested-table /
//! header-variant text test). Callers are `docx_template.py` (fill every
//! paragraph), `docx_edit.py` (`replace`, `normalize` iteration,
//! `--body-only`), `docx_comments.py` (`iter_part_roots`, anchored search),
//! and `docx_revisions.py` (`iter_part_roots`).
//!
//! The model mirrors exactly the `python-docx` attributes upstream touches:
//! a document has body paragraphs/tables plus sections, each section
//! holding the six header/footer slots in upstream order (header, footer,
//! first-page header/footer, even-page header/footer). Tables recurse
//! through rows, cells, cell paragraphs, then nested tables. No Office
//! library is used and no new dependency is added, so there is no executor
//! seam: all paths are real over this model, and the XML/zip layer (owned
//! by the later `docx_read`/`create`/`edit` rows) reuses
//! [`replace_in_runs`] for its `<w:t>` run texts.
//!
//! DOCUMENTED DIVERGENCES from the Python helpers:
//! - Cross-run collapse is capped at [`MAX_COLLAPSE_STEPS`] iterations per
//!   paragraph. Upstream loops `while old in para.text`, hanging when the
//!   replacement itself contains the needle (e.g. find `a`, replace `aa`).
//! - `iter_part_roots` dedups by `id(part._element)`; here parts are names
//!   so [`dedup_part_names`] dedups by string equality, body first, order
//!   preserved. Same observable when parts are distinct files.
//! - Byte offsets back the run mapping, sliced only at `find`-produced
//!   char boundaries, so non-ASCII text matches Python `str` semantics.

/// Fail-closed hang guard for the cross-run collapse loop.
pub const MAX_COLLAPSE_STEPS: usize = 10_000;

/// One paragraph: ordered run texts. Formatting lives in the run index,
/// so replacing inside one run preserves it fully, and a cross-run match
/// lands the replacement in the run where the match starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Paragraph {
    pub runs: Vec<String>,
}

/// One table cell: its paragraphs, then its nested tables.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cell {
    pub paragraphs: Vec<Paragraph>,
    pub tables: Vec<Table>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table {
    pub rows: Vec<Row>,
}

/// Anything with paragraphs followed by tables (body or header/footer).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Container {
    pub paragraphs: Vec<Paragraph>,
    pub tables: Vec<Table>,
}

/// The six header/footer slots in upstream iteration order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Section {
    pub header: Option<Container>,
    pub footer: Option<Container>,
    pub first_page_header: Option<Container>,
    pub first_page_footer: Option<Container>,
    pub even_page_header: Option<Container>,
    pub even_page_footer: Option<Container>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    pub body: Container,
    pub sections: Vec<Section>,
}

impl Paragraph {
    pub fn new(text: &str) -> Self {
        Self {
            runs: vec![text.to_string()],
        }
    }

    pub fn with_runs(runs: Vec<String>) -> Self {
        Self { runs }
    }

    /// Concatenated paragraph text (`para.text` upstream).
    pub fn text(&self) -> String {
        self.runs.concat()
    }

    /// Upstream `replace_in_paragraph`: within-run replacements first,
    /// then cross-run occurrences collapsed into the starting run.
    /// Returns the number of replacements made.
    pub fn replace(&mut self, old: &str, new: &str) -> usize {
        replace_in_runs(&mut self.runs, old, new)
    }
}

impl Container {
    pub fn with_paragraphs(paragraphs: Vec<Paragraph>) -> Self {
        Self {
            paragraphs,
            tables: Vec::new(),
        }
    }
}

/// Replace `old` with `new` across run texts with upstream strategy.
/// Within-run occurrences first (formatting fully preserved), then
/// cross-run matches collapsed so the replacement lands in the run where
/// the match starts and matched slices are cut from the other runs.
/// Returns the number of replacements made.
pub fn replace_in_runs(runs: &mut [String], old: &str, new: &str) -> usize {
    if old.is_empty() {
        return 0;
    }
    if !runs.concat().contains(old) {
        return 0;
    }
    let mut count = 0usize;
    // Pass 1: within-run replacements.
    for run in runs.iter_mut() {
        if run.contains(old) {
            count += run.matches(old).count();
            *run = run.replace(old, new);
        }
    }
    // Pass 2: cross-run occurrences.
    let mut steps = 0usize;
    loop {
        let joined = runs.concat();
        let Some(start) = joined.find(old) else {
            break;
        };
        if steps >= MAX_COLLAPSE_STEPS {
            break;
        }
        steps += 1;
        let end = start + old.len();
        // Byte offsets into the concatenation; each run boundary is a
        // char boundary and `start`/`end` come from `find`, so every
        // cut below is a char boundary inside its run.
        let mut spans: Vec<(usize, usize, usize)> = Vec::new();
        let mut pos = 0usize;
        for (i, run) in runs.iter().enumerate() {
            let run_start = pos;
            let run_end = pos + run.len();
            pos = run_end;
            if run_end > start && run_start < end {
                spans.push((i, start.max(run_start) - run_start, end.min(run_end) - run_start));
            }
        }
        let Some(&(first, _, _)) = spans.first() else {
            break;
        };
        for (idx, cut_start, cut_end) in spans {
            let text = std::mem::take(&mut runs[idx]);
            debug_assert!(text.is_char_boundary(cut_start) && text.is_char_boundary(cut_end));
            if idx == first {
                let mut rebuilt =
                    String::with_capacity(text.len() + new.len());
                rebuilt.push_str(&text[..cut_start]);
                rebuilt.push_str(new);
                rebuilt.push_str(&text[cut_end..]);
                runs[idx] = rebuilt;
            } else {
                let mut rebuilt = String::with_capacity(text.len());
                rebuilt.push_str(&text[..cut_start]);
                rebuilt.push_str(&text[cut_end..]);
                runs[idx] = rebuilt;
            }
        }
        count += 1;
    }
    count
}

fn collect_refs<'a>(container: &'a Container, out: &mut Vec<&'a Paragraph>) {
    out.extend(container.paragraphs.iter());
    for table in &container.tables {
        collect_table_refs(table, out);
    }
}

fn collect_table_refs<'a>(table: &'a Table, out: &mut Vec<&'a Paragraph>) {
    for row in &table.rows {
        for cell in &row.cells {
            out.extend(cell.paragraphs.iter());
            for nested in &cell.tables {
                collect_table_refs(nested, out);
            }
        }
    }
}

fn for_each_in_container_mut(container: &mut Container, f: &mut impl FnMut(&mut Paragraph)) {
    for para in &mut container.paragraphs {
        f(para);
    }
    for table in &mut container.tables {
        for_each_in_table_mut(table, f);
    }
}

fn for_each_in_table_mut(table: &mut Table, f: &mut impl FnMut(&mut Paragraph)) {
    for row in &mut table.rows {
        for cell in &mut row.cells {
            for para in &mut cell.paragraphs {
                f(para);
            }
            for nested in &mut cell.tables {
                for_each_in_table_mut(nested, f);
            }
        }
    }
}

fn section_parts(section: &Section) -> [&Option<Container>; 6] {
    [
        &section.header,
        &section.footer,
        &section.first_page_header,
        &section.first_page_footer,
        &section.even_page_header,
        &section.even_page_footer,
    ]
}

fn section_parts_mut(section: &mut Section) -> [&mut Option<Container>; 6] {
    [
        &mut section.header,
        &mut section.footer,
        &mut section.first_page_header,
        &mut section.first_page_footer,
        &mut section.even_page_header,
        &mut section.even_page_footer,
    ]
}

/// Upstream `iter_all_paragraphs`: body paragraphs, then body tables
/// (recursively), then each section's six header/footer slots in order.
/// Set `include_headers_footers` false for `--body-only` replace.
pub fn iter_all_paragraphs(doc: &Document, include_headers_footers: bool) -> Vec<&Paragraph> {
    let mut out = Vec::new();
    collect_refs(&doc.body, &mut out);
    if include_headers_footers {
        for section in &doc.sections {
            for part in section_parts(section) {
                if let Some(container) = part {
                    collect_refs(container, &mut out);
                }
            }
        }
    }
    out
}

/// Mutable twin used by [`replace_everywhere`]; order matches
/// [`iter_all_paragraphs`].
pub fn for_each_paragraph_mut(
    doc: &mut Document,
    include_headers_footers: bool,
    mut f: impl FnMut(&mut Paragraph),
) {
    for_each_in_container_mut(&mut doc.body, &mut f);
    if include_headers_footers {
        for section in &mut doc.sections {
            for part in section_parts_mut(section) {
                if let Some(container) = part {
                    for_each_in_container_mut(container, &mut f);
                }
            }
        }
    }
}

/// Upstream `docx_edit.replace` / `docx_template` fill loop: replace
/// everywhere and return the total count.
pub fn replace_everywhere(
    doc: &mut Document,
    old: &str,
    new: &str,
    include_headers_footers: bool,
) -> usize {
    if old.is_empty() {
        return 0;
    }
    let mut total = 0usize;
    for_each_paragraph_mut(doc, include_headers_footers, |para| {
        total += para.replace(old, new);
    });
    total
}

/// Paragraph count in upstream iteration order.
pub fn paragraph_count(doc: &Document, include_headers_footers: bool) -> usize {
    iter_all_paragraphs(doc, include_headers_footers).len()
}

/// Paragraph texts in upstream iteration order.
pub fn all_texts(doc: &Document, include_headers_footers: bool) -> Vec<String> {
    iter_all_paragraphs(doc, include_headers_footers)
        .into_iter()
        .map(|para| para.text())
        .collect()
}

/// Rust twin of `iter_part_roots` dedup: body part first, then each
/// header/footer part name once, order preserved, body duplicates skipped.
/// Callers pass only the `Some` slot names in upstream slot order.
pub fn dedup_part_names(body: &str, parts: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(parts.len() + 1);
    out.push(body.to_string());
    for part in parts {
        if part.as_str() == body {
            continue;
        }
        if !out.iter().any(|seen| seen == part) {
            out.push(part.clone());
        }
    }
    out
}
