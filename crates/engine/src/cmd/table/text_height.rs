//! The text height of a table's cells: `table.textheight`, and the Text height row the
//! Properties palette shows for tables (`properties.set` `textHeight`).
//!
//! A table read from a file gives each cell a text height of its own (DXF 140 in the cell
//! record), which its table style no longer decides: changing the style leaves such a table as it
//! was. This sets or clears the cells' own height, and makes rows tall enough for the new text
//! (rows only grow, so a table laid out in another program keeps its rows when the text shrinks).

use std::ops::Range;

use cadcraft_doc::{Table, TableStyle};
use serde_json::{Value, json};

use super::{MAX_COLS, MAX_ROWS, edit, table_handle, usize_param};
use crate::cmd::bad;
use crate::properties::LINE_PITCH;
use crate::{Result, Session};

const ID: &str = "table.textheight";

/// How much the table scales its style (SCALE changes the table's text height and every cell
/// style height follows), as the table is drawn.
fn style_scale(st: &TableStyle, t: &Table) -> f64 {
    let k = t.text_height / st.text_height;
    if k.is_finite() && k > 0.0 { k } else { 1.0 }
}

/// The text height cell (`row`, `col`) is drawn with: its own, else its cell style's, scaled.
pub(crate) fn drawn_height(st: &TableStyle, t: &Table, row: usize, col: usize) -> f64 {
    let k = style_scale(st, t);
    let own = t.cells.get(row).and_then(|r| r.get(col)).and_then(|c| c.text_height).filter(|h| h.is_finite() && *h > 0.0);
    own.map_or_else(|| st.cell_style(t.cell_style_name(row, col)).text_height * k, |h| h * k)
}

/// The distinct text heights the table's cells are drawn with (cells inside a merge left out).
pub(crate) fn drawn_heights(st: &TableStyle, t: &Table) -> Vec<f64> {
    let covered = cadcraft_render::table_covered(t);
    let mut out: Vec<f64> = Vec::new();
    for r in 0..t.cells.len().min(MAX_ROWS) {
        for c in 0..t.cells.get(r).map_or(0, Vec::len).min(MAX_COLS) {
            if covered.get(r).and_then(|v| v.get(c)).copied().unwrap_or(false) {
                continue;
            }
            let h = drawn_height(st, t, r, c);
            if !out.iter().any(|o| (o - h).abs() <= 1e-9 * h.abs().max(1.0)) {
                out.push(h);
            }
        }
    }
    out
}

/// Give the cells in `rows` × `cols` the text height `height` as drawn (`None`: their cell
/// style's again), and grow the rows their text no longer fits in. Returns how many cells changed.
pub(crate) fn set_text_height(t: &mut Table, st: &TableStyle, height: Option<f64>, rows: Range<usize>, cols: Range<usize>) -> usize {
    let k = style_scale(st, t);
    let covered = cadcraft_render::table_covered(t);
    let mut changed = 0;
    for r in rows.clone() {
        for c in cols.clone() {
            if covered.get(r).and_then(|v| v.get(c)).copied().unwrap_or(false) {
                continue;
            }
            let Some(cell) = t.cells.get_mut(r).and_then(|row| row.get_mut(c)) else { continue };
            cell.text_height = height.map(|h| h / k);
            changed += 1;
        }
    }
    if height.is_some() {
        grow_rows(t, st, rows, cols);
    }
    changed
}

/// Make each row in `rows` tall enough for the text of its cells in `cols`: the text's lines and
/// the cell style's top and bottom margins. A merge spanning rows grows its last row.
fn grow_rows(t: &mut Table, st: &TableStyle, rows: Range<usize>, cols: Range<usize>) {
    let k = style_scale(st, t);
    let covered = cadcraft_render::table_covered(t);
    for r in rows {
        for c in cols.clone() {
            if covered.get(r).and_then(|v| v.get(c)).copied().unwrap_or(false) {
                continue;
            }
            let Some(cell) = t.cells.get(r).and_then(|row| row.get(c)) else { continue };
            let h = drawn_height(st, t, r, c);
            // The text's lines, counted as a float (a cell has a few; the count stays exact).
            let lines = cell.text.replace("\\P", "\n").lines().fold(0.0_f64, |n, _| n + 1.0).max(1.0);
            let margin = st.cell_style(t.cell_style_name(r, c)).margin_v * k;
            let need = h + (lines - 1.0) * h * LINE_PITCH + 2.0 * margin.max(0.0);
            let span = cell.merged.map_or(1, |(rs, _)| (rs as usize).max(1));
            let last = (r + span).min(t.row_heights.len());
            if last <= r || !need.is_finite() {
                continue;
            }
            let have: f64 = t.row_heights[r..last].iter().filter(|v| v.is_finite()).sum();
            if need > have
                && let Some(rh) = t.row_heights.get_mut(last - 1)
            {
                *rh += need - have;
            }
        }
    }
}

/// `table.textheight`: `{handle?, height | reset, row?, col?, rows?, cols?}`. No `row`: every
/// row; no `col`: every column; `rows`/`cols` extend the range from `row`/`col` (default 1).
pub(super) fn run_textheight(s: &mut Session, p: &Value) -> Result<Value> {
    let reset = p.get("reset").and_then(Value::as_bool).unwrap_or(false);
    let height = match p.get("height") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_f64().filter(|h| h.is_finite() && *h > 0.0).ok_or_else(|| bad(ID, "`height` must be a positive number"))?),
    };
    if height.is_none() && !reset {
        return Err(bad(ID, "give `height` (a positive number) or `reset: true`"));
    }
    if height.is_some() && reset {
        return Err(bad(ID, "give `height` or `reset`, not both"));
    }
    let h = table_handle(s, p, ID)?;
    let st = match s.doc()?.entity(h).map(|e| &e.kind) {
        Some(cadcraft_doc::EntityKind::Table(t)) => cadcraft_render::table_style_of(s.doc()?, t),
        _ => return Err(bad(ID, "object is not a table")),
    };
    let mut changed = 0;
    let r = edit(s, p, ID, |t| {
        let range = |start: Option<usize>, count: Option<usize>, n: usize, what: &str| -> std::result::Result<Range<usize>, String> {
            match start {
                None => Ok(0..n),
                Some(i) if i >= n => Err(format!("{what} {i} is outside the table ({n} {what}s)")),
                Some(i) => Ok(i..i.saturating_add(count.unwrap_or(1).max(1)).min(n)),
            }
        };
        let rows = range(usize_param(p, "row"), usize_param(p, "rows"), t.cells.len(), "row")?;
        let cols = range(usize_param(p, "col"), usize_param(p, "cols"), t.col_widths.len(), "column")?;
        changed = set_text_height(t, &st, height, rows, cols);
        Ok(())
    })?;
    Ok(json!({ "handle": r["handle"], "cells": changed }))
}

#[cfg(test)]
mod tests {
    use cadcraft_doc::{EntityKind, Handle, Table};
    use serde_json::json;

    use crate::Session;

    fn table(s: &Session, h: &str) -> Table {
        match &s.doc().unwrap().entity(Handle::parse_hex(h).unwrap()).unwrap().kind {
            EntityKind::Table(t) => t.clone(),
            _ => panic!("not a table"),
        }
    }

    /// A table as another program writes it: every cell with a text height of its own.
    fn imported(s: &mut Session) -> String {
        let r = s.execute("table", &json!({ "at": [0, 0], "rows": 2, "cols": 2, "cells": [["a", "b"], ["c", "d"]] })).unwrap();
        let h = r["handle"].as_str().unwrap().to_string();
        let own_heights = |e: &mut cadcraft_doc::Entity| {
            if let EntityKind::Table(t) = &mut e.kind {
                for c in t.cells.iter_mut().flatten() {
                    c.text_height = Some(0.1);
                }
            }
        };
        s.doc_mut().unwrap().modify_entity(Handle::parse_hex(&h).unwrap(), own_heights).unwrap();
        h
    }

    fn heights(s: &Session, h: &str) -> Vec<f64> {
        let t = table(s, h);
        let st = cadcraft_render::table_style_of(s.doc().unwrap(), &t);
        super::drawn_heights(&st, &t)
    }

    #[test]
    fn an_imported_tables_cells_take_the_new_height_and_rows_grow() {
        let mut s = Session::new();
        let h = imported(&mut s);
        let before = heights(&s, &h);
        let rows_before = table(&s, &h).row_heights;
        s.execute("table.textheight", &json!({ "handle": h, "height": 1.0 })).unwrap();
        assert_eq!(heights(&s, &h), [1.0], "every cell is drawn at the new height");
        let rows_after = table(&s, &h).row_heights;
        assert!(rows_after.iter().zip(&rows_before).all(|(a, b)| a > b), "rows grow to fit: {rows_before:?} → {rows_after:?}");

        s.execute("undo", &json!({})).unwrap();
        assert_eq!(heights(&s, &h), before, "one undo step");
    }

    #[test]
    fn one_row_changes_alone_and_reset_goes_back_to_the_style() {
        let mut s = Session::new();
        let h = imported(&mut s);
        s.execute("table.textheight", &json!({ "handle": h, "row": 0, "height": 0.4 })).unwrap();
        let t = table(&s, &h);
        assert!(t.cells[0].iter().all(|c| c.text_height.is_some_and(|x| x > 0.1)));
        assert!(t.cells[1].iter().all(|c| c.text_height == Some(0.1)), "the other row is left as it was");

        s.execute("table.textheight", &json!({ "handle": h, "reset": true })).unwrap();
        assert!(table(&s, &h).cells.iter().flatten().all(|c| c.text_height.is_none()));
    }

    #[test]
    fn bad_calls_are_refused_and_change_nothing() {
        let mut s = Session::new();
        let h = imported(&mut s);
        let before = table(&s, &h);
        for p in [
            json!({ "handle": h }),
            json!({ "handle": h, "height": 0 }),
            json!({ "handle": h, "height": -2 }),
            json!({ "handle": h, "height": 1, "reset": true }),
            json!({ "handle": h, "height": 1, "row": 99 }),
        ] {
            assert!(s.execute("table.textheight", &p).is_err(), "{p}");
        }
        assert_eq!(table(&s, &h), before);
    }

    #[test]
    fn properties_set_and_describe_change_a_tables_text_height() {
        let mut s = Session::new();
        let h = imported(&mut s);
        let hh = Handle::parse_hex(&h).unwrap();
        let row = |s: &Session| {
            let d = crate::properties::describe(s.doc().unwrap(), &[hh], None);
            d.groups.iter().flat_map(|g| g.rows.clone()).find(|r| r.key == "textHeight").expect("a Text height row for tables")
        };
        assert!(row(&s).editable);
        let r = s.execute("properties.set", &json!({ "handles": [h], "textHeight": 0.75 })).unwrap();
        assert!(!r["ignored"].as_array().unwrap().iter().any(|k| k == "textHeight"), "{r}");
        assert_eq!(heights(&s, &h), [0.75]);
        assert_eq!(row(&s).value, json!(0.75));
    }
}
