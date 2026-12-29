//! TRIM and EXTEND options (#397): Quick and Standard modes (TRIMEXTENDMODE), cuTting/Boundary
//! edges, Fence, Crossing, Edge (EDGEMODE), Project (PROJMODE), eRase and Undo, and the JSON
//! forms' `fence`, `crossing`, `edgeMode` and `mode`.

use cadcraft_engine::doc::EntityKind;
use cadcraft_engine::doc::geom::Vec2;
use cadcraft_engine::{Input, Session};
use serde_json::json;

#[test]
fn large_crossing_tracks_previous_cuts_and_preserves_undo() {
    let mut s = session(&["5,-1 5,40"]);
    for y in 0..32 {
        s.cmdline(&format!("LINE 0,{y} 10,{y}")).unwrap();
        s.cmdline("").unwrap();
    }
    let before = lines(&s);
    s.execute("trim", &json!({"crossing":[[1,-1],[3,32]],"mode":"quick"})).unwrap();
    let result = lines(&s);
    assert_eq!(result.len(), before.len());
    assert!(result.iter().all(|line| line.0.0 == 5.0));
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(lines(&s), before);
}

type Seg = ((f64, f64), (f64, f64));

fn r(v: f64) -> f64 {
    (v * 1e6).round() / 1e6 + 0.0
}

/// Every line with its ends in a fixed order (rounded), sorted.
fn lines(s: &Session) -> Vec<Seg> {
    let mut v: Vec<Seg> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| if let EntityKind::Line(l) = &e.kind { Some(((r(l.a.x), r(l.a.y)), (r(l.b.x), r(l.b.y)))) } else { None })
        .map(|(a, b)| if (a.0, a.1) <= (b.0, b.1) { (a, b) } else { (b, a) })
        .collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v
}

fn session(ls: &[&str]) -> Session {
    let mut s = Session::new();
    for l in ls {
        s.cmdline(&format!("LINE {l}")).unwrap();
        s.cmdline("").unwrap();
    }
    s
}

/// Two vertical edges at x = 0 and x = 10, crossed by horizontal lines at y = 0 and y = 2.
fn ladder() -> Session {
    session(&["0,-5 0,5", "10,-5 10,5", "-5,0 15,0", "-5,2 15,2"])
}

const EDGES: [Seg; 2] = [((0.0, -5.0), (0.0, 5.0)), ((10.0, -5.0), (10.0, 5.0))];

fn with_edges(more: &[Seg]) -> Vec<Seg> {
    let mut v: Vec<Seg> = EDGES.iter().chain(more).copied().collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v
}

fn header(s: &Session, name: &str) -> i64 {
    s.doc().unwrap().header.i64(name, -1)
}

#[test]
fn quick_mode_trims_to_all_objects_and_erases_an_object_with_no_edge() {
    let mut s = ladder();
    s.cmdline("LINE 20,20 25,20").unwrap();
    s.cmdline("").unwrap();
    s.script("TRIM 5,0 22,20\n\n").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(lines(&s), with_edges(&[((-5.0, 0.0), (0.0, 0.0)), ((-5.0, 2.0), (15.0, 2.0)), ((10.0, 0.0), (15.0, 0.0))]));
}

#[test]
fn standard_mode_uses_the_selected_cutting_edges() {
    let mut s = ladder();
    // Mode Standard, cutting edge: the line at x = 0 only.
    s.script("TRIM O S 0,4\n\n5,0\n\n").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(header(&s, "TRIMEXTENDMODE"), 0);
    assert_eq!(lines(&s), with_edges(&[((-5.0, 0.0), (0.0, 0.0)), ((-5.0, 2.0), (15.0, 2.0))]));
    // Standard mode is remembered: the next TRIM starts by asking for the edges; Enter selects
    // all, and an object no edge crosses is kept.
    s.cmdline("LINE 20,20 25,20").unwrap();
    s.cmdline("").unwrap();
    s.script("TRIM\n\n22,20\n\n").unwrap();
    assert!(lines(&s).contains(&((20.0, 20.0), (25.0, 20.0))));
}

#[test]
fn cutting_edges_option_in_quick_mode() {
    let mut s = ladder();
    s.script("TRIM T 10,4\n\n5,2\n\n").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(header(&s, "TRIMEXTENDMODE"), -1, "cuTting edges leaves the mode alone");
    assert_eq!(lines(&s), with_edges(&[((-5.0, 0.0), (15.0, 0.0)), ((10.0, 2.0), (15.0, 2.0))]));
}

#[test]
fn fence_trims_every_crossed_object() {
    let mut s = ladder();
    s.script("TRIM F 5,-1 5,3\n\n\n").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(
        lines(&s),
        with_edges(&[((-5.0, 0.0), (0.0, 0.0)), ((-5.0, 2.0), (0.0, 2.0)), ((10.0, 0.0), (15.0, 0.0)), ((10.0, 2.0), (15.0, 2.0))])
    );
}

#[test]
fn fence_crossing_one_line_twice_trims_both_parts() {
    let mut s = ladder();
    // A fence round the top crosses y = 2 left of x = 0 and right of x = 10.
    s.script("TRIM F -3,1 -3,6 13,6 13,1\n\n\n").unwrap();
    assert_eq!(lines(&s), with_edges(&[((-5.0, 0.0), (15.0, 0.0)), ((0.0, 2.0), (10.0, 2.0))]));
}

#[test]
fn crossing_window_trims_what_it_touches() {
    let mut s = ladder();
    s.script("TRIM C 4,-1 6,1\n\n").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(lines(&s), with_edges(&[((-5.0, 0.0), (0.0, 0.0)), ((-5.0, 2.0), (15.0, 2.0)), ((10.0, 0.0), (15.0, 0.0))]));
}

#[test]
fn a_crossing_window_pick_stays_before_a_cut_near_the_end() {
    // The edge crosses the line 1e-4 from its start, nearer than the window's tolerance (2e-3):
    // the pick nearest the first corner is before the cut, so the short piece goes.
    let mut s = Session::new();
    s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap();
    let r = s.execute("line", &json!({ "points": [[0.0001, -0.5], [0.0001, 0.5]] })).unwrap();
    let edge = r.get("handle").unwrap_or(&r["handles"][0]).as_str().unwrap().to_string();
    s.execute("trim", &json!({ "crossing": [[-1, -1], [1, 1]], "edges": [edge], "mode": "standard" })).unwrap();
    assert_eq!(lines(&s), vec![((0.0001, -0.5), (0.0001, 0.5)), ((0.0001, 0.0), (10.0, 0.0))]);
}

#[test]
fn a_pick_in_empty_space_starts_a_fence_in_quick_mode_and_a_window_in_standard_mode() {
    // #1594: Quick mode's two-point fence trims what it crosses and returns to the first prompt.
    for cmd in ["TRIM", "EXTEND"] {
        let mut s = ladder();
        s.cmdline(cmd).unwrap();
        s.cmdline("4,-4").unwrap();
        assert!(s.prompt_text().contains("Specify next fence point"), "{cmd}: {}", s.prompt_text());
    }
    let mut s = ladder();
    s.script("TRIM 4,-4 6,1\n").unwrap();
    assert!(s.prompt_text().contains("Select object to trim"), "{}", s.prompt_text());
    s.cmdline("").unwrap();
    assert_eq!(lines(&s), with_edges(&[((-5.0, 0.0), (0.0, 0.0)), ((-5.0, 2.0), (15.0, 2.0)), ((10.0, 0.0), (15.0, 0.0))]));
    // EXTEND's fence extends both lines it crosses to the boundary at x = 10.
    let mut s = session(&["10,-5 10,5", "0,0 4,0", "0,2 4,2"]);
    s.script("EXTEND 3,-1 3,3\n").unwrap();
    assert!(s.prompt_text().contains("Select object to extend"), "{}", s.prompt_text());
    s.cmdline("").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(lines(&s), vec![((0.0, 0.0), (10.0, 0.0)), ((0.0, 2.0), (10.0, 2.0)), ((10.0, -5.0), (10.0, 5.0))]);
    // Standard mode keeps the crossing window.
    let mut s = ladder();
    s.script("TRIM O S\n\n4,-4\n").unwrap();
    assert!(s.prompt_text().contains("Specify opposite corner"), "{}", s.prompt_text());
}

#[test]
fn edge_extend_trims_to_an_implied_edge() {
    // A short cutting edge at x = 5 that doesn't reach y = 0.
    let ls = ["5,3 5,4", "-5,0 15,0"];
    let mut s = session(&ls);
    s.script("TRIM O S 5,3.5\n\n8,0\n\n").unwrap();
    assert_eq!(lines(&s), vec![((-5.0, 0.0), (15.0, 0.0)), ((5.0, 3.0), (5.0, 4.0))], "no implied edge: nothing to trim");
    let mut s = session(&ls);
    s.script("TRIM O S 5,3.5\n\nE E 8,0\n\n").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(header(&s, "EDGEMODE"), 1);
    assert_eq!(lines(&s), vec![((-5.0, 0.0), (5.0, 0.0)), ((5.0, 3.0), (5.0, 4.0))]);
    // EXTEND to an implied edge.
    let mut s = session(&["5,3 5,4", "0,0 2,0"]);
    s.script("EXTEND O S 5,3.5\n\nE E 1.8,0\n\n").unwrap();
    assert_eq!(lines(&s), vec![((0.0, 0.0), (5.0, 0.0)), ((5.0, 3.0), (5.0, 4.0))]);
}

#[test]
fn erase_undo_and_project() {
    let mut s = ladder();
    s.script("TRIM R 5,2\n\nP V\n\n").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(lines(&s), with_edges(&[((-5.0, 0.0), (15.0, 0.0))]));
    assert_eq!(header(&s, "PROJMODE"), 2);
    // Undo takes back the last trim only, then the erase.
    let mut s = ladder();
    s.script("TRIM 5,0 5,2 U\n\n").unwrap();
    assert_eq!(lines(&s), with_edges(&[((-5.0, 0.0), (0.0, 0.0)), ((-5.0, 2.0), (15.0, 2.0)), ((10.0, 0.0), (15.0, 0.0))]));
    s.script("TRIM R 10,4\n\nU U\n\n").unwrap();
    assert_eq!(lines(&s).len(), 5);
    // The whole TRIM is one undo step.
    s.script("TRIM 5,2 F 5,-1 5,1\n\n\n").unwrap();
    s.undo().unwrap();
    assert_eq!(lines(&s).len(), 5);
}

#[test]
fn extend_fence_and_crossing() {
    let mut s = session(&["10,-5 10,5", "0,0 4,0", "0,2 4,2"]);
    s.script("EXTEND F 3,-1 3,3\n\n\n").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(lines(&s), vec![((0.0, 0.0), (10.0, 0.0)), ((0.0, 2.0), (10.0, 2.0)), ((10.0, -5.0), (10.0, 5.0))]);
    let mut s = session(&["10,-5 10,5", "0,0 4,0", "0,2 4,2"]);
    s.script("EXTEND C 3,-1 5,1\n\n").unwrap();
    assert_eq!(lines(&s), vec![((0.0, 0.0), (10.0, 0.0)), ((0.0, 2.0), (4.0, 2.0)), ((10.0, -5.0), (10.0, 5.0))]);
}

/// Shift held while the mouse picks swaps TRIM and EXTEND for that pick, as the prompt says
/// ("shift-select to extend"); a point typed with Shift held is an ordinary pick.
#[test]
fn indexed_trim_still_finds_a_distant_extension_boundary() {
    let mut s = session(&["10,-5 10,5", "0,0 4,0"]);
    for y in 100..370 {
        s.execute("line", &json!({"points":[[0,y],[10,y]]})).unwrap();
    }
    s.cmdline("TRIM").unwrap();
    s.shift_down = true;
    s.input(Input::Point(Vec2::new(3.0, 0.0))).unwrap();
    assert!(lines(&s).contains(&((0.0, 0.0), (10.0, 0.0))));
}

#[test]
fn shift_crossing_extends_instead_of_erasing_a_short_line() {
    let mut s = session(&["10,-5 10,5", "0,0 4,0"]);
    s.cmdline("TRIM").unwrap();
    s.input(Input::Keyword("Crossing".into())).unwrap();
    s.input(Input::Point(Vec2::new(3.5, 1.0))).unwrap();
    s.shift_down = true;
    s.input(Input::Point(Vec2::new(2.5, -1.0))).unwrap();
    assert_eq!(lines(&s), vec![((0.0, 0.0), (10.0, 0.0)), ((10.0, -5.0), (10.0, 5.0))]);
}

#[test]
fn shift_pick_swaps_trim_and_extend() {
    let edge = ((10.0, -5.0), (10.0, 5.0));
    // TRIM: a Shift-pick extends the line to the edge.
    let mut s = session(&["10,-5 10,5", "0,0 4,0"]);
    s.cmdline("TRIM").unwrap();
    s.shift_down = true;
    s.input(Input::Point(Vec2::new(3.0, 0.0))).unwrap();
    s.shift_down = false;
    assert_eq!(lines(&s), vec![((0.0, 0.0), (10.0, 0.0)), edge]);
    s.input(Input::Enter).unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    // EXTEND: a Shift-pick trims the part past the boundary.
    let mut s = session(&["10,-5 10,5", "0,0 14,0"]);
    s.cmdline("EXTEND").unwrap();
    s.shift_down = true;
    s.input(Input::Point(Vec2::new(12.0, 0.0))).unwrap();
    assert_eq!(lines(&s), vec![((0.0, 0.0), (10.0, 0.0)), edge]);
    // A typed point is not a Shift-pick: with Shift still held, TRIM trims.
    let mut s = session(&["10,-5 10,5", "0,0 14,0"]);
    s.shift_down = true;
    s.script("TRIM 12,0\n\n").unwrap();
    assert_eq!(lines(&s), vec![((0.0, 0.0), (10.0, 0.0)), edge]);
    // Nor is a point a LISP routine gives.
    let mut s = session(&["10,-5 10,5", "0,0 14,0"]);
    s.shift_down = true;
    s.cmdline("(command \"TRIM\" '(12.0 0.0) \"\")").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(lines(&s), vec![((0.0, 0.0), (10.0, 0.0)), edge]);
}

#[test]
fn json_forms_take_fence_crossing_edge_mode_and_mode() {
    let mut s = ladder();
    let r = s.execute("trim", &json!({ "fence": [[5, -1], [5, 3]] })).unwrap();
    assert_eq!(r["trimmed"], 2);
    assert_eq!(lines(&s).len(), 6);

    let mut s = ladder();
    let r = s.execute("trim", &json!({ "crossing": [[4, -1], [6, 1]] })).unwrap();
    assert_eq!(r["trimmed"], 1);

    let mut s = session(&["5,3 5,4", "-5,0 15,0"]);
    let h = s.doc().unwrap().model.last().unwrap().handle.hex();
    assert!(s.execute("trim", &json!({ "handle": h, "pick": [8, 0] })).is_err());
    s.execute("trim", &json!({ "handle": h, "pick": [8, 0], "edgeMode": "extend" })).unwrap();
    assert_eq!(lines(&s), vec![((-5.0, 0.0), (5.0, 0.0)), ((5.0, 3.0), (5.0, 4.0))]);

    let mut s = session(&["20,20 25,20"]);
    let h = s.doc().unwrap().model.last().unwrap().handle.hex();
    let r = s.execute("trim", &json!({ "handle": h, "pick": [22, 20], "mode": "quick" })).unwrap();
    assert_eq!(r["handles"], json!([]));
    assert!(lines(&s).is_empty());

    let mut s = ladder();
    assert!(s.execute("trim", &json!({ "fence": [[5, -1]] })).is_err());
    assert!(s.execute("trim", &json!({ "crossing": [[5, -1], [1, 1], [2, 2]] })).is_err());
    assert!(s.execute("trim", &json!({ "fence": [[5, -1], [5, 3]], "edgeMode": "sideways" })).is_err());
    assert!(s.execute("trim", &json!({ "fence": [[5, -1], [5, 3]], "mode": 3 })).is_err());
    assert_eq!(lines(&s).len(), 4);

    let mut s = session(&["10,-5 10,5", "0,0 4,0"]);
    let r = s.execute("extend", &json!({ "fence": [[3, -1], [3, 1]] })).unwrap();
    assert_eq!(r["extended"], 1);
    assert_eq!(lines(&s), vec![((0.0, 0.0), (10.0, 0.0)), ((10.0, -5.0), (10.0, 5.0))]);
}

#[test]
fn mixed_crossing_splits_polylines_and_trims_circles_without_stale_edges() {
    let mut s = session(&["-1,-5 -1,170", "1,-5 1,170"]);
    for n in 0..20 {
        let y = n * 8;
        if n % 2 == 0 {
            s.execute("circle", &json!({"center":[0,y],"radius":3})).unwrap();
        } else {
            s.execute("pline", &json!({"vertices":[[-3,y],[0,y],[3,y]]})).unwrap();
        }
    }
    let out = s.execute("trim", &json!({"crossing":[[-0.5,-4],[0.5,168]],"mode":"quick"})).unwrap();
    assert_eq!(out["trimmed"], 20);
    let model = &s.doc().unwrap().model;
    assert_eq!(model.iter().filter(|e| matches!(e.kind, EntityKind::Arc(_))).count(), 10);
    assert_eq!(model.iter().filter(|e| matches!(e.kind, EntityKind::LwPolyline(_))).count(), 20);
}
