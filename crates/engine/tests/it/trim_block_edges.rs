//! A block reference cuts and bounds with the objects drawn inside it: a Quick-mode TRIM of a line
//! crossing a block trims the line at the block's geometry instead of erasing it, and EXTEND
//! reaches a block's lines.

use cadcraft_engine::doc::EntityKind;
use cadcraft_engine::geom::Vec2;
use cadcraft_engine::{Input, Session};
use serde_json::json;

/// A block "POST" holding a vertical line from y = -5 to 5, inserted at x = 5 (scaled 2 in y).
fn with_block() -> Session {
    let mut s = Session::new();
    s.execute("line", &json!({ "points": [[0, -5], [0, 5]] })).unwrap();
    let h = s.doc().unwrap().model.last().unwrap().handle.hex();
    s.execute("block", &json!({ "name": "POST", "base": [0, 0], "handles": [h], "keep": "delete" })).unwrap();
    s.execute("insert", &json!({ "name": "POST", "at": [5, 0], "scale": [1, 2] })).unwrap();
    s
}

#[test]
fn local_scale_does_not_change_the_other_axis() {
    let mut s = with_block();
    let h = s.doc().unwrap().model.last().unwrap().handle;
    s.execute("properties.set", &json!({"handles":[h.hex()], "scaleX":3})).unwrap();
    let EntityKind::Insert(i) = &s.doc().unwrap().entity(h).unwrap().kind else { panic!() };
    assert_eq!((i.scale.x, i.scale.y), (3., 2.));
}

fn lines(s: &Session) -> Vec<(f64, f64, f64, f64)> {
    s.doc().unwrap().model.iter().filter_map(|e| if let EntityKind::Line(l) = &e.kind { Some((l.a.x, l.a.y, l.b.x, l.b.y)) } else { None }).collect()
}

#[test]
fn quick_trim_cuts_at_a_block_instead_of_erasing() {
    let mut s = with_block();
    s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap();
    s.start("trim").unwrap();
    s.input(Input::Point(Vec2::new(8.0, 0.0))).unwrap();
    let l = lines(&s);
    assert_eq!(l.len(), 1, "the line is kept, trimmed: {l:?}");
    let (ax, _, bx, _) = l[0];
    assert!((ax.max(bx) - 5.0).abs() < 1e-9, "cut at the block's line: {l:?}");
}

#[test]
fn extend_reaches_a_line_inside_a_block() {
    let mut s = with_block();
    s.execute("line", &json!({ "points": [[0, 8], [2, 8]] })).unwrap();
    s.start("extend").unwrap();
    // Standard mode asks for boundary edges first: Enter takes every object.
    if s.prompt_text().contains("Select objects") {
        s.input(Input::Enter).unwrap();
    }
    s.input(Input::Point(Vec2::new(1.8, 8.0))).unwrap();
    let l = lines(&s);
    assert!(l.iter().any(|&(ax, _, bx, _)| (ax.max(bx) - 5.0).abs() < 1e-9), "extended to the block's (scaled) line: {l:?}");
}

#[test]
fn local_stretch_keeps_holes_round_and_other_copies_unchanged() {
    let mut s = Session::new();
    s.execute("line", &json!({"points":[[0,0],[10,0]]})).unwrap();
    s.execute("circle", &json!({"center":[8,2],"radius":1})).unwrap();
    let hs: Vec<_> = s.doc().unwrap().model.iter().map(|e| e.handle.hex()).collect();
    s.execute("block", &json!({"name":"Rail","base":[0,0],"handles":hs,"keep":"delete"})).unwrap();
    for x in [0, 20] {
        s.execute("insert", &json!({"name":"Rail","at":[x,0],"rotation":30})).unwrap();
    }
    let h = s.doc().unwrap().model.last().unwrap().handle;
    s.execute("stretch", &json!({"blockHandle":h.hex(),"axis":"X","cut":5,"distance":4})).unwrap();
    let d = s.doc().unwrap();
    let EntityKind::Insert(i) = &d.entity(h).unwrap().kind else { panic!() };
    assert_ne!(i.block, "Rail");
    for (name, offset) in [("Rail", 0.), (i.block.as_str(), 4.)] {
        let items = &d.block(name).unwrap().entities;
        assert!(items.iter().any(|e| matches!(&e.kind,EntityKind::Circle(c) if c.center.x==8.+offset && c.radius==1.)));
        assert!(items.iter().any(|e| matches!(&e.kind,EntityKind::Line(l) if l.a.x==0. && l.b.x==10.+offset)));
    }
    s.execute("undo", &json!({})).unwrap();
    assert!(matches!(&s.doc().unwrap().entity(h).unwrap().kind,EntityKind::Insert(i) if i.block=="Rail"));
}
